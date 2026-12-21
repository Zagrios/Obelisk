//! Steam Cloud behind the Cloud sync: the shared suite over an in-memory Steam
//! Cloud, and what only Steam has: its preferences, AutoCloud rules, SDK
//! storage and upload transactions.
use super::fake::{FakeSteamCloud, SLOT, save_rule};
use super::*;
use crate::Locations;
use crate::cloud::saves::tests::saves_suite;
use crate::cloud::sync::{
    Work,
    tests::{self as cloud_tests, Harness, answer, cloud_suite, listed, uninstall, work},
};
use crate::cloud::{Choice, Phase};
use crate::cloud_status;
use crate::installations::Receipt;
use crate::steam::{Product, Steam, content::Content};
use crate::supervisor::client::no_other_session;
use cloud_vault::{AccountIdentity, RemoteView, StoreScope};
use obelisk_core::Platform;
use std::{
    fs,
    path::{Path, PathBuf},
};
use steam_kit::cloud::{CloudMetadata, CloudUpload};

pub(crate) const ACCOUNT: u64 = 0x0110_0001_0000_002a;

/// The remote name of `slot.sav` under [`roaming_rule`].
const ROAMING: &str = "%WinAppDataRoaming%Game/slot.sav";

pub(crate) fn credentials() -> Credentials {
    Credentials {
        steam_id: ACCOUNT,
        account_name: "fixture".into(),
        refresh_token: "unused".into(),
    }
}

pub(crate) struct SteamGame {
    _temporary: tempfile::TempDir,
    pub config: Config,
    pub cloud: FakeSteamCloud,
    pub control: Arc<Control>,
    /// The account's installations, as they reach the same Steam Cloud.
    saves: Content<FakeSteamCloud>,
}

impl SteamGame {
    /// The adapter and its vault without a sync around them.
    pub(crate) fn adapter(&self) -> (Adapter<FakeSteamCloud>, Vault) {
        let (vault, context) = record::locked(&self.config, &ACCOUNT).unwrap();
        let adapter = Adapter {
            step: Step::SignIn,
            config: self.config.clone(),
            credentials: credentials(),
            remote: self.cloud.handle(),
            preferences: CloudPreferencesCache::default(),
            context,
        };
        (adapter, vault)
    }
    fn unavailable(&self) -> Option<UnavailableReason> {
        cloud_status::read(&self.config.root, &Harness::scope(self))
            .unwrap()
            .unavailable
            .map(|marker| marker.reason)
    }
}

impl Harness for SteamGame {
    type Store = Adapter<FakeSteamCloud>;
    type Saves = Content<FakeSteamCloud>;
    const NO_RULES: UnavailableReason = UnavailableReason::NoCloud;

    fn game() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let base = temporary.path().canonicalize().unwrap();
        let config = Config {
            root: base.join("cloud"),
            home: base.join("home"),
            install: base.join("game"),
            app_id: 42,
            prefix: None,
        };
        for path in [&config.root, &config.home, &config.install] {
            crate::files::private_directory(path).unwrap();
        }
        let cloud = FakeSteamCloud::new(ACCOUNT, config.app_id);
        let bundle = Path::new("/Applications/Obelisk.app");
        let locations = Locations {
            cloud_archive: config.root.clone(),
            ..Locations::new(&base, bundle, &config.home)
        };
        Self {
            saves: Content::new(Arc::new(cloud.handle()), credentials(), locations),
            cloud,
            control: Arc::new(Control::new(|_| {})),
            config,
            _temporary: temporary,
        }
    }
    fn control(&self) -> &Arc<Control> {
        &self.control
    }
    fn open(&self) -> Session<FakeSteamCloud> {
        open_with(
            self.cloud.handle(),
            self.config.clone(),
            credentials(),
            uuid::Uuid::new_v4().to_string(),
            Arc::clone(&self.control),
        )
        .unwrap()
    }
    fn save(&self) -> PathBuf {
        match &self.config.prefix {
            Some(prefix) => crate::wine::profile(prefix).join("AppData/Roaming/Game/slot.sav"),
            None => self.config.install.join("slot.sav"),
        }
    }
    fn slot(&self) -> &'static str {
        if self.config.prefix.is_some() {
            ROAMING
        } else {
            SLOT
        }
    }
    fn install(&self) -> PathBuf {
        self.config.install.clone()
    }
    fn publish(&self, bytes: &[u8]) {
        // A Windows game's save is published for Windows only.
        let platforms = if self.config.prefix.is_some() { 1 } else { 2 };
        self.cloud.publish_for(self.slot(), bytes, platforms);
    }
    fn cloud(&self) -> Option<Vec<u8>> {
        self.cloud.file(self.slot())
    }
    fn uploads(&self) -> usize {
        self.cloud.uploads()
    }
    fn fail_next(&self, transient: bool) {
        self.cloud.fail_next_connection(if transient {
            Failure::Network
        } else {
            Failure::Quota
        });
    }
    fn failure_key(&self) -> String {
        Failure::Quota.key().into()
    }
    fn set_rules(&self, available: bool) {
        let rule = if self.config.prefix.is_some() {
            roaming_rule
        } else {
            save_rule
        };
        self.cloud.set_metadata(available.then(rule));
    }
    fn run_in(&mut self, prefix: &Path) {
        self.config.prefix = Some(prefix.to_owned());
        self.cloud.set_metadata(Some(roaming_rule()));
        fs::create_dir_all(Harness::save(self).parent().unwrap()).unwrap();
    }
    /// Rules in the Windows profile: Steam keeps nothing of a Mac build.
    fn set_rules_of_another_build(&self) {
        self.cloud.set_metadata(Some(roaming_rule()));
    }
    fn saves(&self) -> &Content<FakeSteamCloud> {
        &self.saves
    }
    fn library_game(&self) -> u32 {
        self.config.app_id
    }
    fn receipt(&self) -> Receipt<Steam> {
        let platform = match self.config.prefix {
            Some(_) => Platform::Windows,
            None => Platform::Mac,
        };
        Receipt {
            product: Product {
                app_id: self.config.app_id,
                language: "english".into(),
            },
            name: "Game".into(),
            directory: self.config.install.to_string_lossy().into_owned(),
            platform,
            total_bytes: 100,
            needs_verification: false,
            version: Default::default(),
        }
    }
    fn configuration(&self) -> Config {
        self.config.clone()
    }
    fn account_id(&self) -> &u64 {
        &ACCOUNT
    }
    fn root(&self) -> PathBuf {
        self.config.root.clone()
    }
    fn scope(&self) -> StoreScope {
        scope(&self.config, ACCOUNT).into()
    }
    fn account(&self) -> AccountIdentity {
        ACCOUNT.into()
    }
}

