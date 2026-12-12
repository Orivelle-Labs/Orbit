use super::*;
use std::fs;

fn ready() -> (tempfile::TempDir, Arc<Service>, ConnectionRecord) {
    let (dir, service, _vault, mut record, installation) = setup();
    service
        .accept_credential(
            &mut record,
            &installation,
            serde_json::from_value(golden()["credential_reply"]["data"].clone()).unwrap(),
        )
        .unwrap();
    (dir, service, record)
}

fn restart(service: Arc<Service>) -> Arc<Service> {
    let root = service.store.root.clone();
    let vault = service.vault.clone();
    let paths = service.paths.clone();
    drop(service);
    let service = Service::new(Arc::new(Store::open(&root).unwrap()), vault, paths).unwrap();
    service.http.scripted(Arc::new(|_| {
        panic!("a local retry must not send a request")
    }));
    service
}

fn fill_budget(service: &Service, free: u64) -> PathBuf {
    const LIMIT: u64 = 32 * 1024 * 1024;
    service
        .update_settings(json!({"image_disk_limit_bytes": LIMIT}))
        .unwrap();
    let path = service.store.root.join("inputs/quota-fixture");
    fs::File::create(&path)
        .unwrap()
        .set_len(LIMIT - free)
        .unwrap();
    path
}

fn queued(service: &Service, record: &ConnectionRecord) -> TaskSnapshot {
    let mut snapshot = task_snapshot(record);
    snapshot.task.state = "queued".into();
    snapshot.task.request_id = None;
    service.persist_task(&snapshot).unwrap();
    snapshot
}

#[tokio::test]
async fn full_budget_blocks_admission_and_the_last_check_before_sending() {
    let (_dir, service, record) = ready();
    service
        .http
        .scripted(Arc::new(|_| panic!("no HTTP request at full quota")));
    let model = service
        .account_cache(&record)
        .unwrap()
        .models
        .into_iter()
        .find(|model| model.category == "image")
        .unwrap();
    let path = fill_budget(&service, 0);
    let error = service
        .create_image_task(
            &record.view.id,
            record.view.revision,
            &model.id,
            "synthetic".into(),
            ImageParameters::default(),
            vec![],
        )
        .unwrap_err();
    assert_eq!(error.code, "image_disk_limit");
    assert!(
        service
            .store
            .list::<TaskView>("task", None)
            .unwrap()
            .is_empty()
    );
    assert!(
        service
            .store
            .list::<TaskSnapshot>("task-snapshot", None)
            .unwrap()
            .is_empty()
    );

    fs::remove_file(path).unwrap();
    let snapshot = queued(&service, &record);
    fill_budget(&service, 0);
    let id = snapshot.task.id.clone();
    service.clone().execute_image(snapshot).await;
    let task = service.scoped_task(&id).unwrap().task;
    assert_eq!(task.state, "failed");
    assert_eq!(task.error.unwrap().code, "image_disk_limit");
    assert!(task.request_id.is_none());
    assert!(!task.local_save_available);
    assert!(service.begin_maintenance().is_ok());
}

