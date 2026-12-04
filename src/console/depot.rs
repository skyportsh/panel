//! `depot:refresh`: fetches the depot index, so the depot page can show updates.

use laravel::console::{Console, command};

use crate::services::depot::{self, Refresh};

/// Fetch the latest depot index (cargo versions and image build history)
#[command("depot:refresh")]
pub async fn depot_refresh(console: &mut Console) -> laravel::Result<u8> {
    Ok(match depot::refresh().await? {
        Ok(Refresh::Updated) => {
            console.info("Fetched the latest depot index.");
            0
        }
        Ok(Refresh::Unchanged) => {
            console.info("The depot index has not changed.");
            0
        }
        Err(message) => {
            console.warn(message);
            1
        }
    })
}