mod suite {
    super::cloud_suite!(super::SteamGame);
    super::saves_suite!(super::SteamGame);
}

async fn synced(game: &SteamGame, bytes: &[u8]) {
    fs::write(Harness::save(game), bytes).unwrap();
    game.cloud.publish(SLOT, bytes);
    game.open().prepare(&no_other_session).await.unwrap();
}

#[tokio::test]
async fn a_failed_cloud_connection_identifies_the_step_until_the_next_sync() {
    let game = SteamGame::game();
    synced(&game, b"old").await;
    for _ in 0..3 {
        game.cloud.fail_next_connection(Failure::Network);
    }

    let failure = game.open().maintain(&no_other_session).await.unwrap_err();

    assert!(matches!(failure, Failure::NetworkAt(Step::SignIn)));
    let status = || cloud_status::read(&game.config.root, &Harness::scope(&game)).unwrap();
    let note = record::Configuration::note(&game.config);
    assert_eq!(status().problem.unwrap().key, "backend.steam.cloud.signIn");
    let text = fs::read_to_string(&note).unwrap();
    assert!(text.contains("backend.steam.cloud.signIn"));
    assert!(!text.contains(&ACCOUNT.to_string()));
    assert!(!text.contains(SLOT));
    game.open().maintain(&no_other_session).await.unwrap();
    assert_eq!(status().problem, None);
    assert_eq!(status().uploaded_at, None);
    assert!(!note.exists());
}

#[tokio::test]
async fn cloud_turned_off_in_steam_is_recorded_as_unavailable() {
    let game = SteamGame::game();
    fs::write(Harness::save(&game), b"progress").unwrap();
    game.cloud.set_enabled(Some(false));

    game.open().prepare(&no_other_session).await.unwrap();

    assert_eq!(game.control.status().phase, Phase::Disabled);
    assert_eq!(game.unavailable(), Some(UnavailableReason::Disabled));
}

#[tokio::test]
async fn playing_with_cloud_turned_off_leaves_no_pending_work() {
    let game = SteamGame::game();
    synced(&game, b"old").await;
    game.cloud.set_enabled(Some(false));
    let mut sync = game.open();
    sync.prepare(&no_other_session).await.unwrap();
    sync.started().unwrap();
    fs::write(Harness::save(&game), b"played with Cloud off").unwrap();

    sync.finished(true).await;

    assert_eq!(game.control.status().phase, Phase::Disabled);
    assert_eq!(work(&game).unwrap().pending, None);
    assert_eq!(game.unavailable(), Some(UnavailableReason::Disabled));
    assert!(!listed(&game));
}

