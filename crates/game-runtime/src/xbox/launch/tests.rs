//! The Xbox launch through the supervisor's interface: a real installation
//! folder holding its receipt, its configuration and its sealed program,
//! Xbox's own supervisor, and the shared exec helper, which stands for Wine.
//! Its Xbox services are fakes: the Store's licence, the opening of the
//! sealed program and the runtime's host. The shared lifecycle scenarios
//! script a Cloud sync and presence that an Xbox launch does not have, so
//! none of them runs for it.
use super::*;
use crate::supervisor::session::tests::{
    Harness, QUICK, Script, fixture_directory, inspect, launch, record, script, write_helper,
};
use crate::supervisor::{Phase, Record, storage};
use obelisk_core::OnlineStatus;
use std::{fs, path::PathBuf, time::SystemTime};

const ACCOUNT: &str = "2533274790412952";
const PRODUCT: &str = "BQVQTL3PCH05";
/// What the handoff carries as the account's record.
const RECORD: &str = "fixture-record";

pub(crate) struct XboxHarness;

/// The installation folder of the PC build, in the test directory.
fn install(directory: &Path) -> PathBuf {
    directory.join("install")
}

/// A completed installation whose configuration names `Game.exe` for a PC:
/// a sealed program, which reads as no Windows program.
fn installed(directory: &Path) {
    let install = install(directory);
    fs::create_dir_all(&install).unwrap();
    fs::write(install.join("Game.exe"), "sealed").unwrap();
    fs::write(
        install.join("MicrosoftGame.config"),
        r#"<Game configVersion="1"><ExecutableList>
            <Executable Name="Game.exe" Id="Game" TargetDeviceFamily="PC"/>
        </ExecutableList><MSAAppId>000000004C12AE6F</MSAAppId></Game>"#,
    )
    .unwrap();
    let receipt = xbox_kit::client::Installation {
        product_id: PRODUCT.into(),
        xuid: ACCOUNT.into(),
        directory: install.to_string_lossy().into_owned(),
        platform: Platform::Windows,
        total_bytes: 6,
        content_id: "7a7853f9-b5fa-42f3-b02e-d57beacf4293".into(),
        version_id: "build-1".into(),
        version: "1.0.0.0".into(),
    };
    fs::write(
        install.join(obelisk_core::install::RECEIPT_FILE),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
}

/// A Voile runtime of Rosetta's Wine in the test directory: a program where
/// Wine is, and the Xbox runtime among its libraries when `xbox`.
fn runtime(directory: &Path, xbox: bool) -> crate::wine::Config {
    use std::os::unix::fs::PermissionsExt;
    let config = crate::wine::tests::config(directory);
    let wine = config.runtime.join("bin/wine");
    fs::create_dir_all(wine.parent().unwrap()).unwrap();
    fs::write(&wine, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&wine, fs::Permissions::from_mode(0o700)).unwrap();
    let libraries = config.runtime.join("lib/wine/x86_64-windows");
    fs::create_dir_all(&libraries).unwrap();
    if xbox {
        fs::write(libraries.join(RUNTIME), "").unwrap();
    }
    fs::create_dir_all(&config.prefix).unwrap();
    config
}

/// The request of a launch of the installation in `directory`, in `wine`.
fn request(
    directory: &Path,
    sessions: &Path,
    id: &str,
    wine: crate::wine::Config,
) -> Request<Xbox> {
    Request {
        config: Configuration {
            home: directory.into(),
            install: install(directory),
            session_directory: sessions.into(),
            // The Rosetta helper app sits beside `SteamNative`, in the test directory.
            helper: directory.join("SteamNative/obelisk-steam-host"),
            product_id: PRODUCT.into(),
            platform: Platform::Windows,
            title: "No Man's Sky".into(),
            prefix: Some(wine.prefix.clone()),
        },
        id: id.into(),
        account_id: ACCOUNT.into(),
        credential: Credential {
            record: RECORD.into(),
        },
        environment: crate::native::environment(directory),
        wine: Some(wine),
        status: OnlineStatus::default(),
    }
}

impl Harness for XboxHarness {
    type P = Xbox;
    const NAME: &'static str = "xbox";
    fn account() -> String {
        ACCOUNT.into()
    }
    fn other_account() -> String {
        unimplemented!("only the lifecycle scenarios ask for another account")
    }
    fn handoff(
        directory: &Path,
        sessions: &Path,
        id: &str,
        pipe: &mut std::os::unix::net::UnixStream,
    ) -> std::result::Result<(), Core> {
        let script: Script =
            serde_json::from_slice(&fs::read(directory.join("script.json")).unwrap()).unwrap();
        installed(directory);
        let request = request(directory, sessions, id, runtime(directory, true));
        write_helper(&request.config.helper, directory, &script);
        storage::send_request(pipe, &request)
    }
    fn serve(
        input: std::io::StdinLock<'static>,
        output: std::io::StderrLock<'static>,
    ) -> std::result::Result<(), String> {
        lifecycle::serve::<Launch<FakeXbox>>(input, output, inspect)
            .map_err(|error| format!("{error:?}"))
    }
    fn previous_build_record(
        _: &str,
        _: &crate::supervisor::Identity,
        _: &Path,
    ) -> serde_json::Value {
        unimplemented!("only the lifecycle scenarios read a previous build's record")
    }
}

/// The Store, which grants the script's licence or refuses it, and a
/// runtime's host that answers nothing.
struct FakeXbox;

/// A host's socket, which goes with it as the real one's does.
struct FakeHost {
    _listener: std::os::unix::net::UnixListener,
    socket: PathBuf,
}

impl Drop for FakeHost {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket);
    }
}

