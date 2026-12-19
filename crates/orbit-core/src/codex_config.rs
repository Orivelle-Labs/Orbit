//! The default Codex route is shared with other provider switchers. Work on the
//! effective TOML fields and keep the byte-level snapshots in the journal.
use crate::{
    config::MAX_CONFIG_BYTES,
    error::{Result, fail},
    identity::{sha256, validate_uuid},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use toml_edit::{DocumentMut, Item, Table, TableLike, Value, value};

const PROVIDER: &str = "orivelle_orbit";
pub(crate) const SEARCH_HEADER: &str = "X-Orivelle-DeepSeek-Web-Search";
pub(crate) const ROUTING: [&str; 4] = [
    "model",
    "model_provider",
    "model_catalog_json",
    "model_reasoning_effort",
];

pub(crate) fn document(bytes: Option<&[u8]>) -> Result<DocumentMut> {
    let text = std::str::from_utf8(bytes.unwrap_or_default())
        .map_err(|_| fail("codex_configuration_invalid"))?;
    text.trim_start_matches('\u{feff}')
        .parse()
        .map_err(|_| fail("codex_configuration_invalid"))
}

fn render(doc: &DocumentMut, source: Option<&[u8]>) -> Result<Vec<u8>> {
    let source = source.unwrap_or_default();
    let mut text = doc.to_string();
    if source.windows(2).any(|pair| pair == b"\r\n")
        && !source
            .split_inclusive(|&b| b == b'\n')
            .any(|line| line.ends_with(b"\n") && !line.ends_with(b"\r\n"))
    {
        text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if source.starts_with(&[0xef, 0xbb, 0xbf]) {
        text.insert(0, '\u{feff}');
    }
    if text.len() as u64 > MAX_CONFIG_BYTES {
        return Err(fail("invalid_configuration"));
    }
    Ok(text.into_bytes())
}

fn active_profile(doc: &DocumentMut) -> Result<Option<&str>> {
    let Some(selector) = doc.get("profile") else {
        return Ok(None);
    };
    let name = selector
        .as_str()
        .ok_or_else(|| fail("codex_config_override_unverified"))?;
    doc.get("profiles")
        .and_then(|profiles| profiles.get(name))
        .and_then(Item::as_table_like)
        .ok_or_else(|| fail("codex_config_override_unverified"))?;
    Ok(Some(name))
}

fn profile<'a>(doc: &'a DocumentMut, name: Option<&str>) -> Option<&'a dyn TableLike> {
    doc.get("profiles")?.get(name?)?.as_table_like()
}

fn provider<'a>(doc: &'a DocumentMut, id: &str) -> Option<&'a Item> {
    doc.get("model_providers")?.get(id)
}