#[tokio::test]
async fn unknown_steam_preferences_never_authorize_a_transfer() {
    let game = SteamGame::game();
    synced(&game, b"old").await;
    fs::write(Harness::save(&game), b"new progress").unwrap();
    game.cloud.set_enabled(None);
    let control = Arc::clone(&game.control);
    let answering = std::thread::spawn(move || {
        let shown = control.status().decision_id;
        loop {
            let status = control.status();
            if status.decision_id > shown && !status.allowed_choices.is_empty() {
                assert!(status.allowed_choices.contains(&Choice::LaunchAnyway));
                control
                    .answer(status.decision_id, Choice::LaunchAnyway)
                    .unwrap();
                return status.error;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    });

    game.open().prepare(&no_other_session).await.unwrap();

    assert_eq!(
        answering.join().unwrap().as_deref(),
        Some(Failure::Preferences.key())
    );
    assert_eq!(game.cloud.file(SLOT).unwrap(), b"old");
    assert_eq!(game.cloud.uploads(), 0);
}

#[tokio::test]
async fn maintenance_refuses_an_uninstalled_exit_save_after_its_cloud_rules_changed() {
    let game = SteamGame::game();
    synced(&game, b"old").await;
    let mut sync = game.open();
    sync.prepare(&no_other_session).await.unwrap();
    sync.started().unwrap();
    fs::write(Harness::save(&game), b"last session").unwrap();
    game.cloud.fail_next_connection(Failure::Quota);
    sync.finished(true).await;
    drop(sync);
    uninstall(&game).await;
    let mut changed = save_rule();
    if let CloudMetadata::Object(fields) = &mut changed {
        fields.push(("quota".into(), CloudMetadata::Value("1000".into())));
    }
    game.cloud.set_metadata(Some(changed));

    let refused = cloud_tests::maintain(&game).await;

    assert_eq!(
        refused,
        Err(cloud_tests::player_sees::<SteamGame>(Failure::RulesChanged))
    );
    assert_eq!(game.cloud.file(SLOT).unwrap(), b"old");
    assert!(listed(&game));
    assert_eq!(
        Failure::RulesChanged.key(),
        "backend.steam.cloud.rulesChanged"
    );
}

#[tokio::test]
async fn a_revoked_launch_check_fails_for_the_account_rather_than_as_a_cancellation() {
    let game = SteamGame::game();
    synced(&game, b"old").await;
    game.control.revoke();

    let refused = game.open().prepare(&no_other_session).await;

    assert!(matches!(refused, Err(Failure::Authentication)));
    let status = game.control.status();
    assert_eq!(status.phase, Phase::Failed);
    assert_eq!(status.error.as_deref(), Some(Failure::Authentication.key()));
}

#[tokio::test]
async fn sdk_saves_download_into_the_cache_the_game_reads() {
    let game = SteamGame::game();
    game.cloud.set_metadata(Some(CloudMetadata::Object(vec![
        ("quota".into(), CloudMetadata::Value("1000000".into())),
        ("maxnumfiles".into(), CloudMetadata::Value("1000".into())),
    ])));
    game.cloud.publish("slot.sav", b"cloud progress");
    let mut sync = game.open();

    sync.prepare(&no_other_session).await.unwrap();

    let storage = sync.store().native_storage().unwrap().unwrap();
    assert!(!storage.home.starts_with(&game.config.root));
    let context = sync.store().context.as_ref().unwrap();
    let saved = &context.bindings["slot.sav"].path;
    assert!(saved.starts_with(storage.cache_directory()));
    assert_eq!(fs::read(saved).unwrap(), b"cloud progress");
}

#[tokio::test]
async fn a_windows_game_reads_its_sdk_saves_from_the_same_native_storage() {
    let mut game = SteamGame::game();
    game.config.prefix = Some(game.config.root.with_file_name("prefix"));
    game.cloud.set_metadata(Some(CloudMetadata::Object(vec![
        ("quota".into(), CloudMetadata::Value("1000000".into())),
        ("maxnumfiles".into(), CloudMetadata::Value("1000".into())),
    ])));
    game.cloud.publish_for("slot.sav", b"windows progress", 1);
    game.cloud.publish_for("mac.sav", b"mac progress", 2);
    let mut sync = game.open();

    sync.prepare(&no_other_session).await.unwrap();

    let storage = sync.store().native_storage().unwrap().unwrap();
    assert_eq!(storage.platforms, 1);
    let context = sync.store().context.as_ref().unwrap();
    assert!(!context.bindings.contains_key("mac.sav"));
    let saved = &context.bindings["slot.sav"].path;
    assert!(saved.starts_with(storage.cache_directory()));
    assert_eq!(fs::read(saved).unwrap(), b"windows progress");
    let index = storage.cache_directory();
    assert_eq!(
        crate::steam::host::native_cache_files(index, 42, storage.platforms)
            .unwrap()
            .len(),
        1
    );
}

/// HELLDIVERS 2 has only an SDK quota. A Windows directory separator
/// belongs to the remote key, while the native host uses a Mac path.
#[tokio::test]
async fn windows_sdk_names_round_trip_through_the_native_index_without_creating_a_second_save() {
    let mut game = SteamGame::game();
    game.config.prefix = Some(game.config.root.with_file_name("prefix"));
    game.cloud
        .set_metadata(Some(rules(&[("quota", "100000"), ("maxnumfiles", "4")])));
    let name = r"settings\slot.bin";
    game.cloud.publish_for(name, b"elsewhere", 1);
    {
        let mut sync = game.open();
        sync.maintain(&no_other_session).await.unwrap();
        let storage = sync.store().native_storage().unwrap().unwrap();
        let files =
            crate::steam::host::native_cache_files(storage.cache_directory(), 42, 1).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "settings/slot.bin");
        assert_eq!(fs::read(&files[0].path).unwrap(), b"elsewhere");
        fs::write(&files[0].path, b"here").unwrap();
    }
    game.open().maintain(&no_other_session).await.unwrap();
    assert_eq!(game.cloud.uploads(), 1);
    assert_eq!(game.cloud.file(name).unwrap(), b"here");
    assert!(game.cloud.file("settings/slot.bin").is_none());
}

fn windows_aliases() -> [(CloudMetadata, &'static str, &'static str); 3] {
    [
        (
            rules(&[("quota", "100000"), ("maxnumfiles", "4")]),
            r"settings\slot.bin",
            "settings/slot.bin",
        ),
        (
            local_low_rules("semiwork/Repo", None),
            r"%WinAppDataLocalLow%semiwork\Repo\slot.es3",
            "%WinAppDataLocalLow%semiwork/Repo/slot.es3",
        ),
        (
            rules(&[("quota", "100000"), ("maxnumfiles", "4")]),
            r"Settings\slot.bin",
            "settings/SLOT.bin",
        ),
    ]
}

#[tokio::test]
async fn a_windows_save_rewritten_in_another_case_keeps_its_cloud_key() {
    for (metadata, name, local, index_name) in [
        (
            local_low_rules(
                "semiwork/Repo",
                Some("semiwork/Repo/Cache/Icons/CosmeticsPresets"),
            ),
            r"%WinAppDataLocalLow%semiwork\Repo\Save\slot.es3",
            "Slot.es3",
            None,
        ),
        (
            rules(&[("quota", "128000000"), ("maxnumfiles", "220")]),
            r"saves\slot.sav",
            "Slot.sav",
            None,
        ),
        (
            rules(&[("quota", "128000000"), ("maxnumfiles", "220")]),
            r"saves\slot.sav",
            "Slot.sav",
            Some("saves/Slot.sav"),
        ),
    ] {
        let mut game = SteamGame::game();
        game.config.prefix = Some(game.config.root.with_file_name("prefix"));
        game.cloud.set_metadata(Some(metadata));
        game.cloud.publish_for(name, b"elsewhere", 1);
        let mut sync = game.open();
        prepared_without_a_question(&mut sync).await;
        let storage = sync.store().native_storage().unwrap().unwrap();
        let path = sync.store().context().unwrap().bindings[name].path.clone();
        let rewritten = path.with_file_name(local);
        // A case-sensitive volume would have two independent names.
        if !rewritten.exists() {
            continue;
        }
        sync.started().unwrap();
        fs::rename(path, &rewritten).unwrap();
        fs::write(&rewritten, b"here").unwrap();
        if let Some(index_name) = index_name {
            let cache = storage.cache_directory().join("remotecache.vdf");
            let index = fs::read_to_string(&cache).expect("native SDK index");
            assert!(
                index.contains("saves/slot.sav"),
                "missing SDK save in {index}"
            );
            fs::write(cache, index.replace("saves/slot.sav", index_name))
                .expect("rewrite SDK index");
        }
        crate::steam::host::native_cache_files(storage.cache_directory(), 42, 1).unwrap();
        sync.finished(true).await;
        assert_eq!(game.control.status().phase, Phase::Synced);
        assert_eq!(game.cloud.file(name).unwrap(), b"here");
        assert_eq!(game.cloud.uploads(), 1);
    }
}

#[tokio::test]
async fn windows_separators_never_turn_two_cloud_keys_into_one_local_save() {
    for (metadata, first, second) in windows_aliases() {
        let mut game = SteamGame::game();
        game.config.prefix = Some(game.config.root.with_file_name("prefix"));
        game.cloud.set_metadata(Some(metadata));
        game.cloud.publish_for(first, b"one", 1);
        game.cloud.publish_for(second, b"two", 1);
        let failure = game.open().maintain(&no_other_session).await.unwrap_err();
        assert_eq!(failure.key(), "backend.steam.cloud.paths");
        assert_eq!(game.cloud.downloads(), 0);
        assert_eq!(game.cloud.uploads(), 0);
    }
}

#[tokio::test]
async fn a_new_cloud_key_cannot_take_over_an_archived_save_between_syncs() {
    for (metadata, first, second) in windows_aliases() {
        let mut game = SteamGame::game();
        game.config.prefix = Some(game.config.root.with_file_name("prefix"));
        game.cloud.set_metadata(Some(metadata));
        game.cloud.publish_for(first, b"elsewhere", 1);
        let path = {
            let mut sync = game.open();
            sync.maintain(&no_other_session).await.unwrap();
            sync.store().native_storage().unwrap();
            sync.store().context.as_ref().unwrap().bindings[first]
                .path
                .clone()
        };
        fs::write(&path, b"here").unwrap();
        game.cloud.rename(first, second);

        for _ in 0..2 {
            let failure = game.open().maintain(&no_other_session).await.unwrap_err();
            assert!(matches!(failure, Failure::AmbiguousPaths));
            assert_eq!(failure.key(), "backend.steam.cloud.paths");
            assert_eq!(game.cloud.downloads(), 1);
            assert_eq!(game.cloud.uploads(), 0);
            assert_eq!(fs::read(&path).unwrap(), b"here");
            assert!(game.cloud.file(first).is_none());
            assert_eq!(game.cloud.file(second).unwrap(), b"elsewhere");
            let (store, vault) = game.adapter();
            let archived = vault.local().unwrap();
            assert_eq!(archived.0.len(), 1);
            assert_eq!(
                vault.read_content(&archived.0[first]).unwrap(),
                b"elsewhere"
            );
            let context = store.context().unwrap();
            assert_eq!(context.listing.files[0].name, first);
            assert_eq!(context.bindings[first].path, path);
        }

        game.cloud.rename(second, first);
        game.open().maintain(&no_other_session).await.unwrap();
        assert_eq!(game.cloud.file(first).unwrap(), b"here");
        assert_eq!(game.cloud.uploads(), 1);
    }
}

/// Saves in the Windows profile's roaming AppData, as ELDEN RING's.
fn roaming_rule() -> CloudMetadata {
    let rule = CloudMetadata::Object(
        [
            ("root", "WinAppDataRoaming"),
            ("path", "Game"),
            ("pattern", "*.sav"),
            ("recursive", "0"),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), CloudMetadata::Value(value.into())))
        .collect(),
    );
    CloudMetadata::Object(vec![(
        "savefiles".into(),
        CloudMetadata::Object(vec![("0".into(), rule)]),
    )])
}