#[tokio::test]
async fn memory_only_result_survives_failed_retries_but_cannot_block_updates_after_restart() {
    for reboot in [false, true] {
        let (_dir, service, record) = ready();
        let path = fill_budget(&service, 1);
        let snapshot = queued(&service, &record);
        let id = snapshot.task.id.clone();
        let bytes = export_png(16, 16, 0);
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let posts = Arc::new(AtomicU64::new(0));
        let count = posts.clone();
        let request_id = "33333333-3333-4333-8333-333333333333";
        service.http.scripted(Arc::new(move |request| {
            let response = if request.method == Method::POST {
                count.fetch_add(1, Ordering::SeqCst);
                json!({"created": 1, "data": [{"b64_json": encoded}]})
            } else {
                assert_eq!(request.method, Method::GET);
                golden()["usage_lookup_reply"].clone()
            };
            Box::pin(async move {
                Ok(crate::network::RemoteResponse {
                    status: 200,
                    request_id: Some(request_id.into()),
                    bytes: serde_json::to_vec(&response).unwrap(),
                })
            })
        }));
        service.clone().execute_image(snapshot).await;
        let failed = service.scoped_task(&id).unwrap();
        assert_eq!(failed.task.state, "save_failed");
        assert_eq!(failed.task.charge_state, "charged");
        assert!(failed.task.local_save_available);
        assert!(!images::local_material_available(&service.store, &failed).unwrap());
        assert_eq!(
            service.retry_local_save(&id).unwrap_err().code,
            "image_disk_limit"
        );
        assert_eq!(
            service.begin_maintenance().err().unwrap().code,
            "update_busy"
        );
        fs::remove_file(path).unwrap();
        let service = if reboot {
            let service = restart(service);
            assert_eq!(
                service.retry_local_save(&id).unwrap_err().code,
                "task_state_conflict"
            );
            let task = service.scoped_task(&id).unwrap().task;
            assert_eq!(task.state, "save_failed");
            assert_eq!(task.error.unwrap().code, "local_result_incomplete");
            service
        } else {
            let saved = service.retry_local_save(&id).unwrap();
            assert_eq!(saved.state, "completed");
            let file = service
                .store
                .get::<String>("image-file", &saved.image_ids[0])
                .unwrap()
                .unwrap();
            assert_eq!(
                fs::read(service.store.root.join("images").join(file)).unwrap(),
                bytes
            );
            service
        };
        let task = service.store.get::<TaskView>("task", &id).unwrap().unwrap();
        assert!(!task.local_save_available);
        assert!(!service.scoped_task(&id).unwrap().task.local_save_available);
        assert_eq!(task.request_id.as_deref(), Some(request_id));
        assert_eq!(task.charge_state, "charged");
        assert_eq!(posts.load(Ordering::SeqCst), 1);
        assert!(service.begin_maintenance().is_ok());
    }
}

#[test]
fn durable_results_only_block_updates_while_a_complete_local_retry_is_possible() {
    for (state, corrupt) in [
        ("save_failed", None),
        ("unconfirmed", None),
        ("unconfirmed", Some("before_restart")),
        ("save_failed", Some("before_retry")),
    ] {
        let (_dir, service, _vault, record, _install) = setup();
        let mut snapshot = task_snapshot(&record);
        snapshot.task.state = state.into();
        snapshot.task.local_save_available = true;
        snapshot.task.error = Some(fail(if state == "unconfirmed" {
            "result_unconfirmed"
        } else {
            "local_save_failed"
        }));
        let bytes = export_png(16, 16, 0);
        let image = images::ReceivedImage {
            id: uuid(),
            info: images::validate_image(&bytes).unwrap(),
            bytes: bytes.clone(),
        };
        let pending = images::stage_received(&service.store, &snapshot, &[image]).unwrap();
        service.persist_task(&snapshot).unwrap();
        let id = &snapshot.task.id;
        let path = service
            .store
            .root
            .join("pending-save")
            .join(&pending[0].file_name);
        if corrupt == Some("before_restart") {
            fs::write(&path, vec![0; bytes.len()]).unwrap();
        } else if state == "unconfirmed" {
            fs::rename(
                &path,
                service
                    .store
                    .root
                    .join("images")
                    .join(&pending[0].file_name),
            )
            .unwrap();
        }
        let service = restart(service);
        let recovered = service.scoped_task(id).unwrap().task;
        assert_eq!(recovered.state, state);
        if corrupt == Some("before_restart") {
            assert!(!recovered.local_save_available);
            assert_eq!(recovered.error.unwrap().code, "local_result_incomplete");
        } else {
            assert!(recovered.local_save_available);
            assert_eq!(
                service.begin_maintenance().err().unwrap().code,
                "update_busy"
            );
            if corrupt == Some("before_retry") {
                fs::remove_file(path).unwrap();
                assert_eq!(
                    service.retry_local_save(id).unwrap_err().code,
                    "local_result_incomplete"
                );
            } else {
                let saved = service.retry_local_save(id).unwrap();
                assert_eq!(saved.image_ids, vec![pending[0].id.clone()]);
                assert_eq!(saved.request_id, snapshot.task.request_id);
            }
        }
        assert!(!service.scoped_task(id).unwrap().task.local_save_available);
        assert!(service.begin_maintenance().is_ok());
    }
}
