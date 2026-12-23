//! What Steam's own client records of an installation in its library, its
//! `appmanifest`, from the Installation receipt and the app's PICS
//! information: the build its depots make, its folder, and the depots it
//! holds, a DLC's among them. Steam's client answers a game's
//! `BIsDlcInstalled` from these depots.
use serde::{Deserialize, Serialize};

use super::Installation;
use crate::cm::{AppInfo, DepotInfo};

/// One installation as Steam's client records it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    pub app_id: u32,
    pub name: String,
    /// The folder its publisher names for it under `steamapps/common`.
    pub install_dir: Option<String>,
    /// Steam's number of the build its depots make: the branch's current
    /// one when they are its current manifests, else unknown.
    pub build_id: Option<u64>,
    /// The branch it holds, none for `public`.
    pub branch: Option<String>,
    pub size_bytes: u64,
    /// The depots of its own it holds, in the order installed. A depot
    /// another app shares with it, such as a redistributable, is that app's.
    pub depots: Vec<AppDepot>,
}

/// One depot of an installation at its manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppDepot {
    pub depot_id: u32,
    pub manifest_id: u64,
    /// What PICS says the manifest weighs, 0 when it does not say.
    pub size_bytes: u64,
    /// The DLC whose content it is.
    pub dlc_app_id: Option<u32>,
}

impl InstalledApp {
    /// `installation` of `app`, as PICS describes it now.
    pub(super) fn of(app: &AppInfo, installation: &Installation) -> Self {
        let branch = installation.branch.as_deref();
        let mut current = true;
        let mut depots = Vec::with_capacity(installation.manifests.len());
        for installed in &installation.manifests {
            let Some(depot) = app
                .depots
                .iter()
                .find(|depot| depot.depot_id == installed.depot_id)
            else {
                // PICS no longer lists it: the installation predates the
                // branch's build.
                current = false;
                depots.push(AppDepot {
                    depot_id: installed.depot_id,
                    manifest_id: installed.manifest_id,
                    size_bytes: 0,
                    dlc_app_id: None,
                });
                continue;
            };
            let listed = depot.manifest_on(branch);
            if listed.is_none() && shared(app, depot) {
                continue;
            }
            let same = listed.filter(|(manifest, _)| *manifest == installed.manifest_id);
            current &= same.is_some();
            depots.push(AppDepot {
                depot_id: installed.depot_id,
                manifest_id: installed.manifest_id,
                size_bytes: same.and_then(|(_, size)| size).unwrap_or(0),
                dlc_app_id: depot.dlc_app_id,
            });
        }
        let build_id = if current {
            app.build_id_on(branch)
        } else {
            None
        };
        Self {
            app_id: installation.app_id,
            name: installation.name.clone(),
            install_dir: app.install_dir().map(str::to_owned),
            build_id,
            branch: installation.branch.clone(),
            size_bytes: installation.total_bytes,
            depots,
        }
    }
}