/// Rules for every platform in the game's install directory, as Quake's: the
/// rules spell the directory `Id1`, the server's older files `id1`.
fn all_platforms_install_rules() -> CloudMetadata {
    let value = |text: &str| CloudMetadata::Value(text.into());
    let rule = |pattern: &str| {
        CloudMetadata::Object(vec![
            ("root".into(), value("gameinstall")),
            ("path".into(), value("Id1")),
            ("pattern".into(), value(pattern)),
            (
                "platforms".into(),
                CloudMetadata::Object(vec![("1".into(), value("all"))]),
            ),
        ])
    };
    CloudMetadata::Object(vec![(
        "savefiles".into(),
        CloudMetadata::Object(vec![
            ("0".into(), rule("*.sav")),
            ("1".into(), rule("config.cfg")),
        ]),
    )])
}

#[tokio::test]
async fn a_fresh_windows_prefix_downloads_and_updates_the_original_cloud_name() {
    let mut game = SteamGame::game();
    game.config.prefix = Some(game.config.root.with_file_name("prefix"));
    // Tropico 4 declares both Auto-Cloud folders and an SDK quota.
    let mut metadata = roaming_rule();
    if let CloudMetadata::Object(fields) = &mut metadata {
        fields.push(("quota".into(), CloudMetadata::Value("100000000".into())));
        fields.push(("maxnumfiles".into(), CloudMetadata::Value("400".into())));
    }
    game.cloud.set_metadata(Some(metadata));
    let local = Harness::save(&game);
    let roaming = local.parent().unwrap().parent().unwrap();
    fs::create_dir_all(roaming).unwrap();
    if !roaming.with_file_name("roaming").is_dir() {
        return;
    }
    let historical = "%WinAppDataRoaming%game/slot.sav";
    game.cloud.publish_for(historical, b"saved", 1);
    let mut sync = game.open();
    prepared_without_a_question(&mut sync).await;
    assert!(sync.store().native_storage().unwrap().is_some());
    assert_eq!(fs::read(&local).unwrap(), b"saved");
    assert_eq!(game.cloud.uploads(), 0);
    sync.started().unwrap();
    fs::write(&local, b"more progress").unwrap();
    sync.finished(true).await;
    assert_eq!(game.control.status().phase, Phase::Synced);
    assert_eq!(game.cloud.file(historical).unwrap(), b"more progress");
    assert!(game.cloud.file(ROAMING).is_none());
}

#[tokio::test]
async fn rules_for_all_platforms_sync_files_the_server_spells_in_another_case() {
    let mut game = SteamGame::game();
    let prefix = game.config.root.join("fixture-prefix");
    game.run_in(&prefix);
    game.cloud.set_metadata(Some(all_platforms_install_rules()));
    let local = game.config.install.join("Id1/test.sav");
    fs::create_dir_all(local.parent().unwrap()).unwrap();
    // Only a case-insensitive volume, macOS's default, reaches `Id1` as `id1`.
    if !game.config.install.join("id1").is_dir() {
        return;
    }
    fs::write(&local, b"synthetic initial progress").unwrap();
    let remote = "%GameInstall%Id1/test.sav";
    game.cloud
        .publish_for(remote, b"synthetic initial progress", u32::MAX);
    let config = game.config.install.join("Id1/config.cfg");
    fs::write(&config, b"synthetic initial config").unwrap();
    let historical_config = "%GameInstall%id1/config.cfg";
    game.cloud
        .publish_for(historical_config, b"synthetic initial config", u32::MAX);
    let mut sync = game.open();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        sync.prepare(&no_other_session),
    )
    .await
    .expect("rules for all platforms should not block on an unsupported-rule question")
    .unwrap();
    assert_eq!(game.control.status().phase, Phase::Ready);
    assert_eq!(game.cloud.uploads(), 0);
    sync.started().unwrap();
    fs::write(&local, b"synthetic new progress").unwrap();
    fs::write(&config, b"synthetic new config").unwrap();
    fs::write(
        game.config.install.join("Id1/new.sav"),
        b"synthetic new file",
    )
    .unwrap();
    sync.finished(true).await;
    assert_eq!(game.control.status().phase, Phase::Synced);
    assert_eq!(game.cloud.file(remote).unwrap(), b"synthetic new progress");
    assert_eq!(
        game.cloud.file(historical_config).unwrap(),
        b"synthetic new config"
    );
    assert!(game.cloud.file("%GameInstall%Id1/config.cfg").is_none());
    let new_remote = "%GameInstall%Id1/new.sav";
    assert_eq!(game.cloud.file(new_remote).unwrap(), b"synthetic new file");
    assert_eq!(game.cloud.file_platforms(new_remote), Some(u32::MAX));
}

