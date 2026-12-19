use super::*;
use crate::installations::Receipt;
use crate::wine::tests::{
    backends_runtime, config, engine_runtime, installation, locations, pe, record_calls, target,
};
use std::path::PathBuf;

/// The receipt of Steam's `app_id`, named `name`, as a Windows build in
/// `install`.
fn receipt(install: &Path, app_id: u32, name: &str) -> Receipt<crate::steam::Steam> {
    Receipt {
        product: crate::steam::Product {
            app_id,
            language: "english".into(),
        },
        name: name.into(),
        directory: install.to_string_lossy().into_owned(),
        platform: obelisk_core::Platform::Windows,
        total_bytes: 1,
        needs_verification: false,
        version: Default::default(),
    }
}

/// A game installed in `install`, without a store title.
fn game(install: &Path) -> wine::Game<'_> {
    wine::Game { install, title: "" }
}

/// A Windows game in `root/game` whose Steam API sits beside Unity's plugins.
fn steam_game(root: &Path) -> PathBuf {
    let install = root.join("game");
    fs::create_dir_all(install.join("Game_Data/Plugins/x86_64")).unwrap();
    fs::write(install.join("Game.exe"), pe()).unwrap();
    fs::write(
        install.join("Game_Data/Plugins/x86_64/steam_api64.dll"),
        pe(),
    )
    .unwrap();
    install
}

#[test]
fn a_windows_game_starts_behind_steam_exe_even_without_the_steam_api() {
    let (_directory, root) = installation();
    let install = root.join("game");
    fs::create_dir_all(&install).unwrap();
    fs::write(install.join("Game.exe"), pe()).unwrap();

    let target = super::target(
        &config(&root),
        &game(&install),
        &target(&install.join("Game.exe"), &["-screen-fullscreen", "0"]),
        &root,
    )
    .unwrap();

    assert_eq!(
        target.arguments,
        [
            HELPER,
            &install.join("Game.exe").to_string_lossy(),
            "-screen-fullscreen",
            "0",
        ]
    );
}

fn process_support(config: &wine::Config) {
    let support = config
        .runtime
        .join("lib/obelisk/process-v1/EpicGamesLauncher.exe");
    fs::create_dir_all(support.parent().unwrap()).unwrap();
    fs::write(support, pe()).unwrap();
}

fn steam_config(root: &Path, install: &Path, app_id: u32) -> wine::Config {
    let mut config = config(root);
    backends_runtime(&config);
    config.settings = crate::launch_settings::of(
        &locations(root).library,
        crate::profile::Game::Steam { app_id },
        wine::Install::new(install),
        None,
        None,
    )
    .settings;
    config
}

#[test]
fn gta_iv_keeps_the_steam_command_and_changes_only_the_rockstar_helpers() -> Result<(), Error> {
    let (_directory, root) = installation();
    let install = steam_game(&root);
    let program = install.join("PlayGTAIV.exe");
    fs::write(&program, pe())?;
    let config = steam_config(&root, &install, 12210);
    process_support(&config);
    let launch = super::target(
        &config,
        &game(&install),
        &target(&program, &["-test"]),
        &root,
    )?;

    assert_eq!(
        launch.arguments,
        [HELPER, &program.to_string_lossy(), "-test"]
    );
    let rules = launch
        .environment
        .get("WINE_OBELISK_PROCESSES")
        .expect("GTA IV requires Rockstar process rules");
    assert!(
        rules
            .lines()
            .any(|row| row == "\\Rockstar Games\\Launcher\\Launcher.exe\twined3d\t"),
        "{rules}"
    );
    assert!(
        rules.lines().any(|row| row
            .starts_with("\\Rockstar Games\\Social Club\\SocialClubHelper.exe\t\t")
            && row.contains("--disable-gpu-compositing")),
        "{rules}"
    );
    assert_eq!(
        rules.lines().count(),
        2,
        "unexpected game override in {rules}"
    );
    Ok(())
}

