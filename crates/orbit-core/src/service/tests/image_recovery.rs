use super::*;
use std::fs;

const LIMIT: u64 = 32 * 1024 * 1024;
const AUTO_BYTES: u64 = 1536 * 864;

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
async fn insufficient_space_blocks_admission_and_the_last_check_before_sending() {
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
    for remaining in [0, 1, AUTO_BYTES - 1] {
        let path = fill_budget(&service, remaining);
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
        fs::remove_file(path).unwrap();
    }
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

    for remaining in [0, 1, AUTO_BYTES - 1] {
        let snapshot = queued(&service, &record);
        let path = fill_budget(&service, remaining);
        let id = snapshot.task.id.clone();
        service.clone().execute_image(snapshot).await;
        let task = service.scoped_task(&id).unwrap().task;
        assert_eq!(task.state, "failed");
        assert_eq!(task.error.unwrap().code, "image_disk_limit");
        assert!(task.request_id.is_none());
        assert!(!task.local_save_available);
        fs::remove_file(path).unwrap();
    }
    assert!(service.begin_maintenance().is_ok());
}

#[tokio::test]
async fn parallel_requests_budget_each_requested_output_once_at_admission_and_send() {
    let (_dir, service, record) = ready();
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../tests/contracts/images-api-catalog.json"
    ))
    .unwrap();
    let mut cache = service.account_cache(&record).unwrap();
    let model = cache
        .models
        .iter_mut()
        .find(|model| model.category == "image")
        .unwrap();
    model.image_api_parameters =
        Some(serde_json::from_value(fixture["models"]["gpt-image-2.6-flare"].clone()).unwrap());
    let model_id = model.id.clone();
    service
        .store
        .put(
            "account-cache",
            &record.view.id,
            &record.view.account_id,
            &cache,
        )
        .unwrap();
    let _workers = service
        .image_workers
        .clone()
        .acquire_many_owned(2)
        .await
        .unwrap();
    let admit = |size: &str, n: u8| {
        service.create_image_task(
            &record.view.id,
            record.view.revision,
            &model_id,
            "synthetic".into(),
            ImageParameters {
                size: Some(size.into()),
                n: Some(n),
                ..Default::default()
            },
            vec![],
        )
    };
    // The catalog allows ten results. Only two were requested.
    let pair = 1024 * 1024 * 2;
    fill_budget(&service, pair - 1);
    assert_eq!(admit("1024x1024", 2).unwrap_err().code, "image_disk_limit");
    fill_budget(&service, pair);
    let first = admit("1024x1024", 2).unwrap();
    fill_budget(&service, pair + AUTO_BYTES - 1);
    assert_eq!(admit("auto", 1).unwrap_err().code, "image_disk_limit");
    fill_budget(&service, pair + AUTO_BYTES);
    let second = admit("auto", 1).unwrap();
    let mut first_snapshot = service.scoped_task(&first.id).unwrap();
    service.claim_image_send(&mut first_snapshot).unwrap();
    let mut second_snapshot = service.scoped_task(&second.id).unwrap();
    fill_budget(&service, pair + AUTO_BYTES - 1);
    assert_eq!(
        service
            .claim_image_send(&mut second_snapshot)
            .unwrap_err()
            .code,
        "image_disk_limit"
    );
    // Once the first result is staged, only its actual files consume space.
    first_snapshot.task.state = "saving".into();
    first_snapshot.task.image_ids = vec![uuid(), uuid()];
    service.persist_task(&first_snapshot).unwrap();
    fill_budget(&service, AUTO_BYTES);
    service.claim_image_send(&mut second_snapshot).unwrap();
    service.cancel_image_task(&first.id).unwrap();
    service.cancel_image_task(&second.id).unwrap();
}

#[test]
fn estimates_keep_large_outputs_usable_and_respect_the_response_ceiling() {
    let estimate = |size: &str, n| {
        images::estimated_output_bytes(&ImageParameters {
            size: Some(size.into()),
            n: Some(n),
            ..Default::default()
        })
    };
    assert_eq!(estimate("auto", 1), AUTO_BYTES);
    assert_eq!(estimate("3840x2160", 3), 3840 * 2160 * 3);
    assert!(estimate("3840x2160", 3) < LIMIT);
    assert_eq!(
        estimate("3840x2160", 10),
        images::MAX_RESPONSE_BYTES / 4 * 3
    );
}

#[tokio::test]
async fn memory_only_result_survives_failed_retries_but_cannot_block_updates_after_restart() {
    for reboot in [false, true] {
        let (_dir, service, record) = ready();
        let path = fill_budget(&service, AUTO_BYTES);
        let competing_file = path.clone();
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
                // Only consume the remaining space once the request is already in flight.
                fs::File::create(&competing_file)
                    .unwrap()
                    .set_len(LIMIT)
                    .unwrap();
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
        fill_budget(&service, AUTO_BYTES + bytes.len() as u64 - 1);
        assert_eq!(
            service
                .ensure_image_output_space(&ImageParameters::default(), None)
                .unwrap_err()
                .code,
            "image_disk_limit"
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