#[tokio::test]
async fn a_mac_build_whose_rules_are_all_for_windows_starts_without_cloud() {
    let game = SteamGame::game();
    game.cloud.set_metadata(Some(roaming_rule()));

    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        game.open().prepare(&no_other_session),
    )
    .await
    .expect("no question before the launch")
    .unwrap();

    let status = game.control.status();
    assert_eq!(status.phase, Phase::Unsupported);
    assert_eq!(status.error, None);
    assert_eq!(game.unavailable(), Some(UnavailableReason::Unsupported));
}

#[tokio::test]
async fn an_uninstall_of_a_build_steam_keeps_no_saves_of_fences_what_the_other_build_archived() {
    let mut game = SteamGame::game();
    let prefix = game.config.root.with_file_name("Prefixes/game");
    game.run_in(&prefix);
    cloud_tests::synced(&game, b"progress").await;
    // The same game's Mac build, whose saves Steam keeps none of: its rules
    // are all in the Windows profile.
    game.config.prefix = None;

    cloud_tests::archive(&game).await.unwrap();
    assert!(
        work(&game).unwrap().installation_removed,
        "the fence goes up before any file goes"
    );
    fs::remove_dir_all(&game.config.install).unwrap();
    cloud_tests::record_removal(&game).await.unwrap();

    let saved = Context::load(&game.config, &ACCOUNT).unwrap().unwrap();
    assert_eq!(saved.config.prefix.as_deref(), Some(prefix.as_path()));
    assert_eq!(
        saved.work(),
        Work {
            pending: None,
            installation_removed: true,
        }
    );
    assert!(!listed(&game));
    // A save the Windows build misses afterwards is restored from the
    // archive, never sent as deleted.
    game.config.prefix = Some(prefix);
    fs::create_dir_all(&game.config.install).unwrap();
    fs::remove_file(Harness::save(&game)).unwrap();

    game.open().prepare(&no_other_session).await.unwrap();

    assert_eq!(fs::read(Harness::save(&game)).unwrap(), b"progress");
    assert_eq!(game.cloud.file(ROAMING).unwrap(), b"progress");
    assert_eq!(game.cloud.uploads(), 0);
    assert!(!work(&game).unwrap().installation_removed);
}

#[tokio::test]
async fn a_game_behind_an_app_id_redirect_starts_without_cloud_and_uninstalls_without_an_archive() {
    let game = SteamGame::game();
    let mut redirected = save_rule();
    if let CloudMetadata::Object(fields) = &mut redirected {
        fields.push(("appidredirect".into(), CloudMetadata::Value("480".into())));
    }
    game.cloud.set_metadata(Some(redirected));
    fs::write(Harness::save(&game), b"progress").unwrap();

    game.open().prepare(&no_other_session).await.unwrap();
    assert_eq!(game.control.status().phase, Phase::Unsupported);
    assert_eq!(game.unavailable(), Some(UnavailableReason::Unsupported));

    uninstall(&game).await;

    assert_eq!(work(&game), None);
    assert!(!game.config.install.exists());
}

/// `rules`, once Steam redirects the game's Cloud to another app.
fn redirected(mut rules: CloudMetadata) -> CloudMetadata {
    if let CloudMetadata::Object(fields) = &mut rules {
        fields.push(("appidredirect".into(), CloudMetadata::Value("480".into())));
    }
    rules
}

/// The file that holds the game's Cloud record.
fn record_file(game: &SteamGame) -> PathBuf {
    let directory = Harness::scope(game).directory(&game.config.root).unwrap();
    directory.join(Context::FILE)
}

#[tokio::test]
async fn an_uninstall_is_refused_once_steam_keeps_no_saves_of_the_build_that_synced_them() {
    // Since the build last synced, Steam redirected the game's Cloud to
    // another app, or left rules for its other build only.
    for unfollowed in [redirected(save_rule()), roaming_rule()] {
        let game = SteamGame::game();
        synced(&game, b"progress").await;
        fs::write(Harness::save(&game), b"played since").unwrap();
        let before = fs::read(record_file(&game)).unwrap();
        game.cloud.set_metadata(Some(unfollowed));

        let refused = cloud_tests::archive(&game).await.unwrap_err();

        assert_eq!(
            refused,
            cloud_tests::player_sees::<SteamGame>(Failure::Unsupported)
        );
        assert_eq!(
            Failure::Unsupported.key(),
            "backend.steam.cloud.unsupported"
        );
        assert_eq!(fs::read(record_file(&game)).unwrap(), before);
        assert_eq!(fs::read(Harness::save(&game)).unwrap(), b"played since");
        let vault = cloud_tests::vault(&game);
        let archived = vault.local().unwrap();
        assert_eq!(vault.read_content(&archived.0[SLOT]).unwrap(), b"progress");
    }
}

#[tokio::test]
async fn an_uninstall_is_refused_behind_a_redirect_though_the_engine_moved_the_build_that_synced() {
    let mut game = SteamGame::game();
    let rosetta = game.config.root.with_file_name("Prefixes/game");
    game.run_in(&rosetta);
    cloud_tests::synced(&game, b"progress").await;
    fs::write(Harness::save(&game), b"played since").unwrap();
    let played = Harness::save(&game);
    let before = fs::read(record_file(&game)).unwrap();
    // The Linux engine readied a prefix of its own for the same build, then
    // Steam redirected the game's Cloud to another app.
    let linux = game
        .config
        .root
        .with_file_name("Prefixes/game-linux/prefix");
    game.run_in(&linux);
    game.cloud.set_metadata(Some(redirected(roaming_rule())));

    let refused = cloud_tests::archive(&game).await.unwrap_err();

    assert_eq!(
        refused,
        cloud_tests::player_sees::<SteamGame>(Failure::Unsupported)
    );
    assert_eq!(fs::read(record_file(&game)).unwrap(), before);
    assert_eq!(fs::read(played).unwrap(), b"played since");
}