fn orbit_slot(id: &str) -> bool {
    id == PROVIDER
        || id
            .strip_prefix("orivelle_orbit_")
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

fn slot(doc: &DocumentMut, binding: &str, helper: &Path) -> Result<String> {
    let providers = doc
        .get("model_providers")
        .map(|item| {
            item.as_table_like()
                .ok_or_else(|| fail("codex_configuration_invalid"))
        })
        .transpose()?;
    if let Some(id) = doc
        .get("model_provider")
        .and_then(Item::as_str)
        .filter(|id| orbit_slot(id))
        && let Some(auth) = provider(doc, id).and_then(|p| p.get("auth"))
        && auth.get("command").and_then(Item::as_str) == helper.to_str()
        && let Some(args) = auth.get("args").and_then(Item::as_array)
        && args.len() == 2
        && args.get(0).and_then(Value::as_str) == Some("codex")
        && args.get(1).and_then(Value::as_str) == Some(binding)
    {
        return Ok(id.into());
    }
    let mut reserved: BTreeSet<&str> = providers
        .into_iter()
        .flat_map(|p| p.iter().map(|(id, _)| id))
        .collect();
    reserved.extend(doc.get("model_provider").and_then(Item::as_str));
    if let Some(profiles) = doc.get("profiles").and_then(Item::as_table_like) {
        reserved.extend(
            profiles
                .iter()
                .filter_map(|(_, p)| p.get("model_provider")?.as_str()),
        );
    }
    if !reserved.contains(PROVIDER) {
        return Ok(PROVIDER.into());
    }
    // Every rejected name is an existing table entry, so the loop is bounded by the input.
    Ok((2..)
        .map(|i| format!("{PROVIDER}_{i}"))
        .find(|name| !reserved.contains(name.as_str()))
        .unwrap())
}

fn set_field(table: &mut dyn TableLike, key: &str, item: Option<&Item>) {
    match item {
        Some(item) => {
            if let Some(existing) = table.get_mut(key) {
                if canonical(Some(existing)) == canonical(Some(item)) {
                    return;
                }
                let mut next = item.clone();
                if let Some(old) = existing.as_value() {
                    next.make_value();
                    if let Some(new) = next.as_value_mut() {
                        *new.decor_mut() = old.decor().clone();
                    }
                }
                *existing = next;
            } else {
                table.insert(key, item.clone());
            }
        }
        None => {
            table.remove(key);
        }
    }
}

pub(crate) fn patch(
    original: Option<&[u8]>,
    base_url: &str,
    model: &str,
    helper: &Path,
    binding: &str,
    catalog: Option<(&Path, Option<&str>)>,
) -> Result<Vec<u8>> {
    validate_uuid(binding)?;
    let url = url::Url::parse(base_url).map_err(|_| fail("invalid_configuration"))?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || !helper.is_absolute()
        || model.is_empty()
        || model.len() > 255
    {
        return Err(fail("invalid_configuration"));
    }
    let mut doc = document(original)?;
    let active = active_profile(&doc)?.map(str::to_owned);
    for section in [
        Some(doc.as_table() as &dyn TableLike),
        profile(&doc, active.as_deref()),
    ]
    .into_iter()
    .flatten()
    {
        if ROUTING
            .iter()
            .filter_map(|k| section.get(k))
            .any(|i| i.as_str().is_none())
        {
            return Err(fail("codex_configuration_invalid"));
        }
    }
    let id = slot(&doc, binding, helper)?;
    let mut route = vec![("model", value(model)), ("model_provider", value(&id))];
    if let Some((path, effort)) = catalog {
        if !path.is_absolute()
            || effort.is_some_and(|effort| {
                effort.is_empty()
                    || effort.len() > 128
                    || !effort.bytes().all(|b| b.is_ascii_graphic())
            })
        {
            return Err(fail("invalid_configuration"));
        }
        route.push((
            "model_catalog_json",
            value(path.to_str().ok_or_else(|| fail("invalid_path"))?),
        ));
        route.push((
            "model_reasoning_effort",
            effort.map(value).unwrap_or(Item::None),
        ));
    }
    for (key, item) in &route {
        set_field(doc.as_table_mut(), key, (!item.is_none()).then_some(item));
    }
    if let Some(name) = active {
        let section = doc["profiles"][&name]
            .as_table_like_mut()
            .ok_or_else(|| fail("codex_config_override_unverified"))?;
        for (key, item) in &route {
            if section.contains_key(key) {
                set_field(section, key, (!item.is_none()).then_some(item));
            }
        }
    }
    if doc.get("model_providers").is_none() {
        let mut parent = Table::new();
        parent.set_implicit(true);
        doc["model_providers"] = Item::Table(parent);
    }
    let providers = doc["model_providers"]
        .as_table_like_mut()
        .ok_or_else(|| fail("invalid_configuration"))?;
    if let Some(existing) = providers.get_mut(&id) {
        let existing = existing
            .as_table_like_mut()
            .ok_or_else(|| fail("codex_configuration_invalid"))?;
        set_field(existing, "base_url", Some(&value(base_url)));
    } else {
        let mut auth = Table::new();
        auth["command"] = value(helper.to_str().ok_or_else(|| fail("invalid_path"))?);
        auth["args"] = value(["codex", binding].into_iter().collect::<toml_edit::Array>());
        auth["timeout_ms"] = value(5000);
        auth["refresh_interval_ms"] = value(300000);
        let mut p = Table::new();
        p["name"] = value("Orivelle Orbit");
        p["base_url"] = value(base_url);
        p["wire_api"] = value("responses");
        p["auth"] = Item::Table(auth);
        providers.insert(&id, Item::Table(p));
    }
    // Keep the full catalog and the user's search mode. Only a compatible
    // DeepSeek Flash route consumes this marker, after model resolution.
    let provider = providers
        .get_mut(&id)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| fail("codex_configuration_invalid"))?;
    if !provider.contains_key("http_headers") {
        provider.insert("http_headers", value(toml_edit::InlineTable::new()));
    }
    let headers = provider
        .get_mut("http_headers")
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| fail("codex_configuration_invalid"))?;
    set_field(headers, SEARCH_HEADER, Some(&value("native-v1")));
    render(&doc, original)
}

