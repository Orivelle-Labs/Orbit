use super::*;

fn encoded(host: &str) -> Vec<u8> {
    let query = query(host, RecordType::A).unwrap();
    query[12..query.len() - 4].to_vec()
}
fn rr(owner: &str, kind: u16, ttl: u32, data: &[u8]) -> Vec<u8> {
    let mut bytes = if owner == "@" {
        vec![0xc0, 12]
    } else {
        encoded(owner)
    };
    bytes.extend_from_slice(&kind.to_be_bytes());
    bytes.extend_from_slice(&1_u16.to_be_bytes());
    bytes.extend_from_slice(&ttl.to_be_bytes());
    bytes.extend_from_slice(&(data.len() as u16).to_be_bytes());
    bytes.extend_from_slice(data);
    bytes
}
fn packet(kind: RecordType, answers: &[Vec<u8>], authority: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = query("www.orbit.test", kind).unwrap();
    bytes[2..4].copy_from_slice(&0x8180_u16.to_be_bytes());
    bytes[6..8].copy_from_slice(&(answers.len() as u16).to_be_bytes());
    bytes[8..10].copy_from_slice(&(authority.len() as u16).to_be_bytes());
    for rr in answers.iter().chain(authority) {
        bytes.extend_from_slice(rr);
    }
    bytes
}
fn read(bytes: &[u8], kind: RecordType) -> Result<Answer> {
    answer(bytes, "www.orbit.test", kind)
}
fn soa(zone: &str, ttl: u32, minimum: u32) -> Vec<u8> {
    let mut data = encoded("ns.orbit.test");
    data.extend(encoded("hostmaster.orbit.test"));
    for field in [1_u32, 30, 30, 60, minimum] {
        data.extend(field.to_be_bytes());
    }
    rr(zone, 6, ttl, &data)
}

#[test]
fn queries_have_zero_id_recursion_and_canonical_question() {
    assert_eq!(
        query("WWW.Orbit.Test.", RecordType::A).unwrap(),
        b"\0\0\x01\0\0\x01\0\0\0\0\0\0\x03www\x05orbit\x04test\0\0\x01\0\x01"
    );
    for host in [
        "",
        ".",
        "a..test",
        "a/test",
        "bad\0.test",
        "http://example.test",
    ] {
        assert!(query(host, RecordType::A).is_err());
    }
    assert!(query(&format!("{}.test", "a".repeat(64)), RecordType::A).is_err());
    assert!(query(&vec!["a".repeat(63); 4].join("."), RecordType::A).is_err());
}

#[test]
fn compressed_ipv4_and_ipv6_answers_keep_ttl_and_ignore_other_owners() {
    for (kind, data) in [
        (RecordType::A, vec![203, 0, 113, 8]),
        (RecordType::Aaaa, Ipv6Addr::LOCALHOST.octets().to_vec()),
    ] {
        let bytes = packet(
            kind,
            &[
                rr("unrelated.test", kind as u16, 1, &data),
                rr("@", kind as u16, 60, &data),
                rr("@", kind as u16, 30, &data),
            ],
            &[],
        );
        let answer = read(&bytes, kind).unwrap();
        assert_eq!(answer.addresses.len(), 1);
        assert_eq!(answer.ttl, 30);
        assert_eq!(answer.addresses[0].is_ipv4(), kind == RecordType::A);
    }
    let bytes = packet(
        RecordType::A,
        &[rr("unrelated.test", 1, 60, &[203, 0, 113, 8])],
        &[],
    );
    let answer = read(&bytes, RecordType::A).unwrap();
    assert!(answer.addresses.is_empty());
    assert_eq!(answer.ttl, 0);
}

#[test]
fn cname_chain_limits_ttl_and_only_accepts_the_final_owner() {
    let bytes = packet(
        RecordType::A,
        &[
            rr("@", 5, 15, &encoded("alias.orbit.test")),
            rr("@", 5, 5, &encoded("alias.orbit.test")),
            rr("alias.orbit.test", 5, 10, &encoded("edge.orbit.test")),
            rr("edge.orbit.test", 1, 60, &[203, 0, 113, 8]),
            rr("attacker.test", 1, 1, &[203, 0, 113, 9]),
        ],
        &[],
    );
    let answer = read(&bytes, RecordType::A).unwrap();
    assert_eq!(
        answer.addresses,
        [IpAddr::V4(Ipv4Addr::new(203, 0, 113, 8))]
    );
    assert_eq!(answer.ttl, 5);
}