#[tokio::test]
async fn an_uninstall_is_refused_when_obelisk_holds_saves_steam_keeps_none_of_without_a_record() {
    let game = SteamGame::game();
    synced(&game, b"progress").await;
    // The archive still holds the game's saves, and their record is gone.
    fs::remove_file(record_file(&game)).unwrap();
    game.cloud.set_metadata(Some(roaming_rule()));

    let refused = cloud_tests::archive(&game).await.unwrap_err();

    assert_eq!(
        refused,
        cloud_tests::player_sees::<SteamGame>(Failure::Unsupported)
    );
    assert_eq!(work(&game), None, "no record is made");
    assert_eq!(fs::read(Harness::save(&game)).unwrap(), b"progress");
}

#[test]
fn a_lost_archive_capture_is_a_storage_failure_of_the_steam_runtime() {
    use crate::cloud::saves::Storefront as _;
    assert_eq!(
        Content::<FakeSteamCloud>::capture_lost(),
        "backend.steam.runtime.storageFailed"
    );
}

#[tokio::test]
async fn maintenance_of_an_uninstalled_game_without_a_record_has_nothing_to_sync() {
    let game = SteamGame::game();
    fs::remove_dir_all(&game.config.install).unwrap();

    let refused = cloud_tests::maintain(&game).await;

    assert_eq!(
        refused,
        Err(cloud_tests::player_sees::<SteamGame>(Failure::Unsupported))
    );
}

#[tokio::test]
async fn launching_anyway_past_rules_obelisk_cannot_follow_starts_the_game() {
    let game = SteamGame::game();
    // Two quotas: Obelisk cannot tell which one the game's SDK saves get.
    game.cloud.set_metadata(Some(rules(&[
        ("quota", "1000000"),
        ("QUOTA", "2000000"),
        ("maxnumfiles", "1000"),
    ])));
    let answering = answer(&game.control, Choice::LaunchAnyway);

    game.open().prepare(&no_other_session).await.unwrap();

    answering.join().unwrap();
    let status = game.control.status();
    assert_eq!(status.phase, Phase::Pending);
    assert_eq!(status.error.as_deref(), Some(Failure::Unsupported.key()));
}

/// The first run leaves an exit capture those rules can never satisfy; the
/// next launch still asks, and does not stop on it.
#[tokio::test]
async fn launching_anyway_past_rules_obelisk_cannot_follow_works_on_every_launch() {
    let game = SteamGame::game();
    game.cloud.set_metadata(Some(rules(&[
        ("quota", "1000000"),
        ("QUOTA", "2000000"),
        ("maxnumfiles", "1000"),
    ])));

    for launch in 0..3 {
        let answering = answer(&game.control, Choice::LaunchAnyway);
        let mut sync = game.open();

        sync.prepare(&no_other_session)
            .await
            .unwrap_or_else(|_| panic!("launch {launch} asks and goes on"));

        answering.join().unwrap();
        assert_eq!(game.control.status().phase, Phase::Pending);
        // The supervisor asks for SDK storage between admission and spawn.
        assert!(sync.store().native_storage().unwrap().is_none());
        sync.started().unwrap();
        // Cover both a normal exit and a supervisor lost during play.
        if launch != 1 {
            sync.finished(true).await;
        }
        assert_eq!(cloud_tests::pending(&game), Some(sync::Pending::Capture));
    }
    assert_eq!(game.cloud.uploads(), 0);
}

/// Steam's top-level Cloud rules for a game, each value as text.
fn rules(fields: &[(&str, &str)]) -> CloudMetadata {
    CloudMetadata::Object(
        fields
            .iter()
            .map(|(key, value)| ((*key).into(), CloudMetadata::Value((*value).into())))
            .collect(),
    )
}

/// Rules of games whose Steam Cloud is off: no Auto-Cloud rule, and no SDK
/// storage a file fits in. The first are The Sims 2 Legacy Collection's.
const CLOUD_OFF: [&[(&str, &str)]; 4] = [
    &[("quota", "0"), ("maxnumfiles", "0")],
    &[("quota", "1000000")],
    &[("quota", "unlimited"), ("maxnumfiles", "1000")],
    &[],
];

/// A launch check that must not ask anything.
async fn prepared_without_a_question(sync: &mut Session<FakeSteamCloud>) {
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        sync.prepare(&no_other_session),
    )
    .await
    .expect("no question before the launch")
    .unwrap();
}

#[tokio::test]
async fn a_game_whose_steam_cloud_is_off_launches_and_uninstalls_without_a_question() {
    for fields in CLOUD_OFF {
        let game = SteamGame::game();
        game.cloud.set_metadata(Some(rules(fields)));

        // A second launch finds no exit save the first one left.
        for _ in 0..2 {
            let mut sync = game.open();
            prepared_without_a_question(&mut sync).await;
            assert_eq!(
                game.control.status().phase,
                Phase::Unsupported,
                "{fields:?}"
            );
            assert_eq!(game.unavailable(), Some(UnavailableReason::NoCloud));
            assert!(sync.store().native_storage().unwrap().is_none());
            sync.started().unwrap();
            sync.finished(true).await;
            assert_eq!(work(&game), None, "no record is made");
        }
        assert!(!listed(&game));

        uninstall(&game).await;

        assert!(!game.config.install.exists());
        assert_eq!(work(&game), None);
    }
}

#[tokio::test]
async fn a_record_an_older_version_saved_for_a_game_whose_steam_cloud_is_off_is_dropped() {
    for uninstalled_first in [false, true] {
        let game = SteamGame::game();
        let off = rules(CLOUD_OFF[0]);
        game.cloud.set_metadata(Some(off.clone()));
        // As Obelisk 0.6.4 left it once its launch failed: the rules and
        // Steam's listing, and no work.
        let mut stale = Context::new(&game.config, ACCOUNT, off);
        stale.listing.change_number = 1;
        stale.save().unwrap();
        if uninstalled_first {
            uninstall(&game).await;
            assert!(work(&game).unwrap().installation_removed);
            fs::create_dir_all(&game.config.install).unwrap();
        }
        let mut sync = game.open();

        prepared_without_a_question(&mut sync).await;

        assert_eq!(game.control.status().phase, Phase::Unsupported);
        assert_eq!(game.unavailable(), Some(UnavailableReason::NoCloud));
        assert!(!record_file(&game).exists());
        assert!(sync.store().native_storage().unwrap().is_none());
        sync.started().unwrap();
        sync.finished(true).await;
        drop(sync);
        assert_eq!(work(&game), None);
        prepared_without_a_question(&mut game.open()).await;
        uninstall(&game).await;
    }
}

