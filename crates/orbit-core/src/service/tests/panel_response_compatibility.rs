use super::*;

#[test]
fn monthly_spending_is_not_derived_from_available_budget_or_legacy_caches() {
    let (_dir, _service, _vault, record, _) = setup();
    let mut wire = golden()["bootstrap_reply"]["data"].clone();
    wire["account"]["kind"] = json!("member");
    wire["budget"] = json!({
        "mode": "finite", "currency": "USD", "monthly_limit": "100.00",
        "monthly_spent": "13.50", "monthly_reserved": "2.00",
        "monthly_remaining": "84.50", "lifetime_remaining": "5.00", "remaining": "5.00"
    });
    let cache = map_account_cache(&wire, &record).unwrap();
    let budget = cache.account.budget.as_ref().unwrap();
    assert_eq!(budget.available.amount.as_deref(), Some("5.00"));
    assert_eq!(budget.monthly_spent.as_deref(), Some("13.50"));
    let mut legacy = serde_json::to_value(cache).unwrap();
    legacy["account"]["budget"]
        .as_object_mut()
        .unwrap()
        .remove("monthly_spent");
    let old: AccountCache = serde_json::from_value(legacy).unwrap();
    let budget = old.account.budget.unwrap();
    assert_eq!(budget.available.amount.as_deref(), Some("5.00"));
    assert!(budget.monthly_spent.is_none());
}

#[test]
fn image_models_with_stale_text_categories_are_excluded_from_conversation_catalogs() {
    let f = policy_fixture(ClientKind::Codex);
    let mut cache = f.service.account_cache(&f.record).unwrap();
    cache.models[0].capabilities.push("vision".into());
    let mut image = golden()["bootstrap_reply"]["data"]["models"][0].clone();
    image["id"] = json!("synthetic-image-alias");
    image["model_category"] = json!("text");
    image["capabilities"] = json!([
        "openai.responses",
        "anthropic.messages",
        "openai.images.generations"
    ]);
    cache
        .models
        .push(map_model(&image, "synthetic-model-revision").unwrap());
    assert!(
        cache
            .models
            .iter()
            .any(|model| model.id == "synthetic-image-alias")
    );
    assert!(
        f.service
            .codex_inputs(&cache)
            .iter()
            .all(|model| model.id != "synthetic-image-alias")
    );
    let plan = f.service.plan_codex(&f.record, &cache, &f.model).unwrap();
    assert!(plan.catalog().main_aliases().contains(&f.model));
    assert!(
        !plan
            .catalog()
            .main_aliases()
            .contains(&"synthetic-image-alias".into())
    );
}

#[test]
fn panel_cache_write_meters_preserve_current_and_legacy_tariffs() {
    for name in [
        "cache_write_5m",
        "cache_write_1h",
        "cache_write",
        "cache_write_30m",
        "cache_write_12h",
    ] {
        let price = json!({
            "currency": "USD", "status": "configured", "source": "configured_reference",
            "meters": [{"meter": name, "unit_size": 1_000_000, "unit_price": "1.23456789"}]
        });
        for reference in [false, true] {
            let mapped = map_price(&price, reference).unwrap();
            let rate = &mapped.as_ref().unwrap().rates[0];
            assert_eq!(rate.meter, name);
            assert_eq!(rate.unit_size, 1_000_000);
            assert_eq!(rate.unit_price.as_deref(), Some("1.23456789"));
        }
    }
    let unknown =
        json!({"meters": [{"meter": "future_unknown_meter", "unit_size": 1, "unit_price": "1"}]});
    assert_eq!(
        map_price(&unknown, false).unwrap_err().code,
        "invalid_panel_response"
    );
}

#[test]
fn panel_bootstrap_accepts_claude_cache_write_durations_without_losing_other_models() {
    let (_dir, _service, _vault, record, _) = setup();
    let mut wire = golden()["bootstrap_reply"]["data"].clone();
    let prices = json!({"currency": "USD", "status": "configured", "meters": [
        {"meter": "input", "unit_size": 1_000_000, "unit_price": "1.00"},
        {"meter": "cache_write_5m", "unit_size": 1_000_000, "unit_price": "1.25"},
        {"meter": "cache_write_1h", "unit_size": 1_000_000, "unit_price": "2.00"}
    ]});
    wire["models"][0]["sales_price"] = prices.clone();
    wire["models"][0]["reference_price"] = prices;
    let mapped = map_account_cache(&wire, &record).unwrap();
    assert_eq!(
        mapped.models.len(),
        wire["models"].as_array().unwrap().len()
    );
    assert_eq!(mapped.nodes.len(), wire["nodes"].as_array().unwrap().len());
    assert_eq!(
        mapped.models[0].sales_price.as_ref().unwrap().rates[1].meter,
        "cache_write_5m"
    );
    assert_eq!(
        mapped.models[0].official_price.as_ref().unwrap().rates[2].meter,
        "cache_write_1h"
    );
}

#[test]
#[ignore = "replays an explicitly supplied private Panel bootstrap capture without network or Vault access"]
fn captured_panel_bootstrap_maps_the_complete_account_catalog() {
    let path = std::env::var_os("ORBIT_PANEL_BOOTSTRAP_CAPTURE").expect("private capture path");
    let bytes = std::fs::read(path).unwrap();
    let wire: Value = serde_json::from_slice(&bytes).unwrap();
    let value = &wire["data"];
    let (_dir, service, _vault, mut record, _) = setup();
    record.view.account_id = text(&value["account"], "id").unwrap();
    record.installation_id = text(&value["meta"], "installation_id").unwrap();
    let mapped = map_account_cache(value, &record).unwrap();
    assert_eq!(
        mapped.models.len(),
        value["models"].as_array().unwrap().len()
    );
    assert_eq!(mapped.nodes.len(), value["nodes"].as_array().unwrap().len());
    assert_eq!(
        mapped.keys.len(),
        value["inference_keys"].as_array().unwrap().len()
    );
    assert!(mapped.models.iter().any(|model| {
        model
            .capabilities
            .iter()
            .any(|capability| capability == "openai.responses")
    }));
    assert!(mapped.models.iter().any(|model| {
        model
            .capabilities
            .iter()
            .any(|capability| capability == "anthropic.messages")
    }));
    let responses = service.codex_inputs(&mapped);
    // Compile-only scope: no credential is obtained and no configuration is applied.
    record.view.credential_revision = Some("synthetic-capture-replay".into());
    let planned = service
        .plan_codex(&record, &mapped, &responses[0].id)
        .unwrap();
    assert_eq!(planned.catalog().main_aliases().len(), responses.len());
    if let Some(path) = std::env::var_os("ORBIT_CODEX_CATALOG_OUTPUT") {
        let catalog_path = PathBuf::from(path);
        std::fs::write(&catalog_path, planned.catalog().bytes()).unwrap();
        if let Some(config_path) = std::env::var_os("ORBIT_CODEX_CONFIG_OUTPUT") {
            let candidate = codex_catalog_patch(
                None,
                "https://edge.invalid/v1",
                planned.catalog().default_alias(),
                Path::new("/fixture/helper"),
                "11111111-1111-4111-8111-111111111111",
                &catalog_path,
                planned.default_reasoning_effort(),
            )
            .unwrap();
            std::fs::write(config_path, candidate).unwrap();
        }
    }
}
