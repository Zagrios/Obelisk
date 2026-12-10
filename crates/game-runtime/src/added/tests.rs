//! The Added programs through their interface, on a library in a temporary
//! folder, with programs the tests write as Windows programs and packages.
use super::*;
use crate::{
    installations::tests::eventually,
    msi::tests::Fixture as Package,
    pe::tests::{Fixture, I386},
    runtimes::{Runtimes, tests::FakeRuntimes},
    supervisor::rosetta::Gate,
};
use std::fs;
use tempfile::TempDir;

/// A library, the Added programs it holds, and a folder of programs on the
/// Mac's disk.
struct Library {
    _root: TempDir,
    locations: Locations,
    programs: Programs,
    disk: PathBuf,
}

impl Library {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let root_path = root.path().canonicalize().unwrap();
        let locations = Locations::new(
            &root_path.join("library"),
            &root_path.join("Obelisk.app"),
            &root_path.join("home"),
        );
        let disk = root_path.join("disk");
        fs::create_dir_all(&disk).unwrap();
        let programs = open(&locations).await;
        Self {
            _root: root,
            locations,
            programs,
            disk,
        }
    }

    /// The Added programs as an Obelisk that starts again finds them.
    async fn reopened(&self) -> Programs {
        open(&self.locations).await
    }

    /// Writes `fixture` as the program `name` in `folder` on the disk.
    fn program(&self, folder: &str, name: &str, fixture: &Fixture<'_>) -> PathBuf {
        let path = self.disk.join(folder).join(name);
        write(&path, &fixture.bytes());
        path
    }

    /// Writes `fixture` as the Windows Installer package `name` in `folder`
    /// on the disk.
    fn package(&self, folder: &str, name: &str, fixture: &Package<'_>) -> PathBuf {
        let path = self.disk.join(folder).join(name);
        write(&path, &fixture.bytes());
        path
    }

    fn only(&self) -> Program {
        let state = self.programs.state();
        assert_eq!(state.programs.len(), 1, "{state:?}");
        state.programs[0].clone()
    }

    /// The Rosetta prefix of program `id`, with its C: drive as Wine lays
    /// it.
    fn prefix(&self, id: &Id) -> PathBuf {
        let prefix = rosetta_prefix(&self.locations, id).unwrap();
        fs::create_dir_all(prefix.join("drive_c")).unwrap();
        fs::create_dir_all(prefix.join("dosdevices")).unwrap();
        std::os::unix::fs::symlink("../drive_c", prefix.join("dosdevices/c:")).unwrap();
        prefix
    }
}

async fn open(locations: &Locations) -> Programs {
    let sessions = Arc::new(Sessions::with(
        Box::new(|| Ok(None)),
        Runtimes::from_source(FakeRuntimes::new(&[], |_| {})),
        Gate::installed(),
    ));
    eventually(|| !sessions.state().recovering).await;
    Programs::open(locations, sessions)
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// An x86-64 program with an icon.
fn with_icon() -> Fixture<'static> {
    Fixture {
        icons: &[(32, b"small"), (0, b"large")],
        ..Fixture::default()
    }
}