/// Whether `depot` is another app's that `app` names, whose manifest that
/// app lists.
fn shared(app: &AppInfo, depot: &DepotInfo) -> bool {
    depot
        .shared_from_app
        .is_some_and(|source| source != app.app_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client::InstalledDepot, cm::Branch};
    use obelisk_core::Platform;

    /// A game whose depot 101 is its own, 102 a DLC's, 103 shared from the
    /// Common Redistributables, on `public` at build 9000 and `beta` at 9100.
    fn app() -> AppInfo {
        let depot = |depot_id, public: Option<u64>, beta: Option<u64>| DepotInfo {
            depot_id,
            shared_from_app: None,
            dlc_app_id: None,
            os_list: vec!["windows".into()],
            os_arch: None,
            language: None,
            public_manifest: public,
            size_bytes: Some(depot_id as u64 * 10),
            branch_manifests: beta
                .map(|manifest_id| {
                    (
                        "beta".to_owned(),
                        crate::cm::BranchManifest {
                            manifest_id,
                            size_bytes: Some(7),
                        },
                    )
                })
                .into_iter()
                .collect(),
        };
        let branch = |name: &str, build_id| Branch {
            name: name.into(),
            description: None,
            build_id: Some(build_id),
            updated_at: None,
            password_required: false,
        };
        AppInfo {
            app_id: 100,
            name: "Fixture".into(),
            os_list: vec!["windows".into()],
            extended_os_list: Vec::new(),
            free_to_download: false,
            depots: vec![
                depot(101, Some(1), Some(11)),
                DepotInfo {
                    dlc_app_id: Some(150),
                    ..depot(102, Some(2), None)
                },
                DepotInfo {
                    shared_from_app: Some(228_980),
                    ..depot(103, None, None)
                },
            ],
            branches: vec![branch("public", 9000), branch("beta", 9100)],
            launch_configs: Vec::new(),
            cloud: None,
            tree: crate::kv::text(br#""appinfo" { "config" { "installdir" "Fixture Game" } }"#)
                .unwrap(),
        }
    }

    fn installation(manifests: &[(u32, u64)], branch: Option<&str>) -> Installation {
        Installation {
            app_id: 100,
            name: "Fixture".into(),
            directory: "/games/steam-100-windows".into(),
            platform: Platform::Windows,
            language: "english".into(),
            total_bytes: 4096,
            manifests: manifests
                .iter()
                .map(|&(depot_id, manifest_id)| InstalledDepot {
                    depot_id,
                    manifest_id,
                })
                .collect(),
            branch: branch.map(str::to_owned),
        }
    }

    #[test]
    fn an_installation_of_the_current_build_has_its_build_and_its_dlc_depots() {
        let installed =
            InstalledApp::of(&app(), &installation(&[(101, 1), (102, 2), (103, 3)], None));
        assert_eq!(
            installed,
            InstalledApp {
                app_id: 100,
                name: "Fixture".into(),
                install_dir: Some("Fixture Game".into()),
                build_id: Some(9000),
                branch: None,
                size_bytes: 4096,
                depots: vec![
                    AppDepot {
                        depot_id: 101,
                        manifest_id: 1,
                        size_bytes: 1010,
                        dlc_app_id: None,
                    },
                    AppDepot {
                        depot_id: 102,
                        manifest_id: 2,
                        size_bytes: 1020,
                        dlc_app_id: Some(150),
                    },
                    // The redistributable's depot is its own app's.
                ],
            }
        );
    }

    #[test]
    fn a_branch_installation_is_of_its_branch_build() {
        let installed =
            InstalledApp::of(&app(), &installation(&[(101, 11), (102, 2)], Some("beta")));
        assert_eq!(installed.build_id, Some(9100));
        assert_eq!(installed.branch.as_deref(), Some("beta"));
        assert_eq!(installed.depots[0].size_bytes, 7);
    }

    #[test]
    fn a_branch_with_public_manifests_keeps_its_own_build_number() {
        let app = app();
        let installed = |name| InstalledApp::of(&app, &installation(&[(102, 2)], Some(name)));
        assert_eq!(installed("BETA").build_id, Some(9100));
        assert_eq!(installed("removed").build_id, None);
    }

    #[test]
    fn an_installation_an_update_left_behind_has_no_known_build() {
        let outdated = InstalledApp::of(&app(), &installation(&[(101, 0), (102, 2)], None));
        assert_eq!(outdated.build_id, None);
        // Its depots stay, the DLC's too, weighing what PICS cannot tell.
        assert_eq!(outdated.depots[0].size_bytes, 0);
        assert_eq!(outdated.depots[1].dlc_app_id, Some(150));
        let removed = InstalledApp::of(&app(), &installation(&[(101, 1), (999, 5)], None));
        assert_eq!(removed.build_id, None);
        assert_eq!(removed.depots.len(), 2);
    }
}
