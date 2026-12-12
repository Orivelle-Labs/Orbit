use super::*;
use std::fs;

fn import(service: &Service, record: &ConnectionRecord, count: usize) -> Vec<InputRecord> {
    let source = service.store.root.join("user-original.png");
    fs::write(&source, export_png(16, 16, 42)).unwrap();
    service
        .import_inputs(&record.view.id, &vec![source; count])
        .unwrap()
        .into_iter()
        .map(|input| service.store.get("input", &input.id).unwrap().unwrap())
        .collect()
}

fn release(service: &Service, record: &ConnectionRecord, inputs: &[InputRecord]) {
    let ids: Vec<_> = inputs.iter().map(|input| input.view.id.clone()).collect();
    service
        .release_image_inputs(&record.view.account_id, &record.view.id, &ids)
        .unwrap();
}

fn check(service: &Service, input: &InputRecord, expected: bool) {
    let store = &service.store;
    assert_eq!(
        store
            .get::<InputRecord>("input", &input.view.id)
            .unwrap()
            .is_some(),
        expected
    );
    assert_eq!(
        store.root.join("inputs").join(&input.file_name).is_file(),
        expected
    );
    assert_eq!(
        store
            .root
            .join("previews")
            .join(format!("{}.png", input.view.id))
            .is_file(),
        expected
    );
}

fn restart(service: Arc<Service>, vault: &Arc<FakeVault>) -> Arc<Service> {
    let root = service.store.root.clone();
    drop(service);
    let store = Arc::new(Store::open(&root).unwrap());
    Service::new(store, vault.clone(), SystemPaths::isolated(&root).unwrap()).unwrap()
}

#[test]
fn repeated_import_and_removal_returns_quota_without_touching_originals() {
    let (_dir, service, _vault, record, _) = setup();
    for _ in 0..4 {
        let inputs = import(&service, &record, 2);
        assert_ne!(inputs[0].view.id, inputs[1].view.id);
        let size = inputs[0].view.bytes;
        assert_eq!(service.image_storage_usage().unwrap().input_bytes, size * 2);
        release(&service, &record, &inputs[0..1]);
        check(&service, &inputs[0], false);
        check(&service, &inputs[1], true);
        assert_eq!(service.image_storage_usage().unwrap().input_bytes, size);
        release(&service, &record, &inputs);
        check(&service, &inputs[1], false);
        assert_eq!(service.image_storage_usage().unwrap().input_bytes, 0);
    }
    assert_eq!(
        fs::read(service.store.root.join("user-original.png")).unwrap(),
        export_png(16, 16, 42)
    );
}

#[test]
fn capacity_and_revision_are_checked_before_reading_the_first_file() {
    let (_dir, service, _vault, record, _) = setup();
    let view = &record.view;
    let paths = vec![PathBuf::from("nonexistent"); 2];
    for remaining in [0, 1, 17] {
        assert_eq!(
            service
                .import_selected_inputs(&view.id, view.revision, remaining, &paths)
                .unwrap_err()
                .code,
            "image_input_limit_exceeded"
        );
    }
    assert_eq!(
        service
            .import_selected_inputs(&view.id, view.revision + 1, 2, &paths)
            .unwrap_err()
            .code,
        "connection_conflict"
    );
    assert_eq!(service.image_storage_usage().unwrap().input_bytes, 0);
}

#[test]
fn a_late_release_validates_the_whole_old_scope_after_switching_connections() {
    let (_dir, service, _vault, record, _) = setup();
    let mut inputs = import(&service, &record, 2);
    let id = &inputs[0].view.id;
    let ids = [id.clone(), inputs[1].view.id.clone()];
    let other = uuid();
    let account = &record.view.account_id;
    inputs[1].connection_id.clone_from(&other);
    service
        .store
        .put("input", &ids[1], account, &inputs[1])
        .unwrap();
    for (owner, connection) in [
        (account.as_str(), record.view.id.as_str()),
        ("different", other.as_str()),
    ] {
        assert_eq!(
            service
                .release_image_inputs(owner, connection, &ids)
                .unwrap_err()
                .code,
            "input_scope_mismatch"
        );
        check(&service, &inputs[0], true);
        check(&service, &inputs[1], true);
    }
    service.store.set_meta("active_connection", "").unwrap();
    release(&service, &record, &inputs[0..1]);
    check(&service, &inputs[0], false);
    check(&service, &inputs[1], true);
}

#[test]
fn shared_input_and_mask_survive_until_last_draft_or_worker_finishes() {
    let (_dir, service, _vault, record, _) = setup();
    let inputs = import(&service, &record, 3);
    let mut first = task_snapshot(&record);
    first.inputs = vec![inputs[0].clone()];
    first.mask = Some(inputs[1].clone());
    first.task.state = "queued".into();
    let mut second = task_snapshot(&record);
    second.inputs = first.inputs.clone();
    second.markup = Some(inputs[2].clone());
    second.task.state = "sending".into();
    service.persist_task(&first).unwrap();
    service.persist_task(&second).unwrap();
    release(&service, &record, &inputs[..2]);
    for input in &inputs {
        check(&service, input, true);
    }
    service.cancel_image_task(&first.task.id).unwrap();
    check(&service, &inputs[0], true);
    check(&service, &inputs[1], false);
    second.task.state = "failed".into();
    service.persist_task(&second).unwrap();
    check(&service, &inputs[0], false);
    check(&service, &inputs[2], true);
    release(&service, &record, &inputs[2..]);
    check(&service, &inputs[2], false);
}

