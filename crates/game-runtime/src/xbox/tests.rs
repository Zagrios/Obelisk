use super::*;
use crate::{launch_shell, supervisor::Provider as _};

const ACCOUNT: &str = "2533274790412952";
const PRODUCT: &str = "BQVQTL3PCH05";

fn configuration(platform: Platform, prefix: Option<&str>) -> Configuration {
    Configuration {
        home: "/Users/player".into(),
        install: "/library/Games/Xbox/xbox-BQVQTL3PCH05-windows".into(),
        session_directory: "/library/XboxSessions".into(),
        helper: "/Obelisk.app/Contents/Helpers/SteamNative/obelisk-steam-host".into(),
        product_id: PRODUCT.into(),
        platform,
        title: "No Man's Sky".into(),
        prefix: prefix.map(Into::into),
    }
}

fn windows() -> Configuration {
    configuration(
        Platform::Windows,
        Some("/library/Prefixes/xbox-BQVQTL3PCH05-windows"),
    )
}

#[test]
fn a_configuration_keeps_xbox_s_spelling() {
    let written = serde_json::to_value(windows()).unwrap();
    assert_eq!(written["platform"], "windows");
    assert_eq!(
        serde_json::from_value::<Configuration>(written).unwrap(),
        windows()
    );
}

#[test]
fn a_cancelled_xbox_launch_ends_silently() {
    assert!(Xbox::cancelled(&Error::Cancelled));
    assert!(Xbox::cancelled(&Error::Xbox(
        xbox_kit::XboxError::Cancelled
    )));
    assert!(!Xbox::cancelled(&Error::Session));
    // A licence the Store no longer grants is told to the player.
    assert!(!Xbox::cancelled(&Error::Xbox(
        xbox_kit::XboxError::NotEntitled
    )));
    assert_eq!(
        Error::Xbox(xbox_kit::XboxError::NotEntitled).to_string(),
        "backend.xbox.not_entitled"
    );
    // So is a Voile release that predates Xbox games.
    assert!(!Xbox::cancelled(&Error::VoileOutdated));
    assert_eq!(
        Error::VoileOutdated.to_string(),
        "backend.xbox.voile_outdated"
    );
}

#[test]
fn an_xbox_configuration_is_unsupported_unless_it_names_a_pc_build_by_valid_ids() {
    launch_shell::validate::<Xbox>(&windows(), ACCOUNT).unwrap();
    for product_id in ["../BQVQTL3PCH05", "", "bqvqtl3pch05", "BQVQTL3PCH05X"] {
        let refused = Configuration {
            product_id: product_id.into(),
            ..windows()
        };
        let error = launch_shell::validate::<Xbox>(&refused, ACCOUNT).unwrap_err();
        assert!(matches!(error, Error::Unsupported), "{refused:?}");
        assert_eq!(error.to_string(), "backend.xbox.unsupported");
    }
    for account in ["not-a-player", "", "2533274790412952x", "-1"] {
        let error = launch_shell::validate::<Xbox>(&windows(), account).unwrap_err();
        assert!(matches!(error, Error::Unsupported), "{account}");
    }
    // No Xbox game has a Mac build, and a PC build runs in a prefix.
    for refused in [
        configuration(Platform::Mac, None),
        configuration(Platform::Windows, None),
    ] {
        let error = launch_shell::validate::<Xbox>(&refused, ACCOUNT).unwrap_err();
        assert!(matches!(error, Error::Unsupported), "{refused:?}");
    }
}

#[test]
fn an_xbox_installation_seals_its_programs_and_names_its_game_by_product() {
    use crate::installations::Storefront as _;
    use launch_shell::Launchable as _;
    const { assert!(Xbox::SEALED) };
    assert_eq!(
        Xbox::receipt_id(&PRODUCT.to_owned(), Platform::Windows),
        "BQVQTL3PCH05:windows"
    );
    let product = Product {
        product_id: PRODUCT.into(),
    };
    assert_eq!(
        Xbox::profile_game(&product),
        crate::profile::Game::Xbox {
            product_id: PRODUCT
        }
    );
    assert_eq!(
        crate::diagnostics::game_log(
            std::path::Path::new("/Users/player"),
            Xbox::profile_game(&product).into(),
            Platform::Windows
        ),
        std::path::Path::new("/Users/player/Library/Logs/Obelisk/Xbox/wine-BQVQTL3PCH05.log")
    );
}

fn snapshot(cloud: crate::cloud::Status) -> Snapshot {
    Snapshot {
        version: crate::supervisor::journal::VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        account_id: ACCOUNT.into(),
        store: Store {
            product_id: PRODUCT.into(),
        },
        phase: Phase::Finished,
        cloud,
        exit_code: None,
        played: None,
        error: None,
        failure_reason: None,
        revision: 1,
        rosetta: None,
        reconnecting: false,
        supervisor: crate::supervisor::Identity {
            pid: 1,
            uid: 1,
            birth_seconds: 0,
            birth_microseconds: 0,
            executable: "supervisor".into(),
        },
        game: None,
        starting: None,
        socket: "/library/XboxSessions/socket".into(),
    }
}

#[test]
fn an_xbox_session_settles_its_cloud_as_unsupported_and_offers_no_choice() {
    use crate::supervisor::session::Launch as _;
    let mut record = snapshot(crate::cloud::Status {
        phase: crate::cloud::Phase::Conflict,
        allowed_choices: vec![crate::cloud::Choice::Local, crate::cloud::Choice::Cloud],
        ..Default::default()
    });
    <launch::Launch>::terminal(&mut record);
    assert_eq!(record.cloud.phase, crate::cloud::Phase::Unsupported);
    assert_eq!(record.cloud.allowed_choices, []);
}

#[test]
fn an_xbox_record_names_a_real_player_product_and_socket_and_an_orphan_offers_no_choice() {
    let valid = snapshot(Default::default());
    assert!(Xbox::valid(&valid));
    for broken in [
        Snapshot {
            account_id: "not-a-player".into(),
            ..valid.clone()
        },
        Snapshot {
            store: Store {
                product_id: "../1".into(),
            },
            ..valid.clone()
        },
        Snapshot {
            socket: "relative.sock".into(),
            ..valid.clone()
        },
    ] {
        assert!(!Xbox::valid(&broken));
    }
    let mut asked = snapshot(crate::cloud::Status {
        allowed_choices: vec![crate::cloud::Choice::Cancel],
        ..Default::default()
    });
    Xbox::orphaned(&mut asked, true);
    assert!(
        asked.reconnecting,
        "a game that still runs is reconnected to"
    );
    assert_eq!(asked.cloud.allowed_choices, []);
    let mut gone = valid;
    Xbox::orphaned(&mut gone, false);
    assert!(!gone.reconnecting);
}

#[test]
fn a_launch_credential_travels_as_the_accounts_record_alone() {
    let credential = Credential {
        record: "{\"dev_license\":\"{}\"}".into(),
    };
    let written = serde_json::to_value(&credential).unwrap();
    assert_eq!(
        written,
        serde_json::json!({"record": "{\"dev_license\":\"{}\"}"})
    );
}
