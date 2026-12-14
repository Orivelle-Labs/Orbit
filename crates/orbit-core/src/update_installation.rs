//! Wait for installation guards before handing a verified update to the installer.
//! Only guard acquisition is retried; installation itself is never replayed.
use crate::{
    error::Result,
    service::{MaintenanceLease, Service},
    updates,
};
use std::{fs::File, time::Duration};
use tokio::time::{Instant, sleep_until};

pub struct InstallationGuard<'a> {
    // Release the helper lock before ordinary operations become available again.
    _helper: File,
    _maintenance: MaintenanceLease<'a>,
}

pub async fn begin(service: &Service, timeout: Duration) -> Result<InstallationGuard<'_>> {
    let deadline = Instant::now() + timeout;
    let maintenance = wait_for_idle(|| service.begin_maintenance(), deadline).await?;
    let helper = wait_for_idle(
        || updates::exclusive_helper_lock(&service.store.root),
        deadline,
    )
    .await?;
    Ok(InstallationGuard {
        _helper: helper,
        _maintenance: maintenance,
    })
}

async fn wait_for_idle<T>(mut acquire: impl FnMut() -> Result<T>, deadline: Instant) -> Result<T> {
    loop {
        match acquire() {
            Err(error) if error.code == "update_busy" && Instant::now() < deadline => {
                sleep_until(deadline.min(Instant::now() + Duration::from_millis(100))).await;
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::fail;

    #[tokio::test]
    async fn other_installation_blockers_are_returned_without_retrying() {
        let mut attempts = 0;
        let error = wait_for_idle(
            || {
                attempts += 1;
                Err::<(), _>(fail("update_configuration_pending"))
            },
            Instant::now() + Duration::from_secs(15),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "update_configuration_pending");
        assert_eq!(attempts, 1);
    }
}