#[test]
fn crash_recovery_collects_abandoned_and_unpublished_inputs_only() {
    let (_dir, service, vault, record, _) = setup();
    let inputs = import(&service, &record, 2);
    let mut interrupted = task_snapshot(&record);
    interrupted.inputs.push(inputs[1].clone());
    interrupted.task.state = "waiting".into();
    service.persist_task(&interrupted).unwrap();
    let root = &service.store.root;
    let stray_name = format!("{}.png", uuid());
    let stray = root.join("inputs").join(&stray_name);
    let preview = root.join("previews").join(&stray_name);
    let unrelated = root.join("inputs").join("notes.png");
    for path in [&stray, &preview, &unrelated] {
        fs::write(path, b"fixture").unwrap();
    }
    let service = restart(service, &vault);
    for input in &inputs {
        check(&service, input, false);
    }
    assert!(!stray.exists() && !preview.exists());
    assert_eq!(fs::read(unrelated).unwrap(), b"fixture");
    assert_eq!(
        service
            .scoped_task(&interrupted.task.id)
            .unwrap()
            .task
            .state,
        "unconfirmed"
    );
}

#[test]
fn saved_retries_history_reedit_and_the_final_deleted_result_preserve_the_right_references() {
    let (_dir, service, vault, record, _) = setup();
    let inputs = import(&service, &record, 2);
    let mut snap = task_snapshot(&record);
    snap.inputs.push(inputs[0].clone());
    snap.markup = Some(inputs[1].clone());
    snap.maximum_results = 2;
    snap.task.state = "saving".into();
    snap.task.local_save_available = true;
    service.persist_task(&snap).unwrap();
    let received: Vec<_> = (0..2)
        .map(|n| {
            let bytes = export_png(16, 16, n);
            images::ReceivedImage {
                id: uuid(),
                info: images::validate_image(&bytes).unwrap(),
                bytes,
            }
        })
        .collect();
    let expected: u64 = received.iter().map(|i| i.bytes.len() as u64).sum();
    images::stage_received(&service.store, &snap, &received).unwrap();
    release(&service, &record, &inputs);
    let service = restart(service, &vault);
    assert_eq!(
        service.image_storage_usage().unwrap().pending_bytes,
        expected
    );
    for input in &inputs {
        check(&service, input, true);
    }
    let result = service.retry_local_save(&snap.task.id).unwrap();
    let usage = service.image_storage_usage().unwrap();
    assert_eq!((usage.output_bytes, usage.pending_bytes), (expected, 0));
    let service = restart(service, &vault);
    for input in &inputs {
        check(&service, input, true);
    }
    let draft = service
        .use_history_as_input(&result.image_ids[0], &record.view.id, record.view.revision)
        .unwrap();
    service
        .delete_history(&result.image_ids[..1], true)
        .unwrap();
    for input in &inputs {
        check(&service, input, true);
    }
    service
        .delete_history(&result.image_ids[1..], true)
        .unwrap();
    for input in &inputs {
        check(&service, input, false);
    }
    let usage = service.image_storage_usage().unwrap();
    assert_eq!(
        (usage.input_bytes, usage.output_bytes, usage.pending_bytes),
        (draft.bytes, 0, 0)
    );
    service
        .release_image_inputs(&record.view.account_id, &record.view.id, &[draft.id])
        .unwrap();
    assert_eq!(service.image_storage_usage().unwrap().input_bytes, 0);
}

#[test]
fn a_staged_id_alone_is_not_a_saved_output_after_a_crash() {
    let (_dir, service, vault, record, _) = setup();
    let input = import(&service, &record, 1).remove(0);
    let mut snapshot = task_snapshot(&record);
    snapshot.inputs.push(input.clone());
    snapshot.task.state = "saving".into();
    snapshot.task.image_ids = vec![uuid()];
    snapshot.task.local_save_available = true;
    service.persist_task(&snapshot).unwrap();
    let service = restart(service, &vault);
    let restored = service.scoped_task(&snapshot.task.id).unwrap();
    assert!(!restored.task.local_save_available);
    check(&service, &input, false);
}

#[test]
fn one_unremovable_input_does_not_block_startup_or_other_cleanup() {
    let (_dir, service, vault, record, _) = setup();
    let inputs = import(&service, &record, 2);
    let blocked = service.store.root.join("inputs").join(&inputs[0].file_name);
    fs::remove_file(&blocked).unwrap();
    fs::create_dir(&blocked).unwrap();
    let service = restart(service, &vault);
    assert!(blocked.is_dir());
    assert!(
        service
            .store
            .get::<InputRecord>("input", &inputs[0].view.id)
            .unwrap()
            .is_some()
    );
    check(&service, &inputs[1], false);
    fs::remove_dir(&blocked).unwrap();
    let service = restart(service, &vault);
    check(&service, &inputs[0], false);
}

#[test]
fn final_exit_releases_drafts_only_when_writes_are_allowed_and_preserves_workers() {
    let (_dir, service, _vault, record, _) = setup();
    let inputs = import(&service, &record, 2);
    let mut snapshot = task_snapshot(&record);
    snapshot.task.state = "queued".into();
    snapshot.inputs.push(inputs[0].clone());
    service.persist_task(&snapshot).unwrap();
    service.maintenance_active.store(true, Ordering::SeqCst);
    service.release_image_drafts_on_exit();
    check(&service, &inputs[1], true);
    service.maintenance_active.store(false, Ordering::SeqCst);
    service.release_image_drafts_on_exit();
    check(&service, &inputs[0], true);
    check(&service, &inputs[1], false);
    service.cancel_image_task(&snapshot.task.id).unwrap();
    check(&service, &inputs[0], false);
}