// Canonicalize just the compared fields. Table order, quoting, whitespace and
// comments are not changes of routing authority.
fn semantic(v: &Value) -> serde_json::Value {
    use serde_json::json;
    match v {
        Value::InlineTable(t) => json!(
            t.iter()
                .map(|(k, v)| (k, semantic(v)))
                .collect::<BTreeMap<_, _>>()
        ),
        Value::Array(a) => json!(a.iter().map(semantic).collect::<Vec<_>>()),
        Value::String(s) => json!(["string", s.value()]),
        Value::Integer(i) => json!(["integer", i.value()]),
        Value::Boolean(b) => json!(["boolean", b.value()]),
        Value::Float(f) => json!(["float", f.value().to_bits()]),
        Value::Datetime(d) => json!(["datetime", d.value().to_string()]),
    }
}
fn fields(section: Option<&dyn TableLike>) -> Vec<Option<serde_json::Value>> {
    ROUTING
        .iter()
        .map(|key| canonical(section.and_then(|s| s.get(key))))
        .collect()
}
fn canonical(item: Option<&Item>) -> Option<serde_json::Value> {
    item.and_then(|i| i.clone().into_value().ok())
        .map(|v| semantic(&v))
}

pub(crate) fn routing_revision(bytes: Option<&[u8]>, slot: &str) -> Result<String> {
    revision(bytes, slot, true)
}

/// Model and effort are user preferences. The provider, helper and catalog
/// remain the authority for an existing integration.
pub(crate) fn integration_revision(bytes: Option<&[u8]>, slot: &str) -> Result<String> {
    revision(bytes, slot, false)
}

fn revision(bytes: Option<&[u8]>, slot: &str, preferences: bool) -> Result<String> {
    let doc = document(bytes)?;
    let name = active_profile(&doc)?;
    let fields = |section: Option<&dyn TableLike>| {
        if preferences {
            fields(section)
        } else {
            ["model_provider", "model_catalog_json"]
                .into_iter()
                .map(|key| canonical(section.and_then(|s| s.get(key))))
                .collect()
        }
    };
    for section in [Some(doc.as_table() as &dyn TableLike), profile(&doc, name)]
        .into_iter()
        .flatten()
    {
        if ROUTING
            .iter()
            .filter_map(|key| section.get(key))
            .any(|item| item.as_str().is_none())
        {
            return Err(fail("codex_configuration_invalid"));
        }
    }
    let selected = profile(&doc, name)
        .and_then(|p| p.get("model_provider"))
        .or_else(|| doc.get("model_provider"))
        .and_then(Item::as_str);
    let data = (
        slot,
        name,
        fields(Some(doc.as_table())),
        fields(profile(&doc, name)),
        canonical(provider(&doc, slot)),
        selected.and_then(|id| canonical(provider(&doc, id))),
        if selected.unwrap_or("openai") == "openai" {
            canonical(doc.get("openai_base_url"))
        } else {
            None
        },
    );
    Ok(sha256(
        &serde_json::to_vec(&data).map_err(|_| fail("serialization_failed"))?,
    ))
}

pub(crate) fn applied_slot(bytes: Option<&[u8]>) -> Result<String> {
    document(bytes)?
        .get("model_provider")
        .and_then(Item::as_str)
        .filter(|id| orbit_slot(id))
        .map(str::to_owned)
        .ok_or_else(|| fail("configuration_conflict"))
}

pub(crate) fn same_route(applied: Option<&[u8]>, current: Option<&[u8]>) -> Result<bool> {
    if applied == current {
        return Ok(true);
    }
    let id = applied_slot(applied)?;
    Ok(integration_revision(applied, &id)? == integration_revision(current, &id)?)
}

