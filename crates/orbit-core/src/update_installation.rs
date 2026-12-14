//! Wait for installation guards before handing a verified update to the installer.
//! Only guard acquisition is retried; installation itself is never replayed.
use crate::{
    error::{Result, fail},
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
    // A zero timeout requests one immediate attempt at each guard.
    let deadline = (!timeout.is_zero()).then(|| Instant::now() + timeout);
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

async fn wait_for_idle<T>(
    mut acquire: impl FnMut() -> Result<T>,
    deadline: Option<Instant>,
) -> Result<T> {
    let Some(deadline) = deadline else {
        return acquire();
    };
    while Instant::now() < deadline {
        match acquire() {
            Err(error) if error.code == "update_busy" => {
                sleep_until(deadline.min(Instant::now() + Duration::from_millis(100))).await;
            }
            // The synchronous store and filesystem checks may themselves take time.
            Ok(_) if Instant::now() >= deadline => break,
            result => return result,
        }
    }
    Err(fail("update_busy"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn update_installation_does_not_retry_after_deadline() {
        let mut attempts = 0;
        let result = wait_for_idle(
            || {
                attempts += 1;
                if attempts == 1 {
                    Err(fail("update_busy"))
                } else {
                    Ok(())
                }
            },
            Some(Instant::now() + Duration::from_millis(20)),
        )
        .await;
        assert_eq!(result.unwrap_err().code, "update_busy");
        assert_eq!(attempts, 1);
    }

    #[tokio::test]
    async fn other_installation_blockers_are_returned_without_retrying() {
        let mut attempts = 0;
        let error = wait_for_idle(
            || {
                attempts += 1;
                Err::<(), _>(fail("update_configuration_pending"))
            },
            Some(Instant::now() + Duration::from_secs(15)),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, "update_configuration_pending");
        assert_eq!(attempts, 1);
    }
}
