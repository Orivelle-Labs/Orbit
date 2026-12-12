use orbit_core::{
    dto::ConnectionView,
    error::{Result, fail},
    identity::uuid,
};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const LIFETIME: Duration = Duration::from_secs(15);

#[derive(Clone, Serialize)]
pub struct DropOffer {
    account_id: String,
    connection_id: String,
    connection_revision: u64,
    drop_id: String,
    count: usize,
}

struct PendingDrop {
    offer: DropOffer,
    paths: Vec<PathBuf>,
    expires: Instant,
}

/// File paths never enter the webview. A drop outside the active composer
/// expires without reading the files, generating previews or using disk quota.
#[derive(Clone, Default)]
pub struct ImageDrops(Arc<Mutex<Option<PendingDrop>>>);

impl ImageDrops {
    pub fn offer(&self, connection: &ConnectionView, paths: &[PathBuf]) -> Result<DropOffer> {
        let offer = DropOffer {
            account_id: connection.account_id.clone(),
            connection_id: connection.id.clone(),
            connection_revision: connection.revision,
            drop_id: uuid(),
            count: paths.len(),
        };
        // A rejected oversized drop still lets the workbench explain the limit.
        *self.0.lock().map_err(|_| fail("state_unavailable"))? =
            (1..=16).contains(&paths.len()).then(|| PendingDrop {
                offer: offer.clone(),
                paths: paths.to_vec(),
                expires: Instant::now() + LIFETIME,
            });
        Ok(offer)
    }

    pub fn expire_later(&self) {
        let pending = Arc::downgrade(&self.0);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(LIFETIME).await;
            if let Some(slot) = pending.upgrade()
                && let Ok(mut slot) = slot.lock()
            {
                slot.take_if(|drop| drop.expires <= Instant::now());
            }
        });
    }

    pub fn take(&self, id: &str, connection: &ConnectionView) -> Result<Vec<PathBuf>> {
        self.0
            .lock()
            .map_err(|_| fail("state_unavailable"))?
            .take_if(|drop| {
                drop.offer.drop_id == id
                    && drop.expires > Instant::now()
                    && drop.offer.account_id == connection.account_id
                    && drop.offer.connection_id == connection.id
                    && drop.offer.connection_revision == connection.revision
            })
            .map(|drop| drop.paths)
            .ok_or_else(|| fail("connection_conflict"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection() -> ConnectionView {
        serde_json::from_value(serde_json::json!({
            "id":"node","account_id":"account","label":"demo","panel_origin":"https://demo.invalid",
            "provider_id":"demo","revision":3,"permission_state":"allowed"
        }))
        .unwrap()
    }

    #[test]
    fn drop_only_exposes_a_single_use_scoped_offer() {
        let drops = ImageDrops::default();
        let connection = connection();
        let paths = vec![PathBuf::from("unchosen-original.png")];
        let offer = drops.offer(&connection, &paths).unwrap();
        let payload = serde_json::to_value(&offer).unwrap();
        assert_eq!(payload["count"], 1);
        assert_eq!(payload.as_object().unwrap().len(), 5);
        assert!(!payload.to_string().contains("unchosen-original"));
        let mut other = connection.clone();
        other.account_id = "other".into();
        assert!(drops.take(&offer.drop_id, &other).is_err());
        other = connection.clone();
        other.revision += 1;
        assert!(drops.take(&offer.drop_id, &other).is_err());
        assert_eq!(drops.take(&offer.drop_id, &connection).unwrap(), paths);
        assert!(drops.take(&offer.drop_id, &connection).is_err());
    }

    #[test]
    fn expired_superseded_and_oversized_drops_have_no_importable_paths() {
        let drops = ImageDrops::default();
        let connection = connection();
        let paths = vec![PathBuf::from("never-open.png"); 17];
        let first = drops.offer(&connection, &paths[0..1]).unwrap();
        let next = drops.offer(&connection, &paths[1..3]).unwrap();
        assert!(drops.take(&first.drop_id, &connection).is_err());
        drops.0.lock().unwrap().as_mut().unwrap().expires = Instant::now();
        assert!(drops.take(&next.drop_id, &connection).is_err());
        let too_many = drops.offer(&connection, &paths).unwrap();
        assert_eq!(too_many.count, 17);
        assert!(drops.0.lock().unwrap().is_none());
        assert!(drops.take(&too_many.drop_id, &connection).is_err());
    }
}
