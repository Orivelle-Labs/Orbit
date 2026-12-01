use super::*;

#[test]
fn package_stream_bootstrap_projects_the_current_key_identity_instead_of_an_old_view() {
    let (_dir, service, _vault, mut record, install) = setup();
    service
        .accept_credential(
            &mut record,
            &install,
            serde_json::from_value(golden()["credential_reply"]["data"].clone()).unwrap(),
        )
        .unwrap();
    let expected = record.api_key_id.clone();
    record.view.api_key_id = Some("STALE_VIEW_KEY".into());
    service
        .store
        .put(
            "connection",
            &record.view.id,
            &record.view.account_id,
            &record,
        )
        .unwrap();
    let state = service.bootstrap().unwrap();
    let current = state
        .connections
        .iter()
        .find(|row| row.id == record.view.id)
        .unwrap();
    assert_eq!(current.api_key_id, expected);
    assert_eq!(
        service.connection_view(&record.view.id).unwrap().api_key_id,
        expected
    );
    assert_ne!(current.api_key_id.as_deref(), Some("STALE_VIEW_KEY"));
    let mut legacy = serde_json::to_value(current).unwrap();
    legacy.as_object_mut().unwrap().remove("api_key_id");
    assert!(
        serde_json::from_value::<ConnectionView>(legacy)
            .unwrap()
            .api_key_id
            .is_none()
    );
    for code in [
        "exclusive_account_unavailable",
        "exclusive_account_draining",
        "exclusive_account_assignment_changed",
        "exclusive_account_health_unavailable",
        "exclusive_account_member_forbidden",
        "session_package_image_tier_not_covered",
        "session_package_image_stream_identity_unavailable",
    ] {
        let error = images::generation_failure(
            422,
            &serde_json::to_vec(&json!({"error":{"code":code,"message":"PRIVATE_UPSTREAM_BODY"}}))
                .unwrap(),
        );
        assert_eq!(error.code, code);
        assert!(!error.message.contains("PRIVATE"));
    }
}