#[tokio::test]
async fn saves_obelisk_holds_keep_their_record_once_steam_turns_the_games_cloud_off() {
    let game = SteamGame::game();
    synced(&game, b"progress").await;
    game.cloud.set_metadata(Some(rules(CLOUD_OFF[0])));
    let answering = answer(&game.control, Choice::LaunchAnyway);

    game.open().prepare(&no_other_session).await.unwrap();

    answering.join().unwrap();
    let status = game.control.status();
    assert_eq!(status.phase, Phase::Pending);
    assert_eq!(status.error.as_deref(), Some(Failure::Unsupported.key()));
    assert!(record_file(&game).exists());
    let vault = cloud_tests::vault(&game);
    let archived = vault.local().unwrap();
    assert_eq!(vault.read_content(&archived.0[SLOT]).unwrap(), b"progress");
}

#[tokio::test]
async fn auto_cloud_syncs_without_sdk_storage_when_steam_gives_it_zero_quota() {
    let game = SteamGame::game();
    let mut metadata = save_rule();
    if let CloudMetadata::Object(fields) = &mut metadata {
        fields.push(("quota".into(), CloudMetadata::Value("0".into())));
        fields.push(("maxnumfiles".into(), CloudMetadata::Value("0".into())));
    }
    game.cloud.set_metadata(Some(metadata));
    game.cloud.publish(SLOT, b"saved");
    let mut sync = game.open();
    prepared_without_a_question(&mut sync).await;
    assert!(sync.store().native_storage().unwrap().is_none());
    assert_eq!(fs::read(Harness::save(&game)).unwrap(), b"saved");
    sync.started().unwrap();
    fs::write(Harness::save(&game), b"new save").unwrap();
    sync.finished(true).await;
    assert_eq!(game.cloud.file(SLOT).unwrap(), b"new save");
}

#[tokio::test]
async fn rules_that_keep_saves_are_followed_and_recorded_whatever_their_sdk_quota() {
    let mut zero_quota = save_rule();
    if let CloudMetadata::Object(fields) = &mut zero_quota {
        fields.push(("quota".into(), CloudMetadata::Value("0".into())));
        fields.push(("maxnumfiles".into(), CloudMetadata::Value("0".into())));
    }
    let sdk = rules(&[("quota", "1000000"), ("maxnumfiles", "1000")]);
    for metadata in [zero_quota, sdk] {
        let game = SteamGame::game();
        game.cloud.set_metadata(Some(metadata.clone()));
        let (mut adapter, mut vault) = game.adapter();
        let mut cm = adapter.connect(&game.control).await.unwrap();

        let availability = adapter.rules(&mut cm, &mut vault, true).await.unwrap();

        assert_eq!(availability, Availability::Available, "{metadata:?}");
        let saved = Context::load(&game.config, &ACCOUNT).unwrap().unwrap();
        assert_eq!(saved.metadata, metadata);
    }
}

#[test]
fn cleanup_keeps_the_last_durable_context_when_memory_has_advanced() {
    let game = SteamGame::game();
    Context::new(&game.config, ACCOUNT, save_rule())
        .save()
        .unwrap();
    let (mut adapter, mut vault) = game.adapter();
    let stage = |bytes: &[u8]| Manifest([(SLOT.into(), vault.stage(bytes, 2).unwrap())].into());
    let desired = stage(b"durable exit");
    let remote = RemoteView {
        revision: "2".into(),
        files: stage(b"durable conflict"),
    };
    let context = adapter.context.as_mut().unwrap();
    context.desired = Some(desired.clone());
    context.needs_work = true;
    context.remote = remote.clone();
    context.save().unwrap();
    // As after an unsuccessful context write, disk still owns these bytes.
    context.desired = None;
    context.remote = RemoteView {
        revision: "3".into(),
        files: Manifest::default(),
    };

    let retained = adapter.retained().unwrap();
    vault
        .collect_garbage(&retained.iter().collect::<Vec<_>>())
        .unwrap();

    assert!(vault.read_content(&desired.0[SLOT]).is_ok());
    assert!(vault.read_content(&remote.files.0[SLOT]).is_ok());
}

fn queued_upload(game: &SteamGame) -> (Adapter<FakeSteamCloud>, Vault) {
    let (mut adapter, mut vault) = game.adapter();
    let before = vault.baseline().unwrap().clone();
    vault.set_preferences(Preferences {
        account_enabled: Some(true),
        game_enabled: Some(true),
    });
    let bindings = adapter
        .context
        .as_mut()
        .unwrap()
        .bindings(&vault, None, true)
        .unwrap();
    let local = vault.capture(&bindings).unwrap();
    let authorization = vault.authorize(ACCOUNT).unwrap();
    vault
        .queue_upload(&local, &before, "steam-cm-autocloud", authorization)
        .unwrap();
    let context = adapter.context.as_mut().unwrap();
    context.set_work(Work {
        pending: Some(sync::Pending::Upload { desired: local }),
        installation_removed: false,
    });
    context.save().unwrap();
    (adapter, vault)
}

#[tokio::test]
async fn another_device_matching_our_unsent_queue_is_not_a_confirmed_upload() {
    let game = SteamGame::game();
    synced(&game, b"old").await;
    fs::write(Harness::save(&game), b"new progress").unwrap();
    drop(queued_upload(&game));
    crate::tests::wait_for_lock_release(&game.config.root.join("owner.lock"));
    game.cloud.publish(SLOT, b"new progress");

    game.open().prepare(&no_other_session).await.unwrap();

    assert_eq!(game.cloud.uploads(), 0);
    let status = cloud_status::read(&game.config.root, &Harness::scope(&game)).unwrap();
    assert_eq!(status.uploaded_at, None);
}

/// An upload whose receipt was lost: the vault may have committed it, and
/// its transaction stopped in `phase`.
fn lost_receipt(game: &SteamGame, phase: steam_kit::cloud::UploadPhase) -> (PathBuf, Vec<u8>) {
    let (mut adapter, mut vault) = queued_upload(game);
    let transaction = UploadTransaction::create(
        &store::directory(&game.config, ACCOUNT).unwrap(),
        adapter.context().unwrap().listing.clone(),
        vec![CloudUpload {
            name: SLOT.into(),
            bytes: fs::read(Harness::save(game)).unwrap(),
            timestamp: 1,
            platforms: 2,
        }],
        vec![],
    )
    .unwrap();
    let directory = transaction.directory().to_path_buf();
    drop(transaction);
    let journal = directory.join("state.json");
    let mut state: serde_json::Value =
        serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    state["phase"] = serde_json::to_value(phase).unwrap();
    state["unanswered_mutation"] = true.into();
    let old_bytes = serde_json::to_vec(&state).unwrap();
    fs::write(&journal, &old_bytes).unwrap();
    let context = adapter.context.as_mut().unwrap();
    context.transaction = Some(directory);
    context.save().unwrap();
    let pending = vault.pending().unwrap().clone();
    let authorization = vault.authorize(ACCOUNT).unwrap();
    vault
        .begin_upload(&pending.id, authorization, &pending.against)
        .unwrap();
    drop((adapter, vault));
    crate::tests::wait_for_lock_release(&game.config.root.join("owner.lock"));
    (journal, old_bytes)
}