#[test]
fn gta_v_enhanced_keeps_steam_exe_and_applies_the_rockstar_rules() {
    let (_directory, root) = installation();
    let install = root.join("Grand Theft Auto V Enhanced");
    fs::create_dir_all(install.join("D3D12-REDIST")).unwrap();
    let program = install.join("PlayGTAV.exe");
    let image = install.join("GTA5_Enhanced.exe");
    for file in [
        &program,
        &image,
        &install.join("D3D12-REDIST/D3D12Core.dll"),
    ] {
        fs::write(file, pe()).unwrap();
    }
    let config = steam_config(&root, &install, 3240220);
    process_support(&config);
    let launch = super::target(
        &config,
        &game(&install),
        &target(&program, &["-test"]),
        &root,
    )
    .unwrap();

    assert_eq!(
        launch.arguments,
        [HELPER, &program.to_string_lossy(), "-test"]
    );
    assert_eq!(
        launch.environment["WINE_OBELISK_AGILITY"],
        wine::windows_path(&image)
    );
    let rules = &launch.environment["WINE_OBELISK_PROCESSES"];
    assert!(rules.contains("\\Rockstar Games\\Launcher\\Launcher.exe\twined3d\t"));
    assert!(rules.contains("\\PlayGTAV.exe\t\t-nobattleye"));
    assert!(
        !launch
            .environment
            .keys()
            .any(|key| key.starts_with("WINE_OBELISK_EPIC_"))
    );
}

#[test]
fn red_dead_keeps_the_steam_launch_intact_even_on_a_runtime_without_process_rules() {
    let (_directory, root) = installation();
    let install = steam_game(&root);
    let program = install.join("PlayRDR2.exe");
    fs::write(&program, pe()).unwrap();
    let config = steam_config(&root, &install, 1174180);
    let start = || {
        super::target(
            &config,
            &game(&install),
            &target(&program, &["-test"]),
            &root,
        )
        .unwrap()
    };
    let previous = start();
    assert!(!previous.environment.contains_key("WINE_OBELISK_PROCESSES"));
    process_support(&config);
    let launched = start();
    assert_eq!(launched.arguments, previous.arguments);
    assert_eq!(
        launched.arguments,
        [HELPER, &program.to_string_lossy(), "-test"]
    );
    assert!(!launched.environment.contains_key("WINE_OBELISK_AGILITY"));
    let rules = &launched.environment["WINE_OBELISK_PROCESSES"];
    assert!(rules.contains("\\RDR2.exe\t\t-sgadriver=d3d12"));
    assert!(!rules.contains("GTAV") && !rules.contains("battleye"));
}

#[test]
fn a_steam_installation_lists_the_steps_of_its_install_scripts() {
    let (_directory, root) = installation();
    let install = root.join("game");
    let redist = install.join("_CommonRedist/vcredist/2022");
    fs::create_dir_all(&redist).unwrap();
    fs::create_dir_all(install.join(".obelisk-content")).unwrap();
    fs::write(
        install.join(steam_kit::install_script::LIST),
        "_CommonRedist/missing/installscript.vdf\n_CommonRedist/vcredist/2022/installscript.vdf",
    )
    .unwrap();
    fs::write(
        redist.join("installscript.vdf"),
        r#""installscript" { "Run Process" { "x64 14.51" {
            "HasRunKey" "HKEY_LOCAL_MACHINE\\Software\\Valve\\Steam\\Apps\\CommonRedist\\vcredist\\2022"
            "process 1" "%INSTALLDIR%\\_CommonRedist\\vcredist\\2022\\VC_redist.x64.exe"
            "command 1" "/q /norestart"
        } } }"#,
    )
    .unwrap();

    use wine::Storefront;
    assert_eq!(
        Prefix { install: &install }.prerequisites().unwrap(),
        [wine::Prerequisite {
            id:
                r"HKEY_LOCAL_MACHINE\Software\Valve\Steam\Apps\CommonRedist\vcredist\2022\x64 14.51"
                    .into(),
            programs: vec![(redist.join("VC_redist.x64.exe"), "/q /norestart".into())],
        }]
    );
    assert_eq!(Prefix { install: &root }.prerequisites().unwrap(), []);
}

