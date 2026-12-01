//! Real loopback HTTPS -> original Service -> SQLite -> restart/bootstrap.
//! Provider payload, clock facts and memory Vault are controlled. No IPC mock,
//! scripted Http transport, installed desktop client or paid supplier is used.
use super::*;
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

struct LocalPanel {
    root: tempfile::TempDir,
    child: Child,
    port: u16,
    ca: Vec<u8>,
}
impl Drop for LocalPanel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl LocalPanel {
    fn start() -> Self {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(".exclusive-native-fixture"), "task").unwrap();
        let config = root.path().join("certificate.conf");
        std::fs::write(&config, "[req]\ndistinguished_name=dn\nx509_extensions=ca\nprompt=no\n[dn]\nCN=orbit-e2e.test\n[ca]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n[leaf]\nsubjectAltName=DNS:orbit-e2e.test\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n").unwrap();
        assert!(
            Command::new("openssl")
                .args([
                    "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-config"
                ])
                .arg(&config)
                .arg("-keyout")
                .arg(root.path().join("ca-key.pem"))
                .arg("-out")
                .arg(root.path().join("ca.pem"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("openssl")
                .args(["req", "-new", "-newkey", "rsa:2048", "-nodes", "-config"])
                .arg(&config)
                .arg("-keyout")
                .arg(root.path().join("key.pem"))
                .arg("-out")
                .arg(root.path().join("request.pem"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("openssl")
                .args([
                    "x509",
                    "-req",
                    "-days",
                    "1",
                    "-CAcreateserial",
                    "-extensions",
                    "leaf",
                    "-extfile"
                ])
                .arg(&config)
                .arg("-in")
                .arg(root.path().join("request.pem"))
                .arg("-CA")
                .arg(root.path().join("ca.pem"))
                .arg("-CAkey")
                .arg(root.path().join("ca-key.pem"))
                .arg("-out")
                .arg(root.path().join("certificate.pem"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
        let python = std::env::var("ORBIT_TEST_PYTHON").unwrap_or_else(|_| "python3".into());
        let mut child = Command::new(python)
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/support/exclusive-native-panel.py"
            ))
            .arg(root.path())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut port = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut port)
            .unwrap();
        let port = port.trim().parse().expect("local HTTPS fixture must start");
        let ca = std::fs::read(root.path().join("ca.pem")).unwrap();
        Self {
            root,
            child,
            port,
            ca,
        }
    }
    fn reply(&self, install: &Installation, body: &Value, delay: u64) {
        std::fs::write(
            self.root.path().join("reply.json"),
            serde_json::to_vec(&json!({"installation_id":install.id,"body":body,"delay_ms":delay}))
                .unwrap(),
        )
        .unwrap();
    }
    fn observed(&self) -> Value {
        std::fs::read(self.root.path().join("observed.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(json!({"requests":0}))
    }
    fn native(&self, service: Arc<Service>) -> Arc<Service> {
        let mut service =
            Arc::try_unwrap(service).unwrap_or_else(|_| panic!("exclusive task Service required"));
        service.http = Http::for_local_tls_acceptance(&self.ca, self.port).unwrap();
        Arc::new_cyclic(|weak| {
            service.self_reference = weak.clone();
            service
        })
    }
}

fn exclusive_body(
    record: &ConnectionRecord,
    install: &Installation,
    state: &str,
    order_revision: u64,
    assignment: u64,
) -> Value {
    let mut wire = golden()["bootstrap_reply"]["data"].clone();
    wire["meta"]["installation_id"] = json!(install.id);
    wire["account"]["kind"] = json!("self_funded");
    wire["wallet"] = json!({"amount":"0.00000000","currency":"CNY"});
    let now = chrono::Utc::now();
    let mut exclusive: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/contracts/exclusive-accounts.json"
    )))
    .unwrap();
    exclusive = exclusive["exclusive_projection"].clone();
    exclusive["order_revision"] = json!(order_revision);
    exclusive["assignment_revision"] = json!(assignment);
    exclusive["assignment_delivered"] = json!(state == "active");
    exclusive["state"] = json!(state);
    exclusive["delivered_at"] = json!((now - chrono::Duration::minutes(10)).to_rfc3339());
    exclusive["starts_at"] = exclusive["delivered_at"].clone();
    exclusive["ends_at"] = json!((now + chrono::Duration::hours(4)).to_rfc3339());
    exclusive["upstream_usage"]["windows"][0]["used_percent"] =
        json!(if assignment == 1 { 35 } else { 67 });
    exclusive["order_usage"]["tokens"] = json!(if assignment == 1 { 0 } else { 600 });
    exclusive["order_usage"]["input_tokens"] = exclusive["order_usage"]["tokens"].clone();
    exclusive["order_usage"]["output_tokens"] = json!(0);
    exclusive["segments"] = json!([]);
    if state == "awaiting_assignment" {
        for key in [
            "assignment_revision",
            "delivered_at",
            "starts_at",
            "ends_at",
            "remaining_seconds",
        ] {
            exclusive[key] = Value::Null;
        }
        exclusive["upstream_usage"] =
            json!({"status":"unavailable","read_at":null,"updated_at":null,"windows":[]});
    }
    if state == "expired" {
        exclusive["ends_at"] = json!((now - chrono::Duration::seconds(1)).to_rfc3339());
        exclusive["upstream_usage"]["status"] = json!("historical");
        exclusive["remaining_seconds"] = json!(0);
    }
    let key = record.api_key_id.as_ref().unwrap();
    let model = &wire["models"][0];
    wire["session_packages"] = json!([{"contract":"session-packages-v3","api_key_id":key,"binding_revision":1,
        "order_id":"exclusive-original-order","name":"Controlled native exclusive","kind":"exclusive_account","state":state,"currency":"CNY",
        "starts_at":exclusive["starts_at"],"ends_at":exclusive["ends_at"],"remaining":{"tokens":null,"amount":null,"concurrency":null,"rpm":null},
        "reserved":{"tokens":0,"amount":"0.00000000","generations":0},"concurrency":null,"rpm":null,"max_input_tokens":null,"max_output_tokens":null,
        "sources":["openai_subscription"],"model_ids":[model["id"]],"models":[{"id":model["id"],"slug":model["id"],"display_name":model["display_name"]}],
        "payg_fallback":false,"exclusive":exclusive}]);
    wire["meta"]["session_package_freshness"] = json!({"captured_at":now.to_rfc3339(),"expires_at":(now+chrono::Duration::seconds(30)).to_rfc3339(),"refresh_after_ms":30000,"scope":format!("member:{}:keys:exclusive-{order_revision}",record.view.account_id)});
    wire
}

fn bootstrap_package(service: &Service) -> SessionPackageStatusView {
    let state = service.bootstrap().unwrap();
    let account = state.session.account.unwrap();
    assert_eq!(
        account.wallet.unwrap().amount.as_deref(),
        Some("0.00000000")
    );
    assert_eq!(
        state.connections[0].api_key_id,
        service.record(&state.connections[0].id).unwrap().api_key_id
    );
    assert_eq!(state.session.inference_credential_status, "ready");
    assert_eq!(account.session_packages.len(), 1);
    account.session_packages.into_iter().next().unwrap()
}

fn local_connection(
    panel: &LocalPanel,
) -> (
    tempfile::TempDir,
    Arc<Service>,
    Arc<FakeVault>,
    ConnectionRecord,
    Installation,
) {
    let (dir, original, vault, mut record, _) = setup();
    let service = panel.native(original);
    let install = Installation::create(
        &format!("https://orbit-e2e.test:{}", panel.port),
        vault.as_ref(),
    )
    .unwrap();
    record.view.panel_origin = install.origin.clone();
    record.installation_id = install.id.clone();
    service
        .store
        .put(
            "installation",
            &sha256(install.origin.as_bytes()),
            &install.origin,
            &install,
        )
        .unwrap();
    service
        .store
        .put(
            "connection",
            &record.view.id,
            &record.view.account_id,
            &record,
        )
        .unwrap();
    service
        .store
        .set_meta(
            &authorization_epoch_reference(&install.origin, &install.id, &record.view.account_id),
            "1",
        )
        .unwrap();
    let mut token = token_reply()["data"].clone();
    token["installation_id"] = json!(install.id);
    let (_, session) = serde_json::from_value::<TokenResponse>(token)
        .unwrap()
        .into_session(&install)
        .unwrap();
    service.save_session(&record, session).unwrap();
    service
        .accept_credential(
            &mut record,
            &install,
            serde_json::from_value(golden()["credential_reply"]["data"].clone()).unwrap(),
        )
        .unwrap();
    (dir, service, vault, record, install)
}

#[tokio::test]
async fn exclusive_v3_real_https_service_sqlite_restart_keeps_zero_wallet_and_assignment_frontier()
{
    let panel = LocalPanel::start();
    let (_dir, service, vault, record, install) = local_connection(&panel);
    let mut wire = exclusive_body(&record, &install, "awaiting_assignment", 1, 1);
    panel.reply(&install, &wire, 0);
    service
        .refresh_account(&record.view.id, record.view.revision)
        .await
        .unwrap();
    let waiting = bootstrap_package(&service);
    assert!(waiting.starts_at.is_none() && waiting.ends_at.is_none());
    let waiting = waiting.exclusive.unwrap();
    assert_eq!(waiting.assignment_delivered, Some(false));
    assert!(waiting.upstream_usage.windows.is_empty());

    wire = exclusive_body(&record, &install, "active", 2, 1);
    panel.reply(&install, &wire, 0);
    service
        .refresh_account(&record.view.id, record.view.revision)
        .await
        .unwrap();
    let first = bootstrap_package(&service).exclusive.unwrap();
    assert_eq!(first.assignment_delivered, Some(true));
    assert_eq!(first.upstream_usage.windows[0].used_percent, Some(35.0));
    assert_eq!(first.order_usage.tokens, Some(0));
    let root = service.store.root.clone();
    let paths = service.paths.clone();
    let freshness = service
        .bootstrap()
        .unwrap()
        .session
        .account
        .unwrap()
        .session_package_freshness;
    drop(service);
    let reopened = Arc::new(Store::open(&root).unwrap());
    let service = panel.native(Service::new(reopened, vault.clone(), paths).unwrap());
    let restored = bootstrap_package(&service).exclusive.unwrap();
    assert_eq!(restored.assignment_revision, Some(1));
    assert_eq!(restored.assignment_delivered, Some(true));
    assert_eq!(
        serde_json::to_value(freshness).unwrap(),
        serde_json::to_value(
            service
                .bootstrap()
                .unwrap()
                .session
                .account
                .unwrap()
                .session_package_freshness
        )
        .unwrap()
    );
    assert_eq!(panel.observed()["requests"], 2);

    wire = exclusive_body(&record, &install, "active", 3, 2);
    panel.reply(&install, &wire, 0);
    service
        .refresh_account(&record.view.id, record.view.revision)
        .await
        .unwrap();
    let second = bootstrap_package(&service).exclusive.unwrap();
    assert_eq!(second.assignment_revision, Some(2));
    assert_eq!(second.order_usage.tokens, Some(600));
    assert_eq!(second.upstream_usage.windows[0].used_percent, Some(67.0));
    let old = exclusive_body(&record, &install, "active", 2, 1);
    panel.reply(&install, &old, 0);
    assert_eq!(
        service
            .refresh_account(&record.view.id, record.view.revision)
            .await
            .unwrap_err()
            .code,
        "connection_conflict"
    );
    assert_eq!(
        bootstrap_package(&service)
            .exclusive
            .unwrap()
            .assignment_revision,
        Some(2)
    );
    wire["session_packages"][0] = json!({"contract":"session-packages-v3","api_key_id":record.api_key_id,"binding_revision":1,"state":"unavailable","reason":"not_authorized"});
    panel.reply(&install, &wire, 0);
    service
        .refresh_account(&record.view.id, record.view.revision)
        .await
        .unwrap();
    assert!(bootstrap_package(&service).exclusive.is_none());
    let root = service.store.root.clone();
    let paths = service.paths.clone();
    drop(service);
    let service = panel
        .native(Service::new(Arc::new(Store::open(&root).unwrap()), vault.clone(), paths).unwrap());
    panel.reply(&install, &old, 0);
    assert_eq!(
        service
            .refresh_account(&record.view.id, record.view.revision)
            .await
            .unwrap_err()
            .code,
        "connection_conflict"
    );
    assert!(bootstrap_package(&service).exclusive.is_none());
    wire = exclusive_body(&record, &install, "expired", 4, 2);
    panel.reply(&install, &wire, 0);
    service
        .refresh_account(&record.view.id, record.view.revision)
        .await
        .unwrap();
    let history = bootstrap_package(&service);
    assert_eq!(history.state, "expired");
    assert_eq!(
        history.exclusive.unwrap().upstream_usage.status,
        "historical"
    );
    panel.reply(&install, &wire, 150);
    let pending = {
        let service = service.clone();
        let id = record.view.id.clone();
        let revision = record.view.revision;
        tokio::spawn(async move { service.refresh_account(&id, revision).await })
    };
    for _ in 0..100 {
        if panel.observed()["requests"] == 8 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut changed = service.record(&record.view.id).unwrap();
    changed.view.revision += 1;
    service
        .store
        .put(
            "connection",
            &changed.view.id,
            &changed.view.account_id,
            &changed,
        )
        .unwrap();
    assert_eq!(
        pending.await.unwrap().unwrap_err().code,
        "connection_conflict"
    );
    assert_eq!(bootstrap_package(&service).state, "expired");
    let observed = panel.observed();
    assert_eq!(observed["requests"], 8);
    assert_eq!(observed["authenticated"], 8);
    assert_eq!(observed["unexpected"], 0);
}

#[tokio::test]
async fn image_count_contract_real_https_native_cache_keeps_actual_token_model_prices_and_budget_basis()
 {
    let panel = LocalPanel::start();
    let (_dir, service, vault, record, install) = local_connection(&panel);
    let mut wire = exclusive_body(&record, &install, "active", 1, 1);
    let fixture: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/contracts/image-count-packages.json"
    )))
    .unwrap();
    let mut row = fixture["projection"].clone();
    row["api_key_id"] = json!(record.api_key_id);
    row["starts_at"] = json!((chrono::Utc::now() - chrono::Duration::minutes(10)).to_rfc3339());
    row["ends_at"] = json!((chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339());
    wire["session_packages"] = json!([row]);
    let models = wire["models"].as_array_mut().unwrap();
    let model = models
        .iter_mut()
        .find(|m| m["model_category"] == "image")
        .unwrap();
    let image_id = model["id"].as_str().unwrap().to_owned();
    model["image_billing_mode"] = json!("image_tokens_v1");
    model["sales_price"]["meters"] = json!([
        {"meter":"text_input","unit_size":1000000,"unit_price":"8.000000000000"},
        {"meter":"image_output","unit_size":1000000,"unit_price":"32.000000000000"}]);
    wire["session_packages"][0]["model_ids"] = json!([image_id]);
    wire["session_packages"][0]["models"] =
        json!([{"id":image_id,"slug":image_id,"display_name":"Controlled Token image model"}]);
    panel.reply(&install, &wire, 0);
    service
        .refresh_account(&record.view.id, record.view.revision)
        .await
        .unwrap();
    let row = bootstrap_package(&service);
    assert_eq!(row.contract.as_deref(), Some("image-count-packages-v1"));
    assert_eq!(row.budget_basis.as_deref(), Some("image_count_only_v1"));
    assert_eq!(row.images.unwrap().advanced.unwrap().remaining, 5);
    assert!(row.remaining_amount.is_none() && row.remaining_tokens.is_none());
    let price = service
        .account_cache(&record)
        .unwrap()
        .models
        .into_iter()
        .find(|m| m.id == image_id)
        .unwrap();
    assert_eq!(price.image_billing_mode.as_deref(), Some("image_tokens_v1"));
    let price = price.sales_price.unwrap();
    assert_eq!(price.rates[0].unit_price.as_deref(), Some("8.000000000000"));
    assert_eq!(
        price.rates[1].unit_price.as_deref(),
        Some("32.000000000000")
    );
    let root = service.store.root.clone();
    let paths = service.paths.clone();
    drop(service);
    let service =
        panel.native(Service::new(Arc::new(Store::open(&root).unwrap()), vault, paths).unwrap());
    assert_eq!(
        bootstrap_package(&service).budget_basis.as_deref(),
        Some("image_count_only_v1")
    );
    wire["session_packages"][0]["budget_basis"] = json!("future_basis");
    panel.reply(&install, &wire, 0);
    service
        .refresh_account(&record.view.id, record.view.revision)
        .await
        .unwrap();
    let masked = bootstrap_package(&service);
    assert_eq!(masked.state, "unknown");
    assert!(masked.budget_basis.is_none() && masked.images.is_none());
    assert_eq!(panel.observed()["requests"], 2);
    assert_eq!(panel.observed()["unexpected"], 0);
}

#[tokio::test]
async fn exclusive_42_windows_survive_real_https_cache_restart_and_public_ipc_without_truncation() {
    let panel = LocalPanel::start();
    let (_dir, service, vault, record, install) = local_connection(&panel);
    let mut wire = exclusive_body(&record, &install, "active", 1, 1);
    let fixture: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/contracts/exclusive-windows.json"
    )))
    .unwrap();
    wire["session_packages"][0]["exclusive"]["upstream_usage"] = fixture["upstream_usage"].clone();
    panel.reply(&install, &wire, 0);
    service
        .refresh_account(&record.view.id, record.view.revision)
        .await
        .unwrap();
    let current = bootstrap_package(&service);
    assert_eq!(
        current
            .exclusive
            .as_ref()
            .unwrap()
            .upstream_usage
            .windows
            .len(),
        42
    );
    let ipc = serde_json::to_value(service.bootstrap().unwrap()).unwrap();
    assert_eq!(
        ipc["session"]["account"]["session_packages"][0]["exclusive"]["upstream_usage"]["windows"]
            .as_array()
            .unwrap()
            .len(),
        42
    );
    let root = service.store.root.clone();
    let paths = service.paths.clone();
    drop(service);
    let service =
        panel.native(Service::new(Arc::new(Store::open(&root).unwrap()), vault, paths).unwrap());
    let restored = bootstrap_package(&service);
    let restored_windows = &restored.exclusive.as_ref().unwrap().upstream_usage.windows;
    assert_eq!(restored_windows.len(), 42);
    assert_eq!(restored_windows[2].used_percent, Some(0.0));
    assert_eq!(
        restored_windows[2].label,
        fixture["upstream_usage"]["windows"][2]["label"]
            .as_str()
            .unwrap()
    );
    assert!(restored_windows[3].used_percent.is_none());
    assert_eq!(
        restored_windows[41].id,
        fixture["upstream_usage"]["windows"][41]["id"]
            .as_str()
            .unwrap()
    );
    assert_eq!(panel.observed()["requests"], 1);
    assert_eq!(panel.observed()["authenticated"], 1);
    assert_eq!(panel.observed()["unexpected"], 0);
}