/// A catalog refresh owns the route and supported defaults, not later choices
/// made in the client. Keep those choices while the new catalog still permits them.
pub(crate) fn preserve_preferences(
    current: Option<&[u8]>,
    patched: &[u8],
    catalog: &[u8],
) -> Result<Vec<u8>> {
    let before = document(current)?;
    let mut after = document(Some(patched))?;
    let catalog: serde_json::Value =
        serde_json::from_slice(catalog).map_err(|_| fail("codex_catalog_invalid_plan"))?;
    let models = catalog["models"]
        .as_array()
        .ok_or_else(|| fail("codex_catalog_invalid_plan"))?;
    let active = active_profile(&before)?.map(str::to_owned);
    let mut clear_inherited_effort = false;
    for (index, name) in [None, active.as_deref()].into_iter().enumerate() {
        if index == 1 && name.is_none() {
            continue;
        }
        let source: &dyn TableLike = match name {
            Some(name) => profile(&before, Some(name))
                .ok_or_else(|| fail("codex_config_override_unverified"))?,
            None => before.as_table(),
        };
        let inherited_model = after.get("model").and_then(Item::as_str).map(str::to_owned);
        let inherited_effort = after
            .get("model_reasoning_effort")
            .and_then(Item::as_str)
            .map(str::to_owned);
        let target: &mut dyn TableLike = match name {
            Some(name) => after["profiles"][name]
                .as_table_like_mut()
                .ok_or_else(|| fail("codex_config_override_unverified"))?,
            None => after.as_table_mut(),
        };
        if let Some(model) = source.get("model")
            && models
                .iter()
                .any(|known| known["slug"].as_str() == model.as_str())
        {
            set_field(target, "model", Some(model));
        }
        let model = target
            .get("model")
            .and_then(Item::as_str)
            .or(inherited_model.as_deref());
        let known = models
            .iter()
            .find(|known| known["slug"].as_str() == model)
            .ok_or_else(|| fail("codex_catalog_invalid_plan"))?;
        // Profile fields inherit the root independently. Validate the effort
        // against the final effective model, after root fallback/removal.
        let own_effort = source.get("model_reasoning_effort");
        let effort = own_effort
            .or_else(|| name.and_then(|_| before.get("model_reasoning_effort")))
            .and_then(Item::as_str);
        let retained = if effort.is_none()
            || known["supported_reasoning_levels"]
                .as_array()
                .is_some_and(|levels| {
                    levels
                        .iter()
                        .any(|level| level["effort"].as_str() == effort)
                }) {
            effort
        } else {
            known["default_reasoning_level"].as_str()
        };
        if name.is_some() && own_effort.is_none() && retained == inherited_effort.as_deref() {
            set_field(target, "model_reasoning_effort", None);
        } else {
            if name.is_some() && retained.is_none() && inherited_effort.is_some() {
                // TOML has no null override that can suppress an inherited
                // root effort. The active profile takes priority over an
                // inactive root model's optional reasoning default.
                clear_inherited_effort = true;
            }
            let retained = retained.map(value);
            set_field(target, "model_reasoning_effort", retained.as_ref());
        }
    }
    if clear_inherited_effort {
        set_field(after.as_table_mut(), "model_reasoning_effort", None);
    }
    render(&after, current)
}