/// A Windows shortcut to the program at the Windows path `target`, started
/// with `arguments`, as an installer leaves one.
fn shortcut(target: &str, arguments: &str) -> Vec<u8> {
    let mut info = vec![0u8; 0x1c];
    let base = info.len() as u32;
    info.extend(target.bytes());
    info.push(0);
    let suffix = info.len() as u32;
    info.push(0);
    let size = info.len() as u32;
    for (at, value) in [(0, size), (4, 0x1c), (8, 1), (0x10, base), (0x18, suffix)] {
        info[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
    }
    let mut bytes = vec![0u8; 0x4c];
    bytes[..4].copy_from_slice(&0x4cu32.to_le_bytes());
    bytes[4..20].copy_from_slice(&shortcuts::CLASS);
    bytes[0x14..0x18].copy_from_slice(&(0x2u32 | 0x20 | 0x80).to_le_bytes());
    bytes.extend(info);
    let units: Vec<u16> = arguments.encode_utf16().collect();
    bytes.extend((units.len() as u16).to_le_bytes());
    bytes.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    bytes
}

#[test]
fn an_id_is_a_uuid_so_it_names_no_folder_outside_its_own() {
    assert!("../../Prefixes".parse::<Id>().is_err());
    assert!("".parse::<Id>().is_err());
    let id = Id::new();
    let parsed: Id = id.as_str().parse().unwrap();
    assert_eq!(parsed, id);
    assert_eq!(id.install_name(), format!("added-{id}"));
}

#[tokio::test]
async fn a_windows_program_for_arm_is_refused_as_it_is_picked() {
    let library = Library::new().await;
    let arm = library.program(
        "Arm",
        "arm.exe",
        &Fixture {
            machine: 0xaa64,
            ..Fixture::default()
        },
    );
    let arm64ec = library.program(
        "Arm",
        "arm64ec.exe",
        &Fixture {
            hybrid: true,
            ..Fixture::default()
        },
    );
    let text = library.disk.join("notes.exe");
    fs::write(&text, "not a program").unwrap();

    for (path, refused) in [(&arm, "Arm"), (&arm64ec, "Arm"), (&text, "NotAProgram")] {
        let error = library
            .programs
            .add(path, "", Role::Program)
            .expect_err("refused");
        assert_eq!(format!("{error:?}"), refused, "{path:?}");
    }
    assert!(library.programs.state().programs.is_empty());
}

#[tokio::test]
async fn a_picked_program_is_named_by_its_product_and_an_installer_by_its_file() {
    let library = Library::new().await;
    let x86 = library.program(
        "osu!",
        "osu!install.exe",
        &Fixture {
            machine: I386,
            description: Some("osu! installer"),
            ..Fixture::default()
        },
    );
    let bare = library.program("Bare", "Bare Game.exe", &Fixture::default());

    let picked = pick(&x86).unwrap();
    assert_eq!(picked.title, "A product");
    assert_eq!(picked.form, Form::Program { installer: true });
    let picked = pick(&bare).unwrap();
    assert_eq!(picked.title, "Bare Game");
    assert_eq!(picked.form, Form::Program { installer: false });
}

#[tokio::test]
async fn a_windows_installer_package_is_an_installer_named_by_its_product() {
    let library = Library::new().await;
    let package = library.package("Downloads", "7z2409-x64.msi", &Package::of("7-Zip 24.09"));

    let picked = pick(&package).unwrap();
    assert_eq!(picked.title, "7-Zip 24.09");
    assert_eq!(picked.form, Form::Package);

    let id = library.programs.add(&package, "", Role::Program).unwrap();
    let program = library.only();
    assert_eq!(program.title, "7-Zip 24.09");
    assert_eq!(
        program.start,
        Start::Installer {
            installer: package.clone(),
            found: Vec::new(),
        },
        "a package installs, whatever the role"
    );
    assert_eq!(program.start.engine(), Some(wine::Engine::Rosetta));
    let target = Target::of(program, &library.locations).unwrap();
    assert_eq!(target.executable, package);
    let error = library
        .programs
        .choose(&id, &package, Vec::new())
        .expect_err("a package is no program to start");
    assert_eq!(format!("{error:?}"), "NotAProgram");
}

#[tokio::test]
async fn a_package_for_arm_or_for_itanium_is_refused_as_it_is_picked() {
    let library = Library::new().await;
    let arm = library.package(
        "Arm",
        "arm.msi",
        &Package {
            template: "Arm64;1033",
            ..Package::of("Game")
        },
    );
    let itanium = library.package(
        "Itanium",
        "ia64.msi",
        &Package {
            template: "Intel64;1033",
            ..Package::of("Game")
        },
    );

    for (path, refused) in [(&arm, "Arm"), (&itanium, "NotAProgram")] {
        let error = library
            .programs
            .add(path, "", Role::Installer)
            .expect_err("refused");
        assert_eq!(format!("{error:?}"), refused, "{path:?}");
    }
    assert!(library.programs.state().programs.is_empty());
}

#[tokio::test]
async fn an_added_program_keeps_its_name_its_icon_and_its_artwork_across_starts() {
    let library = Library::new().await;
    let path = library.program("Game", "game.exe", &with_icon());
    let id = library.programs.add(&path, "  ", Role::Program).unwrap();
    library.programs.rename(&id, "My game").unwrap();
    let cover = library.disk.join("cover.PNG");
    fs::write(&cover, "a cover").unwrap();
    library
        .programs
        .set_artwork(&id, Chosen::Cover, Some(&cover))
        .unwrap();

    let reopened = library.reopened().await.state();
    assert_eq!(reopened.programs, library.programs.state().programs);
    let program = library.only();
    assert_eq!(program.title, "My game");
    assert_eq!(program.start, Start::Windows { program: path });
    let added = &library.locations.added;
    let icon = program.artwork_path(added, program.artwork.icon.as_deref());
    let icon = fs::read(icon.unwrap()).unwrap();
    assert_eq!(&icon[icon.len() - 5..], b"large");
    let cover = program.artwork_path(added, program.artwork.cover.as_deref());
    assert_eq!(fs::read(cover.unwrap()).unwrap(), b"a cover");
}

#[tokio::test]
async fn a_chosen_artwork_replaces_the_last_one_and_must_be_an_image() {
    let library = Library::new().await;
    let path = library.program("Game", "game.exe", &Fixture::default());
    let id = library.programs.add(&path, "Game", Role::Program).unwrap();
    let (first, second) = (library.disk.join("first.jpg"), library.disk.join("b.png"));
    fs::write(&first, "first").unwrap();
    fs::write(&second, "second").unwrap();
    let programs = &library.programs;

    programs
        .set_artwork(&id, Chosen::Hero, Some(&first))
        .unwrap();
    let replaced = library.only().artwork.hero.unwrap();
    programs
        .set_artwork(&id, Chosen::Hero, Some(&second))
        .unwrap();
    let folder = library.only().folder(&library.locations.added);
    assert!(!folder.join(&replaced).exists());
    assert!(library.only().artwork.hero.unwrap().ends_with(".png"));
    let text = library.disk.join("notes.txt");
    fs::write(&text, "text").unwrap();
    assert!(matches!(
        programs.set_artwork(&id, Chosen::Hero, Some(&text)),
        Err(Error::NotAnImage)
    ));
    programs.set_artwork(&id, Chosen::Hero, None).unwrap();
    assert_eq!(library.only().artwork.hero, None);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

#[tokio::test]
async fn an_unreadable_catalog_is_never_written_over() {
    let library = Library::new().await;
    let file = library.locations.added.join("programs.json");
    write(&file, b"{ not json");
    let programs = library.reopened().await;
    let path = library.program("Game", "game.exe", &Fixture::default());

    assert!(programs.state().unreadable);
    assert!(matches!(
        programs.add(&path, "Game", Role::Program),
        Err(Error::Storage)
    ));
    assert_eq!(fs::read(&file).unwrap(), b"{ not json");
}

#[tokio::test]
async fn two_programs_in_one_folder_keep_their_own_prefix_and_launch_settings() {
    let library = Library::new().await;
    let game = library.program("Games", "game.exe", &Fixture::default());
    let editor = library.program("Games", "editor.exe", &Fixture::default());
    let programs = &library.programs;
    let game = programs.add(&game, "Game", Role::Program).unwrap();
    let editor = programs.add(&editor, "Editor", Role::Program).unwrap();
    let choices = launch_settings::Choices {
        arguments: Some("-windowed".into()),
        ..launch_settings::Choices::default()
    };

    programs.choose_launch_settings(&game, choices).unwrap();

    let arguments = |id: &Id| {
        let view = programs.launch_settings(id).unwrap().unwrap();
        view.choices.arguments
    };
    assert_eq!(arguments(&game).as_deref(), Some("-windowed"));
    assert_eq!(arguments(&editor), None);
    let program = programs.state().programs[0].clone();
    let installation = Target::of(program, &library.locations)
        .unwrap()
        .installation(&library.locations)
        .unwrap();
    let prefixes = &library.locations.wine_prefixes;
    assert_eq!(installation.prefix(), prefixes.join(game.install_name()));
}

#[tokio::test]
async fn an_installer_and_what_it_installs_run_on_rosetta_whatever_is_chosen() {
    let library = Library::new().await;
    let installer = library.program("Downloads", "setup.exe", &Fixture::default());
    let id = library
        .programs
        .add(&installer, "Game", Role::Installer)
        .unwrap();
    let linux = launch_settings::Choices {
        engine: Some(wine::Engine::Linux),
        ..launch_settings::Choices::default()
    };

    let view = library.programs.choose_launch_settings(&id, linux).unwrap();

    assert_eq!(view.unwrap().settings.engine, wine::Engine::Rosetta);
    assert_eq!(library.only().start.engine(), Some(wine::Engine::Rosetta));
}

#[tokio::test]
async fn an_installers_run_ends_with_the_program_its_shortcut_starts() {
    let library = Library::new().await;
    let installer = library.program("Downloads", "setup.exe", &Fixture::default());
    let id = library
        .programs
        .add(&installer, "Game", Role::Installer)
        .unwrap();
    let prefix = library.prefix(&id);
    let installed = prefix.join("drive_c/Program Files/Game");
    write(&installed.join("game.exe"), &with_icon().bytes());
    write(&installed.join("unins000.exe"), &Fixture::default().bytes());
    let menu = prefix.join("drive_c/ProgramData/Microsoft/Windows/Start Menu/Programs/Game");
    let game = shortcut(r"C:\Program Files\Game\game.exe", r#"-skip "the intro""#);
    write(&menu.join("Game.lnk"), &game);
    let uninstall = shortcut(r"C:\Program Files\Game\unins000.exe", "");
    write(&menu.join("Uninstall Game.lnk"), &uninstall);

    library.programs.shared.ended(
        id.as_str(),
        Ran {
            seconds: 30,
            started_at: Some(7),
        },
    );

    let program = library.only();
    assert_eq!(
        program.start,
        Start::Installed {
            program: "drive_c/Program Files/Game/game.exe".into(),
            arguments: vec!["-skip".into(), "the intro".into()],
        }
    );
    assert_eq!((program.playtime, program.last_played), (0, None));
    assert!(program.artwork.icon.is_some());
    let target = Target::of(program, &library.locations).unwrap();
    assert_eq!(target.executable, installed.join("game.exe"));
}

#[tokio::test]
async fn an_installer_that_leaves_several_programs_lets_the_player_pick_one() {
    let library = Library::new().await;
    let installer = library.program("Downloads", "setup.exe", &Fixture::default());
    let id = library
        .programs
        .add(&installer, "Game", Role::Installer)
        .unwrap();
    let prefix = library.prefix(&id);
    let installed = prefix.join("drive_c/Game");
    for program in ["game.exe", "editor.exe"] {
        write(&installed.join(program), &Fixture::default().bytes());
    }
    let menu = wine::profile(&prefix).join("Desktop");
    write(&menu.join("Game.lnk"), &shortcut(r"C:\Game\game.exe", ""));
    write(
        &menu.join("Editor.lnk"),
        &shortcut(r"C:\Game\editor.exe", ""),
    );
    let ran = Ran {
        seconds: 0,
        started_at: None,
    };

    library.programs.shared.ended(id.as_str(), ran);

    let Start::Installer { found, .. } = library.only().start else {
        panic!("still an installer: {:?}", library.only().start);
    };
    let names: Vec<_> = found.iter().map(|found| found.name.as_str()).collect();
    assert_eq!(names, ["Editor", "Game"]);
    library
        .programs
        .choose(&id, &prefix.join(&found[1].program), Vec::new())
        .unwrap();
    assert_eq!(
        library.only().start,
        Start::Installed {
            program: "drive_c/Game/game.exe".into(),
            arguments: Vec::new(),
        }
    );
}

#[tokio::test]
async fn each_session_that_ended_adds_its_playtime() {
    let library = Library::new().await;
    let path = library.program("Game", "game.exe", &Fixture::default());
    let id = library.programs.add(&path, "Game", Role::Program).unwrap();

    for started_at in [Some(100), Some(500)] {
        let ran = Ran {
            seconds: 60,
            started_at,
        };
        library.programs.shared.ended(id.as_str(), ran);
    }

    let program = library.only();
    assert_eq!((program.playtime, program.last_played), (120, Some(500)));
}

#[tokio::test]
async fn a_program_no_longer_where_it_was_added_says_so_as_it_launches() {
    let library = Library::new().await;
    let path = library.program("Game", "game.exe", &Fixture::default());
    let id = library.programs.add(&path, "Game", Role::Program).unwrap();
    fs::remove_file(&path).unwrap();

    library.programs.launch(&id);

    eventually(|| library.programs.state().report.is_some()).await;
    let state = library.programs.state();
    let report = state.report.unwrap();
    assert_eq!(
        (report.program, report.error.as_str()),
        (id.clone(), "backend.added.moved")
    );
    assert_eq!(state.launching, None);

    library.programs.launch(&id);

    eventually(|| {
        library
            .programs
            .state()
            .report
            .is_some_and(|again| again.number > report.number)
    })
    .await;
}

#[tokio::test]
async fn removing_a_program_deletes_what_obelisk_made_for_it_but_not_its_files() {
    let library = Library::new().await;
    let path = library.program("Game", "game.exe", &with_icon());
    let id = library.programs.add(&path, "Game", Role::Program).unwrap();
    let prefix = library.prefix(&id);
    let choices = launch_settings::Choices {
        arguments: Some("-windowed".into()),
        ..launch_settings::Choices::default()
    };
    library
        .programs
        .choose_launch_settings(&id, choices)
        .unwrap();
    let folder = library.only().folder(&library.locations.added);
    assert!(folder.is_dir());

    library.programs.remove(&id).await.unwrap();

    assert!(library.programs.state().programs.is_empty());
    assert!(!prefix.exists());
    assert!(!folder.exists());
    assert!(path.is_file());
    let added = library.programs.add(&path, "Game", Role::Program).unwrap();
    let view = library.programs.launch_settings(&added).unwrap().unwrap();
    assert_eq!(view.choices.arguments, None);
    assert!(matches!(
        library.programs.remove(&id).await,
        Err(Error::Missing)
    ));
}

#[tokio::test]
async fn a_mac_application_needs_an_arm64_slice() {
    let library = Library::new().await;
    let fake = library.disk.join("Fake.app");
    fs::create_dir_all(fake.join("Contents/MacOS")).unwrap();

    assert!(matches!(
        library.programs.add(&fake, "Fake", Role::Program),
        Err(Error::NotAProgram)
    ));
    assert!(library.programs.state().programs.is_empty());
}

#[test]
fn a_shortcut_names_its_program_by_a_drive_inside_the_prefix() {
    let prefix = Path::new("/prefix");
    let link = shortcuts::read(&shortcut(r"D:\Games\x.exe", "-a")).unwrap();

    assert_eq!(link.target.as_deref(), Some(r"D:\Games\x.exe"));
    assert_eq!(link.arguments, "-a");
    assert_eq!(
        shortcuts::mac_path(prefix, r"C:\Program Files\a.exe"),
        Some(prefix.join("dosdevices/c:/Program Files/a.exe"))
    );
    for outside in [
        r"C:\..\..\etc\passwd",
        r"C:\a/../b",
        r"\\server\share",
        "CD:\\a",
    ] {
        assert_eq!(shortcuts::mac_path(prefix, outside), None, "{outside}");
    }
    let whole = shortcut(r"C:\a.exe", "");
    assert_eq!(shortcuts::read(&whole[..0x50]), None);
}