#[tokio::test]
async fn a_lost_receipt_reopens_a_fresh_upload_without_rewriting_the_old_transaction() {
    use steam_kit::cloud::UploadPhase;
    for phase in [
        UploadPhase::Beginning,
        UploadPhase::Open { batch_id: 7 },
        UploadPhase::Interrupted { batch_id: Some(7) },
        UploadPhase::Closed { batch_id: 7 },
    ] {
        let game = SteamGame::game();
        synced(&game, b"old").await;
        fs::write(Harness::save(&game), b"new progress").unwrap();
        let (journal, old_bytes) = lost_receipt(&game, phase);

        game.open().prepare(&no_other_session).await.unwrap();

        assert_eq!(game.cloud.file(SLOT).unwrap(), b"new progress");
        assert_eq!(game.cloud.uploads(), 1, "one fresh upload");
        assert_eq!(fs::read(&journal).unwrap(), old_bytes);
        let saved = Context::load(&game.config, &ACCOUNT).unwrap().unwrap();
        assert!(saved.transaction.is_none());
        assert_eq!(saved.work().pending, None);
    }
}

#[tokio::test]
async fn an_upload_that_landed_before_its_receipt_was_lost_is_not_sent_again() {
    let game = SteamGame::game();
    synced(&game, b"old").await;
    fs::write(Harness::save(&game), b"new progress").unwrap();
    lost_receipt(&game, steam_kit::cloud::UploadPhase::Closed { batch_id: 7 });
    // The server committed it before the reply was lost.
    game.cloud.publish(SLOT, b"new progress");

    game.open().prepare(&no_other_session).await.unwrap();

    assert_eq!(game.cloud.uploads(), 0);
    let vault = Vault::open(&game.config.root, scope(&game.config, ACCOUNT)).unwrap();
    assert!(vault.pending().is_none());
    assert_eq!(
        vault
            .read_content(&vault.baseline().unwrap().files.0[SLOT])
            .unwrap(),
        b"new progress"
    );
}

#[test]
fn receipt_recovery_keeps_hard_errors_and_allows_a_fresh_read_after_timeout() {
    use steam_kit::cloud::CloudError;
    for error in [
        CloudError::Uncertain,
        CloudError::Network,
        CloudError::Timeout,
        CloudError::Changed,
    ] {
        assert!(!recovery_is_settled(Err(error), false).unwrap());
    }
    for error in [
        CloudError::Revoked,
        CloudError::Storage,
        CloudError::Integrity,
        CloudError::Invalid("fixture"),
    ] {
        assert!(recovery_is_settled(Err(error), false).is_err());
    }
    assert!(recovery_is_settled(Ok(()), true).unwrap());
}

/// Matching the LocalLow declarations of Crime Simulator and R.E.P.O.
/// The latter also has an SDK quota and a nested second rule.
fn local_low_rules(path: &str, icons: Option<&str>) -> CloudMetadata {
    let value = |text: &str| CloudMetadata::Value(text.into());
    let rule = |path: &str, pattern: &str, recursive: &str| {
        CloudMetadata::Object(vec![
            ("root".into(), value("WinAppDataLocalLow")),
            ("path".into(), value(path)),
            ("pattern".into(), value(pattern)),
            ("recursive".into(), value(recursive)),
        ])
    };
    let mut rules = vec![(
        "0".into(),
        rule(path, "*.es3", if icons.is_some() { "1" } else { "0" }),
    )];
    if let Some(icons) = icons {
        rules.push(("1".into(), rule(icons, "*.png", "0")));
    }
    CloudMetadata::Object(vec![
        ("quota".into(), value("100000000")),
        ("maxnumfiles".into(), value("10000")),
        ("savefiles".into(), CloudMetadata::Object(rules)),
    ])
}

#[tokio::test]
async fn local_low_keeps_the_windows_remote_spelling_for_the_return_upload() {
    for (path, icons, name, local) in [
        (
            "CookieDev/Crime Simulator/",
            None,
            r"%WinAppDataLocalLow%CookieDev\Crime Simulator\slot.es3",
            "CookieDev/Crime Simulator/slot.es3",
        ),
        (
            "semiwork/Repo",
            Some("semiwork/Repo/Cache/Icons/CosmeticsPresets"),
            r"%WinAppDataLocalLow%\semiwork\Repo\Save\S1.es3",
            "semiwork/Repo/Save/S1.es3",
        ),
    ] {
        let mut game = SteamGame::game();
        let prefix = game.config.root.with_file_name("prefix");
        let save = crate::wine::profile(&prefix)
            .join("AppData/LocalLow")
            .join(local);
        game.config.prefix = Some(prefix);
        game.cloud.set_metadata(Some(local_low_rules(path, icons)));
        game.cloud.publish_for(name, b"elsewhere", 1);
        game.open().maintain(&no_other_session).await.unwrap();
        assert_eq!(fs::read(&save).unwrap(), b"elsewhere");
        fs::write(&save, b"here").unwrap();
        game.open().maintain(&no_other_session).await.unwrap();
        assert_eq!(game.cloud.file(name).unwrap(), b"here");
        assert_eq!(game.cloud.uploads(), 1);
    }
}

#[tokio::test]
async fn an_unmappable_cloud_path_is_reported_without_disclosing_the_name_or_transferring_any_save()
{
    let game = SteamGame::game();
    game.cloud
        .publish("%GameInstall%../private.sav", b"elsewhere");
    let failure = game.open().maintain(&no_other_session).await.unwrap_err();
    assert_eq!(failure.key(), "backend.steam.cloud.paths");
    assert_eq!(game.cloud.uploads(), 0);
    assert_eq!(game.cloud.downloads(), 0);
    let note = fs::read_to_string(record::Configuration::note(&game.config)).unwrap();
    assert!(note.contains("backend.steam.cloud.paths"));
    assert!(!note.contains("private.sav"));
}