impl Services for FakeXbox {
    type Host = FakeHost;

    fn sign_in(record: &str) -> Result<Self> {
        assert_eq!(record, RECORD);
        Ok(Self)
    }
    async fn unseal(&self, install: &Path, folder: &Path) -> Result<()> {
        let (directory, script) = fixture_directory();
        record(&directory, "unseal");
        assert_eq!(install, self::install(&directory));
        if script.refused {
            return Err(Error::Xbox(xbox_kit::XboxError::NotEntitled));
        }
        fs::write(folder.join("Game.exe"), crate::wine::tests::pe())?;
        Ok(())
    }
    fn host(&self, socket: &Path) -> Result<FakeHost> {
        record(&fixture_directory().0, "host");
        Ok(FakeHost {
            _listener: std::os::unix::net::UnixListener::bind(socket)?,
            socket: socket.to_owned(),
        })
    }
    /// Rosetta is installed: its Wine runs every Xbox game here.
    fn rosetta(_: &Path) -> std::result::Result<bool, Core> {
        Ok(true)
    }
}

/// What a game writes of what its launch shares with it, in its folder: the
/// three variables, whether a host is at its socket and whether its program
/// reads there as a file.
const REPORT: &str = r#"printf '%s' "$WINE_OBELISK_SEALED" > sealed
printf '%s' "$WINE_OBELISK_UNSEALED" > unsealed
printf '%s' "$WINE_OBELISK_XBOX_SOCKET" > socket
[ -S "$WINE_OBELISK_XBOX_SOCKET" ] && printf yes > host
[ -f "$WINE_OBELISK_UNSEALED/Game.exe" ] && printf yes > opened
exit 5
"#;

