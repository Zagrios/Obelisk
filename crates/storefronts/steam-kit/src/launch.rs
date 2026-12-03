//! Resolve publisher-provided launch options without executing a game or a shell.
use std::path::Path;

use obelisk_core::{
    Platform,
    launch::{LaunchDirectory, LaunchTarget},
};

use crate::cm::{AppInfo, LaunchConfig, supports_platform};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchPlan {
    pub app_id: u32,
    pub platform: Platform,
    pub target: LaunchTarget,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct LaunchError(String);

/// The caller checks account ownership and the installation receipt first.
pub fn plan(
    app: &AppInfo,
    platform: Platform,
    directory: &Path,
) -> Result<LaunchPlan, LaunchError> {
    if !supports_platform(&app.os_list, platform) {
        return Err(LaunchError(
            "backend.steam.launch.platformUnavailable".into(),
        ));
    }
    let root = LaunchDirectory::new(directory).map_err(shared_error)?;
    let config = configuration(app, platform).ok_or(LaunchError(
        "backend.steam.launch.noCompatibleConfiguration".into(),
    ))?;
    let target = root
        .resolve(
            platform,
            install_relative(&config.executable),
            &config.arguments,
            install_relative(&config.working_directory),
        )
        .map_err(shared_error)?;
    Ok(LaunchPlan {
        app_id: app.app_id,
        platform,
        target,
    })
}

/// The publisher's launch option a build for `platform` starts with. Obelisk
/// installs the public branch, so it prefers the options of that branch or of
/// none: an option of other branches alone, as a development build's program,
/// names a file the installation lacks. When no option of the public branch
/// can start the game, it would have none at all, so every option competes
/// as it did before Obelisk read branches: a publisher may name its public
/// branch in a way not known here, and a wrong program fails no worse than
/// none.
pub(crate) fn configuration(app: &AppInfo, platform: Platform) -> Option<&LaunchConfig> {
    let options = app
        .launch_configs
        .iter()
        .filter(|config| supports_platform(&config.os_list, platform));
    let installed = options
        .clone()
        .filter(|config| config.beta_key.as_deref().is_none_or(installed_branch));
    preferred(installed).or_else(|| preferred(options))
}

/// The best of `options` to start: the best ranked type, then one that names
/// its platform, then one not built for 32-bit.
fn preferred<'a>(options: impl Iterator<Item = &'a LaunchConfig>) -> Option<&'a LaunchConfig> {
    options
        .filter_map(|config| launch_rank(config).map(|rank| (config, rank)))
        .min_by_key(|(config, rank)| {
            (
                *rank,
                config.os_list.is_empty(),
                config.os_arch.as_deref() == Some("32"),
            )
        })
        .map(|(config, _)| config)
}

/// Whether a launch option's branches include the one Obelisk installs,
/// which publishers name `public` or, as The Outlast Trials does, `default`.
/// One option may serve several branches, which publishers separate with
/// commas, as Hell Clock's program does with `default, alpha, press`, or
/// with spaces, as Hunt's test programs do with `qa_testroom latest`. A
/// branch name holds neither, so splitting on both cannot cut one in two.
fn installed_branch(branches: &str) -> bool {
    branches
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|branch| !branch.is_empty())
        .any(|branch| {
            ["public", "default"]
                .iter()
                .any(|name| branch.eq_ignore_ascii_case(name))
        })
}

/// Steam joins launch paths onto the install folder, so publishers may write
/// `/Bin/game.exe`. Only one separator goes: `\\server` stays a network path.
fn install_relative(path: &str) -> &str {
    path.strip_prefix(['/', '\\']).unwrap_or(path)
}

fn shared_error(error: obelisk_core::launch::LaunchError) -> LaunchError {
    LaunchError(format!("backend.steam.launch.{}", error.key_suffix()))
}

