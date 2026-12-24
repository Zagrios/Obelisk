//! Rosetta translation gate shared by the storefronts' supervisors, and by
//! their Game sessions before a launch readies its Wine prefix.
use crate::supervisor::Error;
use std::path::{Path, PathBuf};
use tokio::sync::Notify;

/// The Rosetta helper app bundled beside the storefront helpers.
pub(crate) fn helper(helpers: &Path) -> PathBuf {
    helpers.join("Obelisk Rosetta.app/Contents/MacOS/ObeliskRosetta")
}

/// The directory that bundles the Rosetta helper app, which sits beside the
/// storefront helpers directory `storefront` (`Helpers/SteamNative`).
pub(crate) fn helpers(storefront: &Path) -> Option<&Path> {
    storefront.parent()
}

/// The directory that bundles the Rosetta helper app, for the storefront
/// helper `host` (`Helpers/SteamNative/obelisk-steam-host`).
pub(crate) fn helpers_of_host(host: &Path) -> Option<&Path> {
    host.parent().and_then(helpers)
}

pub(crate) struct Gate {
    pub(crate) helper: PathBuf,
    pub(crate) check: fn(&Path) -> Result<bool, Error>,
    changed: Notify,
}

impl Gate {
    pub(crate) fn new(helper: PathBuf, check: fn(&Path) -> Result<bool, Error>) -> Self {
        Self {
            helper,
            check,
            changed: Notify::new(),
        }
    }

    /// The gate the Rosetta helper bundled in the app that `locations` names
    /// answers.
    pub(crate) fn bundled(locations: &crate::Locations) -> Self {
        let bundle = helpers(&locations.helpers).unwrap_or(&locations.helpers);
        Self::new(
            helper(bundle),
            crate::supervisor::architecture::rosetta_available,
        )
    }

    /// A gate on a Mac where Rosetta is installed.
    #[cfg(test)]
    pub(crate) fn installed() -> Self {
        Self::new(PathBuf::new(), |_| Ok(true))
    }

    /// Wake `wait` after the published request or cancellation state changed.
    pub(crate) fn wake(&self) {
        self.changed.notify_waiters();
    }

    /// Synchronous check for command handlers running off the executor.
    pub(crate) fn available(&self) -> Result<bool, Error> {
        (self.check)(&self.helper)
    }

    pub(crate) async fn probe(&self) -> Result<bool, Error> {
        let helper = self.helper.clone();
        let check = self.check;
        tokio::task::spawn_blocking(move || check(&helper))
            .await
            .map_err(|_| Error::StartFailed)?
    }

    /// Returns true if installation interrupted preparation and short-lived
    /// launch credentials may need refreshing. `pending` also checks session
    /// cancellation; callers must `wake` when resuming or cancelling the session.
    pub(crate) async fn wait<E: From<Error>>(
        &self,
        request: impl FnOnce() -> Result<(), E>,
        pending: impl Fn() -> Result<bool, E>,
    ) -> Result<bool, E> {
        pending()?;
        if self.probe().await? {
            pending()?;
            return Ok(false);
        }
        request()?;
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            // Register before reading state, including when resume/cancel races
            // with publication of the installation request.
            notified.as_mut().enable();
            if !pending()? {
                break;
            }
            notified.await;
        }
        // Acknowledgement alone cannot authorize launch: verify translation again.
        let available = self.probe().await?;
        pending()?;
        if !available {
            return Err(Error::RosettaUnavailable.into());
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