#[test]
fn a_tropico_script_runs_once_only_when_the_installer_belongs_to_the_game() {
    use std::os::unix::fs::symlink;
    use wine::tests::calls;
    let (_directory, root) = installation();
    let locations = locations(&root);
    let runtime = locations.voile.join("current");
    record_calls(&runtime);
    fs::create_dir_all(runtime.join("steam")).unwrap();
    for name in CLIENTS {
        fs::write(runtime.join("steam").join(name), name).unwrap();
    }
    let install = steam_game(&root);
    let receipt = receipt(&install, 57690, "Tropico 4");
    let windows = receipt.windows(&locations).unwrap().unwrap();
    fs::create_dir_all(windows.prefix()).unwrap();
    fs::write(windows.prefix().join("system.reg"), "").unwrap();
    let ready = || {
        windows
            .ready(
                &locations,
                &target(&install.join("Game.exe"), &[]),
                &Prefix { install: &install },
            )
            .unwrap();
    };
    fs::create_dir_all(install.join(".obelisk-content")).unwrap();
    fs::write(
        install.join(steam_kit::install_script::LIST),
        "InstallScript.vdf",
    )
    .unwrap();
    fs::write(
        install.join("InstallScript.vdf"),
        r#""InstallScript" { "Run Process" { "DirectX" {
            "process 1" "%INSTALLDIR%\\DirectXRedist\\DXSETUP.exe"
            "command 1" "/silent"
        } } }"#,
    )
    .unwrap();
    let outside = root.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("DXSETUP.exe"), "program").unwrap();
    let redist = install.join("DirectXRedist");
    symlink(&outside, &redist).unwrap();
    let logs = windows.prefix().parent().unwrap();
    ready();
    assert!(calls(logs).is_empty());
    fs::remove_file(&redist).unwrap();
    fs::rename(&outside, &redist).unwrap();
    ready();
    ready();
    assert_eq!(
        calls(logs),
        [format!("{}/DXSETUP.exe /silent", redist.display())]
    );
}

#[test]
fn a_windows_launch_readies_the_installation_prefix_and_names_it_once() {
    let (_directory, root) = installation();
    let locations = locations(&root);
    let runtime = locations.voile.join("current");
    record_calls(&runtime);
    fs::create_dir_all(runtime.join("steam")).unwrap();
    for name in CLIENTS {
        fs::write(runtime.join("steam").join(name), name).unwrap();
    }
    let install = steam_game(&root.join("library/Games/Steam"));
    let install = install.parent().unwrap().join("steam-42-windows");
    fs::rename(root.join("library/Games/Steam/game"), &install).unwrap();

    let receipt = receipt(&install, 42, "Game");
    let request = crate::steam::prepare(
        &locations,
        &receipt,
        receipt.windows(&locations).unwrap().as_ref(),
        &target(&install.join("Game.exe"), &[]),
    )
    .unwrap();

    let prefix = root.join("library/Prefixes/steam-42-windows");
    let wine = request.config.wine.as_ref().unwrap();
    assert_eq!(wine.runtime, runtime);
    assert_eq!(wine.prefix, prefix);
    assert_eq!(
        request.cloud.as_ref().unwrap().prefix.as_ref(),
        Some(&prefix)
    );
    assert_eq!(request.target.arguments[0], HELPER);
    assert_eq!(request.config.steam_api, None);
    assert_eq!(
        fs::read(prefix.join("drive_c/Program Files (x86)/Steam/steamclient64.dll")).unwrap(),
        b"steamclient64.dll"
    );
}

