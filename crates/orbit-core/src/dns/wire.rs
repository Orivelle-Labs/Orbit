//! Bounded RFC 1035 wire codec for recursive A/AAAA replies, CNAME and negative SOA TTLs.
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum RecordType {
    A = 1,
    Aaaa = 28,
}
pub(super) struct Answer {
    pub addresses: Vec<IpAddr>,
    pub ttl: u32,
}
#[derive(Debug)]
pub(super) struct Invalid;
type Result<T> = std::result::Result<T, Invalid>;

pub(super) fn hostname(host: &str) -> Result<String> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty()
        || host.len() > 253
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
    {
        return Err(Invalid);
    }
    Ok(host.to_ascii_lowercase())
}

pub(super) fn query(host: &str, kind: RecordType) -> Result<Vec<u8>> {
    let host = hostname(host)?;
    // DoH uses ID=0 (RFC 8484); RD requests a complete recursive answer.
    let mut bytes = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in host.split('.') {
        bytes.push(label.len() as u8);
        bytes.extend_from_slice(label.as_bytes());
    }
    bytes.push(0);
    bytes.extend_from_slice(&(kind as u16).to_be_bytes());
    bytes.extend_from_slice(&1_u16.to_be_bytes());
    Ok(bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_be_bytes(
        bytes
            .get(at..at + 2)
            .ok_or(Invalid)?
            .try_into()
            .map_err(|_| Invalid)?,
    ))
}
fn u32_at(bytes: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_be_bytes(
        bytes
            .get(at..at + 4)
            .ok_or(Invalid)?
            .try_into()
            .map_err(|_| Invalid)?,
    ))
}
fn ttl_at(bytes: &[u8], at: usize) -> Result<u32> {
    let ttl = u32_at(bytes, at)?;
    // RFC 2181 section 8: a TTL with the high bit set is treated as zero.
    Ok(if ttl > i32::MAX as u32 { 0 } else { ttl })
}

fn name(bytes: &[u8], cursor: &mut usize) -> Result<String> {
    let mut at = *cursor;
    let mut jumped = false;
    let mut labels = Vec::new();
    let mut size = 1;
    // Backward pointers plus a step limit bound malformed compression work.
    for _ in 0..128 {
        let len = *bytes.get(at).ok_or(Invalid)?;
        if len & 0xc0 == 0xc0 {
            let target = usize::from(u16_at(bytes, at)? & 0x3fff);
            if target >= at {
                return Err(Invalid);
            }
            if !jumped {
                *cursor = at + 2;
                jumped = true;
            }
            at = target;
        } else if len == 0 {
            if !jumped {
                *cursor = at + 1;
            }
            return Ok(labels.join("."));
        } else {
            if len > 63 {
                return Err(Invalid);
            }
            let end = at + 1 + usize::from(len);
            let label = bytes.get(at + 1..end).ok_or(Invalid)?;
            if !label
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
            {
                return Err(Invalid);
            }
            size += usize::from(len) + 1;
            if size > 255 {
                return Err(Invalid);
            }
            labels.push(String::from_utf8(label.to_ascii_lowercase()).map_err(|_| Invalid)?);
            at = end;
        }
    }
    Err(Invalid)
}

pub(super) fn answer(bytes: &[u8], host: &str, kind: RecordType) -> Result<Answer> {
    let host = hostname(host)?;
    let flags = u16_at(bytes, 2)?;
    let rcode = flags & 0x000f;
    if u16_at(bytes, 0)? != 0
        || flags & 0x8000 == 0
        || flags & 0x7a40 != 0
        || !matches!(rcode, 0 | 3)
        || u16_at(bytes, 4)? != 1
    {
        return Err(Invalid);
    }
    let counts = [u16_at(bytes, 6)?, u16_at(bytes, 8)?, u16_at(bytes, 10)?];
    if counts.iter().map(|v| usize::from(*v)).sum::<usize>() > 1024 {
        return Err(Invalid);
    }
    let mut cursor = 12;
    if name(bytes, &mut cursor)? != host
        || u16_at(bytes, cursor)? != kind as u16
        || u16_at(bytes, cursor + 2)? != 1
    {
        return Err(Invalid);
    }
    cursor += 4;
    let mut records = Vec::new();
    let mut aliases = Vec::new();
    let mut authority = Vec::new();
    for (section, count) in counts.into_iter().enumerate() {
        for _ in 0..count {
            let owner = name(bytes, &mut cursor)?;
            let rr_kind = u16_at(bytes, cursor)?;
            let class = u16_at(bytes, cursor + 2)?;
            let ttl = ttl_at(bytes, cursor + 4)?;
            let size = usize::from(u16_at(bytes, cursor + 8)?);
            cursor += 10;
            let end = cursor + size;
            let data = bytes.get(cursor..end).ok_or(Invalid)?;
            if class == 1 && section == 0 {
                match rr_kind {
                    1 if kind == RecordType::A => {
                        let octets: [u8; 4] = data.try_into().map_err(|_| Invalid)?;
                        records.push((owner, IpAddr::V4(Ipv4Addr::from(octets)), ttl));
                    }
                    28 if kind == RecordType::Aaaa => {
                        let octets: [u8; 16] = data.try_into().map_err(|_| Invalid)?;
                        records.push((owner, IpAddr::V6(Ipv6Addr::from(octets)), ttl));
                    }
                    5 => {
                        let target = name(bytes, &mut cursor)?;
                        if cursor != end || target.is_empty() {
                            return Err(Invalid);
                        }
                        aliases.push((owner, target, ttl));
                    }
                    _ => {}
                }
            } else if class == 1 && section == 1 && rr_kind == 6 {
                name(bytes, &mut cursor)?;
                name(bytes, &mut cursor)?;
                if cursor + 20 != end {
                    return Err(Invalid);
                }
                authority.push((owner, ttl.min(ttl_at(bytes, cursor + 16)?)));
            }
            cursor = end;
        }
    }
    if cursor != bytes.len() {
        return Err(Invalid);
    }
    let mut current = host;
    let mut seen = HashSet::new();
    let mut ttl = u32::MAX;
    loop {
        if !seen.insert(current.clone()) || seen.len() > 16 {
            return Err(Invalid);
        }
        let matching: Vec<_> = aliases
            .iter()
            .filter(|(owner, _, _)| owner == &current)
            .collect();
        let Some((_, target, _)) = matching.first() else {
            break;
        };
        if matching.iter().any(|(_, other, _)| other != target)
            || records.iter().any(|(owner, _, _)| owner == &current)
        {
            return Err(Invalid);
        }
        ttl = ttl.min(
            matching
                .iter()
                .map(|(_, _, ttl)| *ttl)
                .min()
                .ok_or(Invalid)?,
        );
        current = target.clone();
    }
    let mut addresses = Vec::new();
    if rcode == 0 {
        for (owner, address, address_ttl) in records {
            if owner == current {
                ttl = ttl.min(address_ttl);
                if !addresses.contains(&address) {
                    addresses.push(address);
                }
            }
        }
    }
    if addresses.is_empty() {
        // Only an enclosing SOA can authorize negative caching (RFC 2308).
        ttl = ttl.min(
            authority
                .into_iter()
                .filter(|(zone, _)| {
                    zone.is_empty() || current == *zone || current.ends_with(&format!(".{zone}"))
                })
                .max_by_key(|(zone, _)| zone.len())
                .map(|(_, ttl)| ttl)
                .unwrap_or(0),
        );
    }
    Ok(Answer { addresses, ttl })
}

#[cfg(test)]
mod tests;