#[test]
fn cname_cycles_conflicts_and_rdata_overruns_are_rejected() {
    for records in [
        vec![rr("@", 5, 10, &[0xc0, 12])],
        vec![
            rr("@", 5, 10, &encoded("alias.test")),
            rr("alias.test", 5, 10, &[0xc0, 12]),
        ],
        vec![
            rr("@", 5, 10, &encoded("one.test")),
            rr("@", 5, 10, &encoded("two.test")),
        ],
        vec![
            rr("@", 5, 10, &encoded("one.test")),
            rr("@", 1, 10, &[203, 0, 113, 8]),
        ],
        vec![rr("@", 5, 10, &[0xc0, 12, 0])],
        vec![rr("@", 5, 10, &[2, b'a'])],
    ] {
        assert!(read(&packet(RecordType::A, &records, &[]), RecordType::A).is_err());
    }
}

#[test]
fn negative_answers_use_only_an_enclosing_soa_and_its_minimum() {
    for rcode in [0, 3] {
        let mut bytes = packet(RecordType::A, &[], &[soa("orbit.test", 60, 20)]);
        bytes[3] |= rcode;
        let answer = read(&bytes, RecordType::A).unwrap();
        assert!(answer.addresses.is_empty());
        assert_eq!(answer.ttl, 20);
    }
    let bytes = packet(RecordType::A, &[], &[soa("unrelated.test", 60, 20)]);
    assert_eq!(read(&bytes, RecordType::A).unwrap().ttl, 0);
}

#[test]
fn high_bit_ttls_are_never_cached() {
    let bytes = packet(
        RecordType::A,
        &[rr("@", 1, 0x8000_0001, &[203, 0, 113, 8])],
        &[],
    );
    assert_eq!(read(&bytes, RecordType::A).unwrap().ttl, 0);
    let bytes = packet(RecordType::A, &[], &[soa("orbit.test", 60, u32::MAX)]);
    assert_eq!(read(&bytes, RecordType::A).unwrap().ttl, 0);
}

#[test]
fn malformed_headers_questions_and_address_lengths_are_rejected() {
    let valid = packet(RecordType::A, &[rr("@", 1, 60, &[203, 0, 113, 8])], &[]);
    for (at, value) in [
        (0, 1),
        (2, 0x01),
        (2, 0x83),
        (2, 0x89),
        (3, 0xc0),
        (3, 0x82),
        (5, 2),
        (6, 0xff),
    ] {
        let mut bytes = valid.clone();
        bytes[at] = value;
        assert!(read(&bytes, RecordType::A).is_err(), "header byte {at}");
    }
    assert!(answer(&valid, "other.orbit.test", RecordType::A).is_err());
    assert!(read(&valid, RecordType::Aaaa).is_err());
    assert!(
        read(
            &packet(RecordType::A, &[rr("@", 1, 60, &[1, 2, 3])], &[]),
            RecordType::A
        )
        .is_err()
    );
    assert!(
        read(
            &packet(RecordType::Aaaa, &[rr("@", 28, 60, &[0; 15])], &[]),
            RecordType::Aaaa
        )
        .is_err()
    );
    let mut extra = valid.clone();
    extra.push(0);
    assert!(read(&extra, RecordType::A).is_err());
    for end in 0..valid.len() {
        assert!(read(&valid[..end], RecordType::A).is_err());
    }
}

#[test]
fn compression_cycles_forward_pointers_and_oversized_names_are_bounded() {
    let mut cursor = 0;
    assert!(name(&[0xc0, 0], &mut cursor).is_err());
    assert!(name(&[0xc0, 2, 0], &mut cursor).is_err());
    let mut bytes = vec![1, b'a', 0xc0, 0];
    assert!(name(&bytes, &mut cursor).is_err());
    bytes.clear();
    for _ in 0..4 {
        bytes.push(63);
        bytes.extend([b'a'; 63]);
    }
    bytes.push(0);
    assert!(name(&bytes, &mut cursor).is_err());
}