#[tokio::test]
async fn zero_wallet_partial_package_images_save_each_final_for_json_sse_edit_and_restart_without_replay()
 {
    for (stream, terminal, edit) in [
        (false, true, false),
        (false, true, true),
        (true, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let (_dir, service, _vault, mut record, install) = setup();
        service
            .accept_credential(
                &mut record,
                &install,
                serde_json::from_value(golden()["credential_reply"]["data"].clone()).unwrap(),
            )
            .unwrap();
        let mut cache = service.account_cache(&record).unwrap();
        cache.account.wallet = Some(Money {
            amount: Some("0.00000000".into()),
            currency: Some("USD".into()),
            status: "known".into(),
        });
        let old_price = serde_json::to_value(
            &cache
                .models
                .iter()
                .find(|m| m.category == "image")
                .unwrap()
                .sales_price,
        )
        .unwrap();
        service
            .store
            .put(
                "account-cache",
                &record.view.id,
                &record.view.account_id,
                &cache,
            )
            .unwrap();
        let mut snapshot = task_snapshot(&record);
        snapshot.api_contract = Some(images::API_CONTRACT.into());
        snapshot.maximum_results = 4;
        snapshot.task.state = "queued".into();
        snapshot.task.parameters = ImageParameters {
            n: Some(4),
            quality: Some("high".into()),
            stream: Some(stream),
            ..Default::default()
        };
        if edit {
            snapshot.task.kind = "edit".into();
            let path = service.store.root.join("synthetic-reference.png");
            std::fs::write(&path, export_png(16, 16, 0)).unwrap();
            let input = images::import_input(&service.store, &path, &record.view).unwrap();
            snapshot
                .inputs
                .push(service.store.get("input", &input.id).unwrap().unwrap());
        }
        service.persist_task(&snapshot).unwrap();
        let calls = Arc::new(AtomicU64::new(0));
        let counted = calls.clone();
        let encoded = base64::engine::general_purpose::STANDARD.encode(export_png(16, 16, 7));
        service.http.scripted(Arc::new(move |request| {
            counted.fetch_add(1, Ordering::SeqCst);
            assert_eq!(request.method, Method::POST);
            assert!(request.url.ends_with(if edit { "/images/edits" } else { "/images/generations" }));
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            assert_eq!(body["n"], 4);
            assert_eq!(body["quality"], "high");
            assert!(body.get("package_consumption").is_none() && body.get("price").is_none());
            let payload = if stream {
                let prefix = if edit { "image_edit" } else { "image_generation" };
                let mut bytes = vec![];
                for _ in 0..3 {
                    let event = json!({"type":format!("{prefix}.completed"),"created_at":1,"b64_json":encoded});
                    bytes.extend_from_slice(format!("event: {prefix}.completed\ndata: {event}\n\n").as_bytes());
                }
                if terminal { bytes.extend_from_slice(b"data: [DONE]\n\n"); }
                bytes
            } else { serde_json::to_vec(&json!({"created":1,"data":[{"b64_json":encoded},{"b64_json":encoded},{"b64_json":encoded}]})).unwrap() };
            Box::pin(async move { Ok(crate::network::RemoteResponse { status:200, request_id:Some("33333333-3333-4333-8333-333333333333".into()), bytes:payload }) })
        }));
        service.send_image_once(&mut snapshot).await.unwrap();
        service.persist_task(&snapshot).unwrap();
        assert_eq!(
            snapshot.task.state, "partially_completed",
            "stream={stream}, terminal={terminal}, edit={edit}"
        );
        assert_eq!(snapshot.task.image_ids.len(), 3);
        let unique: HashSet<_> = snapshot.task.image_ids.iter().collect();
        assert_eq!(
            unique.len(),
            3,
            "Legitimate identical image contents remain three products."
        );
        assert_eq!(
            snapshot.task.error.as_ref().map(|e| e.code.as_str()),
            if terminal {
                None
            } else {
                Some("result_unconfirmed")
            }
        );
        let reopened = Store::open_readonly(&service.store.root).unwrap();
        let persisted: TaskView = reopened.get("task", &snapshot.task.id).unwrap().unwrap();
        assert_eq!(persisted.image_ids, snapshot.task.image_ids);
        assert_eq!(
            images::finish_local_save(&service.store, &snapshot)
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            service.cancel_image_task(&snapshot.task.id).unwrap().state,
            "partially_completed"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let cache = service.account_cache(&record).unwrap();
        assert_eq!(
            cache.account.wallet.unwrap().amount.as_deref(),
            Some("0.00000000")
        );
        assert_eq!(
            serde_json::to_value(
                &cache
                    .models
                    .iter()
                    .find(|m| m.category == "image")
                    .unwrap()
                    .sales_price
            )
            .unwrap(),
            old_price
        );
    }
}

#[tokio::test]
async fn partial_json_body_and_preview_only_stream_create_no_saved_finals_and_never_replay() {
    for stream in [false, true] {
        let (_dir, service, _vault, mut record, install) = setup();
        service
            .accept_credential(
                &mut record,
                &install,
                serde_json::from_value(golden()["credential_reply"]["data"].clone()).unwrap(),
            )
            .unwrap();
        let mut snapshot = task_snapshot(&record);
        snapshot.api_contract = Some(images::API_CONTRACT.into());
        snapshot.task.state = "queued".into();
        snapshot.task.parameters = ImageParameters {
            stream: Some(stream),
            partial_images: stream.then_some(1),
            ..Default::default()
        };
        service.persist_task(&snapshot).unwrap();
        let calls = Arc::new(AtomicU64::new(0));
        let counted = calls.clone();
        let encoded = base64::engine::general_purpose::STANDARD.encode(export_png(16, 16, 7));
        service.http.scripted(Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            let bytes = if stream { format!("event: image_generation.partial_image\ndata: {}\n\n", json!({"type":"image_generation.partial_image","partial_image_index":0,"created_at":1,"b64_json":encoded})).into_bytes() }
                else { br#"{"created":1,"data":[{"b64_json":"partial"# .to_vec() };
            Box::pin(async move {Ok(crate::network::RemoteResponse {status:200,request_id:Some("33333333-3333-4333-8333-333333333333".into()),bytes})})
        }));
        assert!(service.send_image_once(&mut snapshot).await.is_err());
        assert!(
            service
                .store
                .list::<HistoryImage>("image", None)
                .unwrap()
                .is_empty()
        );
        assert!(snapshot.task.image_ids.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