#[test]
fn a_game_whose_profile_names_the_linux_engine_readies_the_engine_s_prefix_and_takes_its_store_title_in_the_dock()
 {
    let (_directory, root) = installation();
    let locations = locations(&root);
    let runtime = engine_runtime(&locations);
    fs::create_dir_all(runtime.join("steam")).unwrap();
    for name in CLIENTS {
        fs::write(runtime.join("steam").join(name), name).unwrap();
    }
    let games = root.join("library/Games/Steam");
    let install = steam_game(&games);
    let install = {
        let named = games.join("steam-1245620-windows");
        fs::rename(&install, &named).unwrap();
        named
    };
    // A prefix the engine already created.
    let prefix = root.join("library/Prefixes/steam-1245620-windows-linux/prefix");
    fs::create_dir_all(prefix.join("drive_c/windows/system32")).unwrap();
    fs::write(prefix.join("system.reg"), "registry").unwrap();

    let receipt = receipt(&install, 1245620, "ELDEN RING");
    let request = crate::steam::prepare(
        &locations,
        &receipt,
        receipt.windows(&locations).unwrap().as_ref(),
        &target(&install.join("Game.exe"), &[]),
    )
    .unwrap();

    let wine = request.config.wine.as_ref().unwrap();
    assert_eq!(wine.settings.engine, wine::Engine::Linux);
    assert_eq!(wine.settings.graphics, wine::Graphics::D3DMetal);
    assert_eq!(wine.runtime, runtime);
    assert_eq!(wine.prefix, prefix);
    assert_eq!(
        request.cloud.as_ref().unwrap().prefix.as_ref(),
        Some(&prefix)
    );
    assert_eq!(request.target.executable, Path::new("/bin/bash"));
    let separator = request
        .target
        .arguments
        .iter()
        .position(|argument| argument == "--")
        .unwrap();
    assert_eq!(
        request.target.arguments[separator + 1..],
        [HELPER, "/opt/game/Game.exe"]
    );
    assert_eq!(
        request.target.environment[crate::wine::linux_engine::APP_NAME],
        "ELDEN RING"
    );
    assert_eq!(
        fs::read(prefix.join("drive_c/Program Files (x86)/Steam/steamclient64.dll")).unwrap(),
        b"steamclient64.dll"
    );
    assert_eq!(
        fs::read_link(prefix.with_file_name(".steam").join("sdk64")).unwrap(),
        Path::new("/opt/steam/linux64")
    );
    // The Rosetta prefix is never made, and no prerequisite runs.
    assert!(!root.join("library/Prefixes/steam-1245620-windows").exists());
}

#[test]
fn a_windows_launch_waits_for_voile_and_a_mac_one_never_does() {
    let (_directory, root) = installation();
    let locations = locations(&root);
    let install = steam_game(&root);

    let receipt = receipt(&install, 42, "Game");
    assert!(matches!(
        crate::steam::prepare(
            &locations,
            &receipt,
            receipt.windows(&locations).unwrap().as_ref(),
            &target(&install.join("Game.exe"), &[])
        ),
        Err(crate::steam::Error::Launch(Error::WineUnavailable))
    ));
    assert!(!locations.wine_prefixes.exists());
}

#[test]
fn a_windows_game_saves_under_its_prefix_profile() {
    let (_directory, root) = installation();
    let cloud = crate::steam::cloud::Config {
        root: root.join("cloud"),
        home: root.join("home"),
        install: root.join("game"),
        app_id: 42,
        prefix: Some(root.join("prefix")),
    };

    assert_eq!(
        cloud.platform(),
        steam_kit::cloud::CloudPlatform::Windows {
            profile: root.join("prefix/drive_c/users/crossover"),
        }
    );
    assert_eq!(cloud.platform().mask(), 1);
}