#[test]
fn an_xbox_game_starts_with_its_opened_program_and_its_runtime_s_host_which_go_once_it_exits() {
    let run = launch::<XboxHarness>(script(REPORT));

    let finished = run.until(Record::finished);

    assert_eq!(finished.phase, Phase::Finished);
    assert_eq!(finished.exit_code, Some(5));
    assert!(finished.failure_reason().is_none());
    assert_eq!(finished.account_id, ACCOUNT);
    assert_eq!(finished.store.product_id, PRODUCT);
    assert_eq!(finished.cloud.phase, crate::cloud::Phase::Unsupported);
    // The game ran in its installation's folder, where it wrote its report.
    let install = install(&run.directory);
    let told = |name: &str| fs::read_to_string(install.join(name)).unwrap_or_default();
    assert_eq!(told("sealed"), install.to_string_lossy());
    assert_eq!(
        told("host"),
        "yes",
        "the runtime's host answers while the game runs"
    );
    assert_eq!(
        told("opened"),
        "yes",
        "the game's program is opened beside it"
    );
    let unsealed = PathBuf::from(told("unsealed"));
    let folder = unsealed.parent().unwrap().to_owned();
    assert_eq!(PathBuf::from(told("socket")), folder.join(HOST));
    assert!(
        folder
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with(FOLDER))
    );
    // The installation still holds the program sealed.
    assert_eq!(fs::read(install.join("Game.exe")).unwrap(), b"sealed");
    // Once the supervisor is gone, so is everything it opened.
    run.wait_for("exit-code");
    assert_eq!(
        fs::read_to_string(run.directory.join("exit-code")).unwrap(),
        "0"
    );
    assert!(
        !folder.exists(),
        "the opened program outlived its Game session"
    );
    let events = fs::read_to_string(run.directory.join("events")).unwrap();
    assert_eq!(events.lines().collect::<Vec<_>>(), ["host", "unseal"]);
}

#[test]
fn a_game_the_store_grants_no_licence_of_never_starts_and_its_session_says_so() {
    let run = launch::<XboxHarness>(Script {
        refused: true,
        ..script(QUICK)
    });

    let failed = run.until(Record::finished);

    assert_eq!(failed.phase, Phase::Failed);
    assert_eq!(failed.error.as_deref(), Some("backend.xbox.not_entitled"));
    assert_eq!(
        failed.failure_reason(),
        Some(crate::supervisor::FailureReason::Failed)
    );
    assert!(!run.directory.join("ran").exists());
    assert!(!install(&run.directory).join("ran").exists());
    assert_eq!(failed.cloud.phase, crate::cloud::Phase::Unsupported);
}

#[test]
fn a_voile_release_without_the_xbox_runtime_is_refused_before_anything_is_asked() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let launch = |xbox: bool| Launch::<FakeXbox> {
        request: request(root, &root.join("sessions"), "id", runtime(root, xbox)),
        player: None,
        shared: None,
    };
    assert!(matches!(
        launch(false).check_runtime(),
        Err(Error::VoileOutdated)
    ));
    launch(true).check_runtime().unwrap();
}

/// Dates `path` as old as what a killed launch left.
fn age(path: &Path) {
    let made = SystemTime::now() - 2 * SETTLED;
    fs::File::open(path).unwrap().set_modified(made).unwrap();
}

#[test]
fn the_folders_earlier_launches_left_go_and_nothing_else_does() {
    let temporary = tempfile::tempdir().unwrap();
    let folder = |name: &str| {
        let folder = temporary.path().join(name);
        fs::create_dir(&folder).unwrap();
        folder
    };
    let left = folder("obelisk-xbox-Ab12Cd");
    fs::create_dir_all(left.join(PROGRAMS).join("Binaries")).unwrap();
    fs::write(left.join(PROGRAMS).join("Binaries/Game.exe"), "MZ").unwrap();
    // A socket nobody answers at is what a killed launch left too.
    let dead = folder("obelisk-xbox-Ij56Kl");
    drop(std::os::unix::net::UnixListener::bind(dead.join(HOST)).unwrap());
    // A folder whose host answers is a running game's.
    let running = folder("obelisk-xbox-Ef34Gh");
    let _host = std::os::unix::net::UnixListener::bind(running.join(HOST)).unwrap();
    // Another program's folder, and a file named as a launch's folder is.
    let other = folder("obelisk-engine-42");
    let file = temporary.path().join("obelisk-xbox-notes");
    fs::write(&file, "").unwrap();
    for old in [&left, &dead, &running, &other, &file] {
        age(old);
    }
    // A folder just made is a launch that may not have bound its host yet.
    let starting = folder("obelisk-xbox-Mn78Op");

    sweep(temporary.path());

    assert!(!left.exists());
    assert!(!dead.exists());
    assert!(running.is_dir());
    assert!(starting.is_dir());
    assert!(other.is_dir());
    assert!(file.is_file());
    // A folder that cannot be listed is left alone.
    sweep(&temporary.path().join("missing"));
}
