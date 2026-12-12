use super::*;

/// More than 64 MiB for each task kind, using valid records and a full-size
/// prompt. One transaction keeps this synthetic history inexpensive to seed.
fn seed_history(store: &Store, record: &ConnectionRecord) -> Vec<String> {
    let mut db = rusqlite::Connection::open(store.root.join("orbit.sqlite3")).unwrap();
    let tx = db.transaction().unwrap();
    let mut snapshot = task_snapshot(record);
    snapshot.task.prompt = "a".repeat(images::MAX_PROMPT_BYTES);
    snapshot.task.result_state = "confirmed".into();
    snapshot.task.charge_state = "charged".into();
    let public = serde_json::to_string(&snapshot.task).unwrap();
    let private = serde_json::to_string(&snapshot).unwrap();
    let ids: Vec<_> = (0..2049).map(|_| uuid()).collect();
    assert!(public.len() * ids.len() > 64 * 1024 * 1024);
    assert!(private.len() * ids.len() > 64 * 1024 * 1024);
    {
        let mut insert = tx
            .prepare(
                "INSERT INTO records(kind,id,scope,payload) VALUES
             ('task',?1,?2,?3),('task-snapshot',?1,?2,?4)",
            )
            .unwrap();
        for id in &ids {
            insert
                .execute(rusqlite::params![
                    id,
                    record.view.account_id,
                    public.replace(&snapshot.task.id, id),
                    private.replace(&snapshot.task.id, id),
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    ids
}

#[tokio::test]
async fn long_history_does_not_change_poll_size_or_block_recovery_account_switch_and_reconciliation()
 {
    let (_dir, service, vault, record, _installation) = setup();
    let root = service.store.root.clone();
    let paths = service.paths.clone();
    let baseline = service.store.activation_snapshot().unwrap().record_bytes();
    let ids = seed_history(&service.store, &record);
    let image = clipboard_fixture(&service, &record);
    let mut completed = service.scoped_task(&image.task_id).unwrap();
    completed.task.result_state = "confirmed".into();
    completed.task.charge_state = "charged".into();
    service.persist_task(&completed).unwrap();
    let mut pending = task_snapshot(&record);
    pending.task.state = "waiting".into();
    let preview_id = uuid();
    pending.task.partial_preview = Some(ImagePartialPreview {
        id: preview_id.clone(),
        preview_url: "synthetic".into(),
        index: 0,
    });
    service.persist_task(&pending).unwrap();
    assert!(service.active_tasks().unwrap());
    let mut scope = service.store.preview_scope().unwrap().unwrap();
    assert!(
        service
            .store
            .owns_partial_preview(&scope, &preview_id)
            .unwrap()
    );
    scope.connection_revision += 1;
    assert!(
        !service
            .store
            .owns_partial_preview(&scope, &preview_id)
            .unwrap()
    );
    assert_eq!(
        service
            .store
            .active_task_references(&record.view.account_id)
            .unwrap(),
        vec![pending.secret_reference.clone()]
    );
    let poll = service.store.activation_snapshot().unwrap();
    assert_eq!(poll.record_bytes(), baseline);
    for kind in ["task", "task-snapshot", "image", "account-cache"] {
        assert!(poll.list::<Value>(kind, None).unwrap().is_empty());
    }
    service.reconcile_client_activations().unwrap();
    drop(service);

    let store = Arc::new(Store::open(&root).unwrap());
    Service::validate_upgrade_store(&store).unwrap();
    let service = Service::new(store.clone(), vault, paths).unwrap();
    assert_eq!(
        service.scoped_task(&pending.task.id).unwrap().task.state,
        "unconfirmed"
    );
    assert!(service.begin_maintenance().is_ok());
    assert!(
        service
            .ensure_image_output_space(&ImageParameters::default(), None)
            .is_ok()
    );
    service.prune_api_key_credentials(&record.view.id).unwrap();
    let lookups = Arc::new(AtomicU64::new(0));
    let observed = lookups.clone();
    service.http.scripted(Arc::new(move |request| {
        assert_eq!(request.method, Method::GET);
        let response = if request.url.ends_with("/bootstrap") {
            golden()["bootstrap_reply"].clone()
        } else {
            assert!(request.url.contains("/usage/records/"));
            observed.fetch_add(1, Ordering::SeqCst);
            golden()["usage_lookup_reply"].clone()
        };
        Box::pin(async move {
            Ok(crate::network::RemoteResponse {
                status: 200,
                request_id: None,
                bytes: serde_json::to_vec(&response).unwrap(),
            })
        })
    }));
    {
        service
            .refresh_account(&record.view.id, record.view.revision)
            .await
            .unwrap();
        assert_eq!(lookups.load(Ordering::SeqCst), 0);
        service.reconcile_pending_images().await.unwrap();
        let state = service.bootstrap().unwrap();
        assert_eq!(lookups.load(Ordering::SeqCst), 1);
        assert_eq!(state.tasks.len(), ids.len() + 2);
        assert_eq!(state.tasks[0].id, pending.task.id);
        assert_eq!(state.tasks[0].charge_state, "charged");
        assert_eq!(state.tasks[1].id, image.task_id);
        assert!(
            state
                .tasks
                .iter()
                .skip(2)
                .map(|t| &t.id)
                .eq(ids.iter().rev())
        );
        assert_eq!(
            state.tasks.last().unwrap().prompt.len(),
            images::MAX_PROMPT_BYTES
        );
        assert_eq!(state.image_history.len(), 1);
        assert_eq!(state.image_history[0].id, image.id);
    }
    for other_origin in [false, true] {
        let mut other = record.clone();
        other.view.id = uuid();
        if other_origin {
            other.view.panel_origin = "https://different.example.test".into();
        } else {
            other.view.account_id = "different-account".into();
        }
        store
            .put("connection", &other.view.id, &other.view.account_id, &other)
            .unwrap();
        let own = task_snapshot(&other);
        service.persist_task(&own).unwrap();
        let state = service.select_connection(&other.view.id).unwrap();
        assert_eq!(state.tasks.len(), 1);
        assert_eq!(state.tasks[0].id, own.task.id);
        assert!(state.image_history.is_empty());
        service.reconcile_client_activations().unwrap();
    }
}

#[tokio::test]
async fn idle_image_lookups_are_bounded_rotate_and_ignore_an_overlapping_tick() {
    let (_dir, service, _vault, record, _) = setup();
    service.reconcile_pending_images().await.unwrap();
    assert!(service.reconciliation_cursor.lock().await.idle_at.is_some());
    for _ in 0..10 {
        service.persist_task(&task_snapshot(&record)).unwrap();
    }
    let calls = Arc::new(AtomicU64::new(0));
    let observed = calls.clone();
    service.http.scripted(Arc::new(move |request| {
        assert_eq!(request.method, Method::GET);
        assert!(request.url.contains("/usage/records/"));
        observed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(fail("network_unavailable")) })
    }));
    let guard = service.reconciliation_cursor.lock().await;
    service.reconcile_pending_images().await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    drop(guard);
    for expected in [8, 10, 18] {
        service.reconcile_pending_images().await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), expected);
    }
}