#[test]
fn a_prefix_gets_fresh_steam_libraries_even_when_the_older_copies_are_read_only()
-> Result<(), Error> {
    use crate::wine::Storefront;
    use std::os::unix::fs::PermissionsExt;

    let (_directory, root) = installation();
    let config = config(&root);
    let prefix = Prefix { install: &root };
    let source = config.runtime.join("steam");
    let copies = config.prefix.join("drive_c/Program Files (x86)/Steam");
    fs::create_dir_all(&source)?;
    fs::create_dir_all(&copies)?;
    for name in CLIENTS {
        fs::write(source.join(name), name)?;
    }
    for mode in [0o400, 0o000] {
        for name in CLIENTS {
            let path = copies.join(name);
            fs::write(&path, "old")?;
            fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        }
        prefix.furnish(&config)?;
        for name in CLIENTS {
            assert_eq!(
                fs::read_to_string(copies.join(name))?,
                name,
                "old {name} mode {mode:o}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_missing_steam_library_in_voile_is_reported_before_changing_the_prefix() {
    use crate::wine::Storefront;

    let (_directory, root) = installation();
    let config = config(&root);
    let source = config.runtime.join("steam");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join(CLIENTS[0]), "available").unwrap();
    assert!(matches!(
        (Prefix { install: &root }).furnish(&config),
        Err(Error::WineIncomplete)
    ));
    assert!(!config.prefix.exists());
}

#[test]
#[ignore = "uses a local Voile build and the Mach9 Steam probes"]
fn mach9_readies_a_steam_prefix_and_starts_the_bridge_on_both_architectures() {
    let _guard = crate::wine::tests::MACH9.lock().unwrap();
    use crate::{
        launch_settings, profile,
        wine::{Engine, Install},
    };
    let (_directory, root) = installation();
    let locations = locations(&root);
    let release = PathBuf::from(std::env::var_os("OBELISK_TEST_VOILE").unwrap());
    let probes = PathBuf::from(std::env::var_os("OBELISK_TEST_PROBE").unwrap());
    fs::create_dir_all(&locations.voile).unwrap();
    fs::create_dir_all(&locations.home).unwrap();
    std::os::unix::fs::symlink(&release, locations.voile.join("current")).unwrap();
    let install = locations.library.join("Games/Steam/steam-42-windows");
    fs::create_dir_all(&install).unwrap();
    let receipt = receipt(&install, 42, "Game");
    let view = launch_settings::choose(
        &locations.library,
        profile::Game::Steam { app_id: 42 },
        Install::new(&install),
        None,
        None,
        launch_settings::Choices {
            engine: Some(Engine::Arm64),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(view.arm64_available);
    for name in CLIENTS {
        fs::copy(release.join("steam").join(name), install.join(name)).unwrap();
    }
    for arch in ["x86_64", "i686"] {
        let program = install.join(format!("{arch}.exe"));
        fs::copy(probes.join(format!("{arch}.exe")), &program).unwrap();
        let request = crate::steam::prepare(
            &locations,
            &receipt,
            receipt.windows(&locations).unwrap().as_ref(),
            &target(&program, &[]),
        )
        .unwrap();
        let config = request.config.wine.as_ref().unwrap();
        assert_eq!(
            config.prefix,
            locations.wine_prefixes.join("arm64-steam-42-windows")
        );
        assert_eq!(
            request.cloud.as_ref().unwrap().prefix.as_ref(),
            Some(&config.prefix)
        );
        assert!(wine::profile(&config.prefix).is_dir());
        assert!(!wine::profile(&config.prefix).join("Documents").is_symlink());
        assert!(
            fs::read_to_string(config.prefix.join("user.reg"))
                .unwrap()
                .contains("SteamClientDll64")
        );
        assert_eq!(request.target.arguments[0], HELPER);
        let run = std::process::Command::new(&request.target.executable)
            .args(&request.target.arguments)
            .env_clear()
            .envs(&request.target.environment)
            .current_dir(&install)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{arch} {:?} {}",
            run.status,
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(
            std::process::Command::new(config.runtime.join("bin/wineserver"))
                .arg("-w")
                .env("WINEPREFIX", &config.prefix)
                .status()
                .unwrap()
                .success()
        );

        let result = config.prefix.join("drive_c/mach9-bridge.ok");
        let expected = if arch == "x86_64" {
            "steamclient64.dll"
        } else {
            "steamclient.dll"
        };
        assert_eq!(fs::read_to_string(&result).unwrap(), expected);
        fs::remove_file(result).unwrap();
    }
}
