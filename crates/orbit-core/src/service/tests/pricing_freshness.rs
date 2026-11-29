use super::*;

#[test]
fn pricing_freshness_bounds_legacy_and_invalid_or_elapsed_budgets() {
    let requested = chrono::DateTime::parse_from_rfc3339("2026-11-29T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let legacy = pricing_freshness(&json!({}), requested);
    assert_eq!(legacy.expires_at, "2026-11-29T00:00:30.000Z");
    assert_eq!(legacy.refresh_after_ms, 30_000);
    for budget in [json!(0), json!(-1), json!(30_001), json!("30000")] {
        let value = pricing_freshness(
            &json!({"pricing_freshness":{"captured_at":"2026-11-29T00:00:00Z","refresh_after_ms":budget}}),
            requested,
        );
        assert_eq!(value.expires_at, "2026-11-29T00:00:00.000Z");
    }
    let invalid = pricing_freshness(
        &json!({"pricing_freshness":{"captured_at":"invalid","refresh_after_ms":30_000}}),
        requested,
    );
    assert_eq!(invalid.refresh_after_ms, 0);
    assert_eq!(invalid.captured_at, None);
}

#[cfg(not(windows))]
#[tokio::test]
async fn pricing_freshness_keeps_http_latency_cache_and_configuration_evidence_separate() {
    let f = policy_fixture(ClientKind::Codex);
    let wire = golden()["models_reply"]["data"].clone();
    let calls = Arc::new(AtomicU64::new(0));
    let observed = calls.clone();
    f.service.http.scripted(Arc::new(move |request| {
        assert!(request.url.contains("/api/v1/orbit/models?node_id="));
        let call = observed.fetch_add(1, Ordering::SeqCst);
        let response = json!({"data":wire,"meta":{"revision":"same-catalog", "pricing_freshness":{
            "captured_at":chrono::Utc::now().to_rfc3339(),"refresh_after_ms":if call == 0 {1} else {30_000}
        }}});
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Ok(crate::network::RemoteResponse {
                status: 200,
                request_id: None,
                bytes: serde_json::to_vec(&response).unwrap(),
            })
        })
    }));
    let first = f.service.list_models(&f.record.view.id).await.unwrap();
    let expires = chrono::DateTime::parse_from_rfc3339(
        &first[0].pricing_freshness.as_ref().unwrap().expires_at,
    )
    .unwrap();
    assert!(expires < chrono::Utc::now());
    let before = f.service.account_cache(&f.record).unwrap();
    let first_inputs = f.service.codex_inputs(&before);
    let second = f.service.list_models(&f.record.view.id).await.unwrap();
    assert_eq!(first[0].revision, second[0].revision);
    let after = f.service.account_cache(&f.record).unwrap();
    assert_eq!(first_inputs, f.service.codex_inputs(&after));
    let revision = f.service.store.snapshot().unwrap().revision;
    f.service.http.scripted(Arc::new(|_| {
        panic!("explicit cached models must not make a network request")
    }));
    let cached = f.service.cached_models(&f.record.view.id).unwrap();
    let repeated = f.service.cached_models(&f.record.view.id).unwrap();
    assert_eq!(
        cached[0].pricing_freshness.as_ref().unwrap().expires_at,
        second[0].pricing_freshness.as_ref().unwrap().expires_at
    );
    assert_eq!(
        repeated[0].pricing_freshness.as_ref().unwrap().expires_at,
        cached[0].pricing_freshness.as_ref().unwrap().expires_at
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(f.service.store.snapshot().unwrap().revision, revision);
}