pub(crate) fn restore(
    original: Option<&[u8]>,
    applied: Option<&[u8]>,
    current: Option<&[u8]>,
) -> Result<Option<Vec<u8>>> {
    if current == applied || current == original {
        return Ok(original.map(<[u8]>::to_vec));
    }
    if !same_route(applied, current).unwrap_or(false) {
        return Err(fail("configuration_conflict"));
    }
    let id = applied_slot(applied)?;
    let before = document(original)?;
    let applied = document(applied)?;
    let mut doc = document(current)?;
    let active = active_profile(&doc)?.map(str::to_owned);
    for key in ROUTING {
        if !matches!(key, "model" | "model_reasoning_effort")
            || canonical(doc.get(key)) == canonical(applied.get(key))
        {
            set_field(doc.as_table_mut(), key, before.get(key));
        }
    }
    if let Some(name) = active {
        let saved = profile(&before, Some(&name));
        let section = doc["profiles"][&name]
            .as_table_like_mut()
            .ok_or_else(|| fail("configuration_conflict"))?;
        for key in ROUTING {
            if !matches!(key, "model" | "model_reasoning_effort")
                || canonical(section.get(key))
                    == canonical(profile(&applied, Some(&name)).and_then(|s| s.get(key)))
            {
                set_field(section, key, saved.and_then(|s| s.get(key)));
            }
        }
    }
    let providers = doc["model_providers"]
        .as_table_like_mut()
        .ok_or_else(|| fail("configuration_conflict"))?;
    set_field(providers, &id, provider(&before, &id));
    if providers.is_empty() && before.get("model_providers").is_none() {
        doc.remove("model_providers");
    }
    let bytes = render(&doc, current)?;
    if original.is_none() && bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connect(source: Option<&[u8]>) -> Vec<u8> {
        let helper = std::env::current_exe().unwrap();
        let catalog = helper.with_file_name("orbit.models.json");
        patch(
            source,
            "https://edge.example/v1",
            "gateway/text",
            &helper,
            "be9fc769-be65-40e6-bf00-167c845f1380",
            Some((&catalog, Some("high"))),
        )
        .unwrap()
    }

    #[test]
    fn search_marker_upgrades_only_the_orbit_provider_and_respects_the_user_mode() {
        let original = b"web_search='cached'\n[model_providers.other.http_headers]\nKeep='other'\n";
        let applied = connect(Some(original));
        let mut old = document(Some(&applied)).unwrap();
        old["model_providers"][PROVIDER]["http_headers"] = value(toml_edit::InlineTable::new());
        old["model_providers"][PROVIDER]["http_headers"]["Keep"] = value("mine");
        let old = old.to_string();
        let upgraded = connect(Some(old.as_bytes()));
        let doc = document(Some(&upgraded)).unwrap();
        let headers = &doc["model_providers"][PROVIDER]["http_headers"];
        assert_eq!(headers[SEARCH_HEADER].as_str(), Some("native-v1"));
        assert_eq!(headers["Keep"].as_str(), Some("mine"));
        assert_eq!(doc["web_search"].as_str(), Some("cached"));
        assert!(doc.get("features").is_none());
        assert!(
            doc["model_providers"]["other"]["http_headers"]
                .get(SEARCH_HEADER)
                .is_none()
        );
        assert_eq!(connect(Some(&upgraded)), upgraded);
        let diff = crate::config::codex_redacted_diff(Some(old.as_bytes()), &upgraded).unwrap();
        assert!(diff.contains(SEARCH_HEADER) && !diff.contains("mine"));
    }

    #[test]
    fn non_reasoning_catalog_clears_root_and_active_profile_efforts_only() {
        let source = b"model='old'\nmodel_reasoning_effort='high'\nprofile='work'\n[profiles.work]\nmodel_reasoning_effort='low'\napproval_policy='on-request'\n[profiles.personal]\nmodel_reasoning_effort='high'\n";
        let directory = tempfile::tempdir().unwrap();
        let saved = patch(
            Some(source),
            "https://edge.example/v1",
            "compatible-text",
            &directory.path().join("helper"),
            "be9fc769-be65-40e6-bf00-167c845f1380",
            Some((&directory.path().join("catalog.json"), None)),
        )
        .unwrap();
        let document = document(Some(&saved)).unwrap();
        assert!(document.get("model_reasoning_effort").is_none());
        assert!(
            document["profiles"]["work"]
                .get("model_reasoning_effort")
                .is_none()
        );
        assert_eq!(
            document["profiles"]["personal"]["model_reasoning_effort"].as_str(),
            Some("high")
        );
        assert_eq!(
            document["profiles"]["work"]["approval_policy"].as_str(),
            Some("on-request")
        );
    }

    #[test]
    fn switcher_profiles_and_colliding_inline_providers_survive_the_round_trip() {
        let source = "\u{feff}# selected by another tool\r\nmodel = 'old' # keep comment\r\nprofile = 'work'\r\nprofiles = { work = { model = 'active', model_provider = 'custom', approval_policy = 'on-request' }, play = { model = 'inactive' } }\r\nmodel_providers = { custom = { base_url = 'https://other.example' }, orivelle_orbit = { env_key = 'OTHER_KEY' } }\r\n";
        let applied = connect(Some(source.as_bytes()));
        let doc = document(Some(&applied)).unwrap();
        let id = applied_slot(Some(&applied)).unwrap();
        assert_eq!(id, "orivelle_orbit_2");
        assert_eq!(
            doc["profiles"]["work"]["model_provider"].as_str(),
            Some(id.as_str())
        );
        assert_eq!(
            doc["profiles"]["work"]["model"].as_str(),
            Some("gateway/text")
        );
        assert!(
            doc["profiles"]["work"]
                .get("model_reasoning_effort")
                .is_none()
        );
        assert_eq!(doc["profiles"]["play"]["model"].as_str(), Some("inactive"));
        assert_eq!(
            doc["model_providers"]["orivelle_orbit"]["env_key"].as_str(),
            Some("OTHER_KEY")
        );
        assert_eq!(
            doc["model_providers"][&id]["auth"]["args"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let rendered = std::str::from_utf8(&applied).unwrap();
        assert!(rendered.starts_with("\u{feff}# selected by another tool\r\n"));
        assert!(rendered.contains("# keep comment\r\n"));
        assert!(!rendered.replace("\r\n", "").contains('\n'));
        assert_eq!(connect(Some(&applied)), applied);
        assert_eq!(
            restore(Some(source.as_bytes()), Some(&applied), Some(&applied))
                .unwrap()
                .as_deref(),
            Some(source.as_bytes())
        );
        let edited = rendered
            .replace("on-request", "never")
            .replace("'inactive'", "'my-new-model'");
        let merged = restore(
            Some(source.as_bytes()),
            Some(&applied),
            Some(edited.as_bytes()),
        )
        .unwrap()
        .unwrap();
        let restored = document(Some(&merged)).unwrap();
        assert_eq!(
            restored["profiles"]["work"]["approval_policy"].as_str(),
            Some("never")
        );
        assert_eq!(
            restored["profiles"]["work"]["model"].as_str(),
            Some("active")
        );
        assert_eq!(
            restored["profiles"]["play"]["model"].as_str(),
            Some("my-new-model")
        );
        assert!(restored["model_providers"].get(&id).is_none());
        for changed in [
            rendered.replace("https://edge.example/v1", "https://different.example"),
            rendered.replace("profile = 'work'", "profile = 'play'"),
        ] {
            assert_eq!(
                restore(
                    Some(source.as_bytes()),
                    Some(&applied),
                    Some(changed.as_bytes())
                )
                .unwrap_err()
                .code,
                "configuration_conflict"
            );
        }
    }

    #[test]
    fn missing_file_and_dotted_profiles_keep_only_user_changes_on_disconnect() {
        let applied = connect(None);
        assert_eq!(restore(None, Some(&applied), Some(&applied)).unwrap(), None);
        let extra = b"\n[features]\npersonal = true\n";
        let edited = [applied.as_slice(), extra].concat();
        let restored = restore(None, Some(&applied), Some(&edited))
            .unwrap()
            .unwrap();
        let doc = document(Some(&restored)).unwrap();
        assert_eq!(doc.len(), 1);
        assert_eq!(doc["features"]["personal"].as_bool(), Some(true));
        let dotted =
            b"profile='local'\nprofiles.local.model='old'\nprofiles.other.model='private'\n";
        let patched = connect(Some(dotted));
        let doc = document(Some(&patched)).unwrap();
        assert_eq!(
            doc["profiles"]["local"]["model"].as_str(),
            Some("gateway/text")
        );
        assert_eq!(doc["profiles"]["other"]["model"].as_str(), Some("private"));
    }

    #[test]
    fn an_older_receipt_restores_a_preexisting_provider_into_an_inline_container() {
        let original =
            b"model_provider='custom'\n[model_providers.orivelle_orbit]\nname='previous'\n";
        let applied = connect(None);
        let mut edited = document(Some(&applied)).unwrap();
        edited["model_providers"].make_value();
        edited["personal"] = value(true);
        let restored = restore(
            Some(original),
            Some(&applied),
            Some(edited.to_string().as_bytes()),
        )
        .unwrap()
        .unwrap();
        let doc = document(Some(&restored)).unwrap();
        assert_eq!(
            doc["model_providers"]["orivelle_orbit"]["name"].as_str(),
            Some("previous")
        );
        assert_eq!(doc["model_provider"].as_str(), Some("custom"));
        assert_eq!(doc["personal"].as_bool(), Some(true));
    }

    #[test]
    fn review_revisions_track_the_selected_route_and_chosen_slot() {
        assert_eq!(
            routing_revision(None, PROVIDER).unwrap(),
            routing_revision(Some(b"[features]\npersonal=true"), PROVIDER).unwrap()
        );
        let original = b"openai_base_url = 'https://first.example'\n";
        assert_ne!(
            routing_revision(Some(original), PROVIDER).unwrap(),
            routing_revision(
                Some(b"openai_base_url = 'https://second.example'"),
                PROVIDER
            )
            .unwrap()
        );
        assert_ne!(
            routing_revision(Some(original), PROVIDER).unwrap(),
            routing_revision(Some(original), "orivelle_orbit_2").unwrap()
        );
    }

    #[test]
    fn model_preferences_do_not_change_integration_identity_but_still_invalidate_reviews() {
        let original = b"model='before'\nmodel_reasoning_effort='low'\nprofile='work'\n[profiles.work]\nmodel='before'\nmodel_reasoning_effort='low'\n";
        let applied = connect(Some(original));
        let mut personal = document(Some(&applied)).unwrap();
        for section in [None, Some("work")] {
            let section = match section {
                None => personal.as_table_mut() as &mut dyn TableLike,
                Some(name) => personal["profiles"][name].as_table_like_mut().unwrap(),
            };
            section.insert("model", value("gateway/other"));
            section.insert("model_reasoning_effort", value("medium"));
        }
        let personal = personal.to_string().into_bytes();
        assert!(same_route(Some(&applied), Some(&personal)).unwrap());
        assert_ne!(
            routing_revision(Some(&applied), PROVIDER).unwrap(),
            routing_revision(Some(&personal), PROVIDER).unwrap()
        );
        let restored = restore(Some(original), Some(&applied), Some(&personal))
            .unwrap()
            .unwrap();
        let restored = document(Some(&restored)).unwrap();
        assert_eq!(restored["model"].as_str(), Some("gateway/other"));
        assert_eq!(restored["model_reasoning_effort"].as_str(), Some("medium"));
        assert_eq!(
            restored["profiles"]["work"]["model"].as_str(),
            Some("gateway/other")
        );
        assert!(restored.get("model_providers").is_none());
        for field in ["model_provider", "model_catalog_json"] {
            let mut changed = document(Some(&personal)).unwrap();
            changed[field] = value("external");
            assert!(!same_route(Some(&applied), Some(changed.to_string().as_bytes())).unwrap());
        }
        for field in ["base_url", "wire_api"] {
            let mut changed = document(Some(&personal)).unwrap();
            changed["model_providers"][PROVIDER][field] = value("external");
            assert!(!same_route(Some(&applied), Some(changed.to_string().as_bytes())).unwrap());
        }
        let mut changed = document(Some(&personal)).unwrap();
        changed["model_providers"][PROVIDER]["auth"]["command"] = value("external-helper");
        assert!(!same_route(Some(&applied), Some(changed.to_string().as_bytes())).unwrap());
    }

    #[test]
    fn catalog_updates_preserve_permitted_preferences_and_disconnect_keeps_them() {
        let original = b"model='before'\nmodel_reasoning_effort='low'\n";
        let applied = connect(Some(original));
        let mut personal = document(Some(&applied)).unwrap();
        personal["model"] = value("gateway/other");
        personal["model_reasoning_effort"] = value("medium");
        let personal = personal.to_string().into_bytes();
        let catalog = serde_json::to_vec(&serde_json::json!({"models":[
            {"slug":"gateway/text","default_reasoning_level":"high","supported_reasoning_levels":[{"effort":"high"}]},
            {"slug":"gateway/other","default_reasoning_level":"high","supported_reasoning_levels":[{"effort":"medium"},{"effort":"high"}]}
        ]})).unwrap();
        let refreshed =
            preserve_preferences(Some(&personal), &connect(Some(&personal)), &catalog).unwrap();
        let model = document(Some(&refreshed)).unwrap();
        assert_eq!(model["model"].as_str(), Some("gateway/other"));
        assert_eq!(model["model_reasoning_effort"].as_str(), Some("medium"));
        // This is the authenticated restore seed retained by a catalog sync.
        let seed = restore(Some(original), Some(&applied), Some(&personal)).unwrap();
        let restored = restore(seed.as_deref(), Some(&refreshed), Some(&refreshed))
            .unwrap()
            .unwrap();
        assert_eq!(
            document(Some(&restored)).unwrap()["model"].as_str(),
            Some("gateway/other")
        );
        let removed = serde_json::to_vec(&serde_json::json!({"models":[
            {"slug":"gateway/text","default_reasoning_level":"high","supported_reasoning_levels":[{"effort":"high"}]}
        ]})).unwrap();
        let refreshed =
            preserve_preferences(Some(&personal), &connect(Some(&personal)), &removed).unwrap();
        assert_eq!(
            document(Some(&refreshed)).unwrap()["model"].as_str(),
            Some("gateway/text")
        );
    }

    #[test]
    fn profile_preferences_follow_effective_model_and_effort_inheritance() {
        let source = b"profile='work'\n[profiles.work]\nmodel='before'\n";
        let applied = connect(Some(source));
        let mut personal = document(Some(&applied)).unwrap();
        personal["model_reasoning_effort"] = value("low");
        personal["profiles"]["work"]["model"] = value("gateway/other");
        let personal = personal.to_string().into_bytes();
        let catalog = serde_json::to_vec(&serde_json::json!({"models":[
            {"slug":"gateway/text","default_reasoning_level":"high","supported_reasoning_levels":[{"effort":"high"}]},
            {"slug":"gateway/other","default_reasoning_level":"low","supported_reasoning_levels":[{"effort":"low"}]}
        ]})).unwrap();
        let refreshed =
            preserve_preferences(Some(&personal), &connect(Some(&personal)), &catalog).unwrap();
        let refreshed = document(Some(&refreshed)).unwrap();
        assert_eq!(refreshed["model_reasoning_effort"].as_str(), Some("high"));
        assert_eq!(
            refreshed["profiles"]["work"]["model"].as_str(),
            Some("gateway/other")
        );
        assert_eq!(
            refreshed["profiles"]["work"]["model_reasoning_effort"].as_str(),
            Some("low")
        );

        let source = b"profile='work'\n[profiles.work]\nmodel_reasoning_effort='high'\n";
        let mut personal = document(Some(&connect(Some(source)))).unwrap();
        personal["model"] = value("removed-root-model");
        personal["profiles"]["work"]["model_reasoning_effort"] = value("low");
        let personal = personal.to_string().into_bytes();
        let catalog = serde_json::to_vec(&serde_json::json!({"models":[
            {"slug":"gateway/text","default_reasoning_level":"high","supported_reasoning_levels":[{"effort":"low"},{"effort":"high"}]}
        ]})).unwrap();
        let refreshed =
            preserve_preferences(Some(&personal), &connect(Some(&personal)), &catalog).unwrap();
        let refreshed = document(Some(&refreshed)).unwrap();
        assert_eq!(refreshed["model"].as_str(), Some("gateway/text"));
        assert!(refreshed["profiles"]["work"].get("model").is_none());
        assert_eq!(
            refreshed["profiles"]["work"]["model_reasoning_effort"].as_str(),
            Some("low")
        );
    }

    #[test]
    fn a_non_reasoning_active_profile_cannot_inherit_a_root_effort() {
        let source = b"profile='work'\n[profiles.work]\nmodel='before'\n";
        let mut personal = document(Some(&connect(Some(source)))).unwrap();
        personal["profiles"]["work"]["model"] = value("non-reasoning-model");
        let personal = personal.to_string().into_bytes();
        let catalog = serde_json::to_vec(&serde_json::json!({"models":[
            {"slug":"gateway/text","default_reasoning_level":"high","supported_reasoning_levels":[{"effort":"high"}]},
            {"slug":"non-reasoning-model","default_reasoning_level":null,"supported_reasoning_levels":[]}
        ]})).unwrap();
        let refreshed =
            preserve_preferences(Some(&personal), &connect(Some(&personal)), &catalog).unwrap();
        let refreshed = document(Some(&refreshed)).unwrap();
        assert_eq!(
            refreshed["profiles"]["work"]["model"].as_str(),
            Some("non-reasoning-model")
        );
        assert!(refreshed.get("model_reasoning_effort").is_none());
        assert!(
            refreshed["profiles"]["work"]
                .get("model_reasoning_effort")
                .is_none()
        );
    }
}