fn launch_rank(config: &LaunchConfig) -> Option<u8> {
    // Special setup, uninstall, editor and VR entries must not become the default.
    match config.launch_type.to_ascii_lowercase().as_str() {
        "default" => Some(0),
        "" | "none" => Some(1),
        "option1" | "option2" | "option3" | "option4" => Some(2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(configs: Vec<LaunchConfig>) -> AppInfo {
        AppInfo {
            app_id: 42,
            name: "Fixture".into(),
            os_list: vec!["macos".into(), "windows".into()],
            free_to_download: false,
            depots: vec![],
            launch_configs: configs,
            cloud: None,
            tree: crate::kv::Kv::Object(Vec::new()),
        }
    }
    fn config(executable: &str, os: &str, kind: &str) -> LaunchConfig {
        LaunchConfig {
            executable: executable.into(),
            arguments: "--title \"My game\"".into(),
            working_directory: String::new(),
            launch_type: kind.into(),
            os_list: vec![os.into()],
            os_arch: None,
            beta_key: None,
        }
    }
    fn file(root: &Path, relative: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"fixture, never executed").unwrap();
    }

    #[test]
    fn selects_platform_and_default_game_without_running_setup() {
        let root = tempfile::tempdir().unwrap();
        file(root.path(), "game");
        file(root.path(), "game.exe");
        let app = app(vec![
            config("setup", "macos", "config"),
            config("game.exe", "windows", "default"),
            config("alternate", "macos", "option1"),
            config("game", "macos", "default"),
        ]);
        let plan = plan(&app, Platform::Mac, root.path()).unwrap();
        assert_eq!(
            Path::new(&plan.target.executable).file_name().unwrap(),
            "game"
        );
        assert_eq!(plan.target.arguments, ["--title", "My game"]);
        assert!(!plan.target.is_application_bundle);
    }

    #[test]
    fn skips_the_programs_of_branches_obelisk_does_not_install() {
        // CONTROL Resonant lists its development builds' programs first, each
        // under its branch, and gives no option a type.
        let on = |branch: &str, executable: &str| LaunchConfig {
            beta_key: Some(branch.into()),
            ..config(executable, "windows", "")
        };
        let game = app(vec![
            on("milestone", "profile/Game_prof.exe"),
            on("development", "development/Game_dev.exe"),
            config("Game.exe", "windows", ""),
        ]);
        let chosen = configuration(&game, Platform::Windows).unwrap();
        assert_eq!(chosen.executable, "Game.exe");

        // The Outlast Trials names its public program's branch `default`,
        // between those of two test branches.
        for branch in ["Public", "default"] {
            let public = app(vec![
                on("oppqa", "TOTClient.exe"),
                on(branch, "start_protected_game.exe"),
                on("oppqa-eac", "start_protected_game.exe"),
            ]);
            let chosen = configuration(&public, Platform::Windows).unwrap();
            assert_eq!(chosen.beta_key.as_deref(), Some(branch));
        }

        // Hell Clock's program serves the public branch, as `default`, among
        // test branches; its other options serve test branches alone, one
        // with the public program's type and a DLC unlock. Steam lists them
        // in this order, and the order must not decide.
        let public = "default, alpha, release_candidate, production, sandbox, press";
        let hell_clock = |branches: &str, kind: &str, arguments: &str| LaunchConfig {
            arguments: arguments.into(),
            os_list: vec![],
            beta_key: Some(branches.into()),
            ..config("Hell Clock.exe", "windows", kind)
        };
        let mut options = vec![
            hell_clock(public, "default", ""),
            hell_clock("alpha, release_candidate", "option1", "--enableBeta true"),
            hell_clock("alpha, release_candidate", "option1", "--maxActEnabled 2"),
            hell_clock("demo", "default", "--enableBeta true --enableCheats false"),
            hell_clock(
                "playtest",
                "",
                "--alwaysAllowSkipCampaign true --enableCheats false",
            ),
            hell_clock("ptr-2.0, press", "default", "--unlockAllDlc"),
        ];
        for _ in 0..2 {
            let game = app(options.clone());
            let chosen = configuration(&game, Platform::Windows).unwrap();
            assert_eq!(chosen.beta_key.as_deref(), Some(public));
            assert_eq!(chosen.arguments, "");
            options.reverse();
        }

        // Apex and Hunt separate the branches of their test programs with
        // spaces; a public program listed the same way must still win.
        for public in ["default latest", "latest\tpublic"] {
            let game = app(vec![
                on("r5dev non_rebase_build r5-310", "r5apex_dev.exe"),
                on(public, "r5apex.exe"),
                on("qa_testroom latest qa_testroom2", "r5apex_qa.exe"),
            ]);
            let chosen = configuration(&game, Platform::Windows).unwrap();
            assert_eq!(chosen.executable, "r5apex.exe");
        }
    }

    #[test]
    fn an_option_of_several_branches_counts_when_one_is_the_installed_one() {
        for branches in [
            "Public",
            "DEFAULT",
            "default, alpha, release_candidate",
            "alpha,public",
            "  sandbox ,  Default  ",
            "press,, public,",
            "default latest",
            "public\tbeta",
        ] {
            assert!(installed_branch(branches), "{branches}");
        }
        for branches in [
            "alpha, release_candidate",
            "ptr-2.0, press",
            "publicbeta, default-test",
            "qa_testroom latest qa_testroom2",
            "r5dev non_rebase_build r5-310",
            ",",
            " ",
        ] {
            assert!(!installed_branch(branches), "{branches}");
        }
    }

    #[test]
    fn falls_back_to_other_branches_when_none_is_the_installed_one() {
        // A game whose every option names a branch not known here as public
        // would otherwise have no program at all; the options still rank as
        // they did before Obelisk read branches, so setup stays out.
        let on = |branch: &str, executable: &str, kind: &str| LaunchConfig {
            beta_key: Some(branch.into()),
            ..config(executable, "windows", kind)
        };
        let game = app(vec![
            on("live", "setup.exe", "config"),
            on("live", "Game.exe", "default"),
            on("staging", "Game_staging.exe", "default"),
        ]);
        let chosen = configuration(&game, Platform::Windows).unwrap();
        assert_eq!(chosen.executable, "Game.exe");

        // An option of every branch serves the public one too, so the others
        // stay out even when they rank better.
        let game = app(vec![
            on("live", "Game_live.exe", "default"),
            config("Game.exe", "windows", "option1"),
        ]);
        let chosen = configuration(&game, Platform::Windows).unwrap();
        assert_eq!(chosen.executable, "Game.exe");

        // The fallback keeps to the platform and leaves setup out.
        let game = app(vec![
            on("live", "setup.exe", "config"),
            LaunchConfig {
                os_list: vec!["macos".into()],
                ..on("live", "Game", "default")
            },
        ]);
        assert!(configuration(&game, Platform::Windows).is_none());
    }

    #[test]
    fn resolves_bundle_and_working_directory_from_metadata() {
        let root = tempfile::tempdir().unwrap();
        file(root.path(), "My Game.app/Contents/MacOS/My Game");
        let mut launch = config("My Game.app", "macos", "default");
        launch.working_directory = "My Game.app/Contents".into();
        let resolved = plan(&app(vec![launch]), Platform::Mac, root.path()).unwrap();
        assert!(resolved.target.is_application_bundle);
        assert!(resolved.target.executable.ends_with("/My Game.app"));
        assert!(
            resolved
                .target
                .working_directory
                .ends_with("/My Game.app/Contents")
        );
        let explicit = config("My Game.app/Contents/MacOS/My Game", "macos", "default");
        let resolved = plan(&app(vec![explicit]), Platform::Mac, root.path()).unwrap();
        assert!(!resolved.target.is_application_bundle);
        assert!(
            resolved
                .target
                .executable
                .ends_with("/Contents/MacOS/My Game")
        );
    }

    #[test]
    fn resolves_paths_steam_writes_from_the_install_root() {
        let root = tempfile::tempdir().unwrap();
        file(root.path(), "Game/Binaries/Win64/Game.exe");
        for path in [
            "/Game/Binaries/Win64/Game.exe",
            r"\Game\Binaries\Win64\Game.exe",
        ] {
            let mut launch = config(path, "windows", "default");
            launch.working_directory = "/Game".into();
            let resolved = plan(&app(vec![launch]), Platform::Windows, root.path()).unwrap();
            assert!(
                resolved
                    .target
                    .executable
                    .ends_with("/Game/Binaries/Win64/Game.exe"),
                "{path}"
            );
            assert!(resolved.target.working_directory.ends_with("/Game"));
        }
    }

    #[test]
    fn rejects_missing_traversal_absolute_and_wrong_platform_paths() {
        let root = tempfile::tempdir().unwrap();
        file(root.path(), "game.exe");
        for path in [
            "missing",
            "../game",
            "..\\game",
            "/bin/sh",
            "C:\\game.exe",
            "\\\\server\\game",
            "game.exe",
        ] {
            assert!(
                plan(
                    &app(vec![config(path, "macos", "default")]),
                    Platform::Mac,
                    root.path()
                )
                .is_err(),
                "{path}"
            );
        }
        let mut app = app(vec![config("game.exe", "windows", "default")]);
        app.os_list = vec!["windows".into()];
        assert!(plan(&app, Platform::Mac, root.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_executable_and_working_directory_symlink_escapes() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        file(outside.path(), "game");
        symlink(outside.path(), root.path().join("linked")).unwrap();
        assert!(
            plan(
                &app(vec![config("linked/game", "macos", "default")]),
                Platform::Mac,
                root.path()
            )
            .is_err()
        );
        file(root.path(), "game");
        let mut config = config("game", "macos", "default");
        config.working_directory = "linked".into();
        assert!(plan(&app(vec![config]), Platform::Mac, root.path()).is_err());
    }

    #[test]
    fn shared_resolution_preserves_steam_error_keys_and_validation_order() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            plan(&app(vec![]), Platform::Mac, Path::new("missing"))
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.directoryMissing"
        );
        assert_eq!(
            plan(&app(vec![]), Platform::Mac, root.path())
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.noCompatibleConfiguration"
        );
        let mut windows_only = app(vec![]);
        windows_only.os_list = vec!["windows".into()];
        assert_eq!(
            plan(&windows_only, Platform::Mac, Path::new("missing"))
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.platformUnavailable"
        );
        assert_eq!(
            plan(
                &app(vec![config("../game", "macos", "default")]),
                Platform::Mac,
                root.path()
            )
            .unwrap_err()
            .to_string(),
            "backend.steam.launch.pathOutsideGame"
        );
        file(root.path(), "game");
        let mut launch = config("game", "macos", "default");
        launch.arguments = "'unfinished".into();
        assert_eq!(
            plan(&app(vec![launch]), Platform::Mac, root.path())
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.unclosedQuotes"
        );
    }
}
