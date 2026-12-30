//! Resolve publisher-provided launch options without executing a game or a shell.
use std::path::Path;

use obelisk_core::{
    Platform,
    launch::{LaunchDirectory, LaunchTarget},
};

use crate::cm::{AppInfo, ContentLicenses, LaunchConfig, supports_platform};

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
/// `branch` is the one the installation holds, none for `public`.
pub fn plan(
    app: &AppInfo,
    owned: &ContentLicenses,
    platform: Platform,
    branch: Option<&str>,
    directory: &Path,
) -> Result<LaunchPlan, LaunchError> {
    if !app.serves(platform, branch) {
        return Err(LaunchError(
            "backend.steam.launch.platformUnavailable".into(),
        ));
    }
    let root = LaunchDirectory::new(directory).map_err(shared_error)?;
    let config = configuration_on(app, owned, platform, branch).ok_or(LaunchError(
        "backend.steam.launch.noCompatibleConfiguration".into(),
    ))?;
    // EA publishes a handoff to EA app in place of a local program.
    // Never pass a store link to a shell or the system URL handler.
    if config
        .executable
        .split_once("://")
        .is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("steam2ea") || scheme.eq_ignore_ascii_case("link2ea")
        })
    {
        return Err(LaunchError("backend.steam.launch.eaAppRequired".into()));
    }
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

/// Pick a program the platform supports and the account can run.
/// Prefer the installed branch, then the public branch. Some publishers
/// use a different name for the public branch, so try the remaining
/// eligible programs if neither branch has one.
pub(crate) fn configuration_on<'a>(
    app: &'a AppInfo,
    owned: &ContentLicenses,
    platform: Platform,
    branch: Option<&str>,
) -> Option<&'a LaunchConfig> {
    let options = app
        .launch_configs
        .iter()
        .filter(|config| supports_platform(&config.os_list, platform))
        .filter(|config| {
            config
                .required_dlc
                .is_none_or(|id| owned.apps.contains(&id))
        });
    let on_branch = |branch| {
        preferred(options.clone().filter(|config| {
            config
                .beta_key
                .as_deref()
                .is_none_or(|branches| names_branch(branches, branch))
        }))
    };
    on_branch(branch)
        .or_else(|| branch.and_then(|_| on_branch(None)))
        .or_else(|| preferred(options))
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

/// Whether a launch option's branches include `installed`, none for the
/// public one, which publishers name `public` or, as The Outlast Trials
/// does, `default`. One option may serve several branches, which publishers
/// separate with commas, as Hell Clock's program does with `default, alpha,
/// press`, or with spaces, as Hunt's test programs do with `qa_testroom
/// latest`. A branch name holds neither, so splitting on both cannot cut one
/// in two.
fn names_branch(branches: &str, installed: Option<&str>) -> bool {
    let names: &[&str] = match &installed {
        Some(branch) => std::slice::from_ref(branch),
        None => &["public", "default"],
    };
    branches
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|branch| !branch.is_empty())
        .any(|branch| names.iter().any(|name| branch.eq_ignore_ascii_case(name)))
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
    use crate::cm::{BranchManifest, DepotInfo};

    // Unless a case grants a DLC, only the base game is available.
    fn plan(
        app: &AppInfo,
        platform: Platform,
        branch: Option<&str>,
        directory: &Path,
    ) -> Result<LaunchPlan, LaunchError> {
        super::plan(
            app,
            &ContentLicenses::default(),
            platform,
            branch,
            directory,
        )
    }

    fn configuration(app: &AppInfo, platform: Platform) -> Option<&LaunchConfig> {
        configuration_on(app, &ContentLicenses::default(), platform, None)
    }

    fn app(configs: Vec<LaunchConfig>) -> AppInfo {
        AppInfo {
            app_id: 42,
            name: "Fixture".into(),
            os_list: vec!["macos".into(), "windows".into()],
            extended_os_list: Vec::new(),
            free_to_download: false,
            branches: Vec::new(),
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
            required_dlc: None,
        }
    }
    fn file(root: &Path, relative: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"fixture, never executed").unwrap();
    }

    #[test]
    fn ea_launcher_links_explain_the_requirement_without_opening_a_url() {
        let root = tempfile::tempdir().unwrap();
        for link in [
            "steam2ea://launchgame/1237970?platform=steam&theme=tf2",
            "link2ea://launchgame/3405690?platform=steam&theme=fc26",
        ] {
            let app = app(vec![config(link, "windows", "")]);
            assert_eq!(
                plan(&app, Platform::Windows, None, root.path())
                    .unwrap_err()
                    .to_string(),
                "backend.steam.launch.eaAppRequired"
            );
        }
        let other = app(vec![config("https://example.org", "windows", "")]);
        assert_eq!(
            plan(&other, Platform::Windows, None, root.path())
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.invalidPath"
        );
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
        let plan = plan(&app, Platform::Mac, None, root.path()).unwrap();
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
            assert!(names_branch(branches, None), "{branches}");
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
            assert!(!names_branch(branches, None), "{branches}");
        }
    }

    #[test]
    fn a_branch_installation_starts_its_own_branchs_program() {
        let on = |branch: &str, executable: &str| LaunchConfig {
            beta_key: Some(branch.into()),
            ..config(executable, "windows", "default")
        };
        let game = app(vec![
            on("public", "Game.exe"),
            on("previousbuild, legacy", "Game_old.exe"),
        ]);
        let owned = ContentLicenses::default();
        let chosen = |branch| {
            configuration_on(&game, &owned, Platform::Windows, branch)
                .unwrap()
                .executable
                .clone()
        };
        assert_eq!(chosen(None), "Game.exe");
        assert_eq!(chosen(Some("previousbuild")), "Game_old.exe");
        assert_eq!(chosen(Some("Legacy")), "Game_old.exe");
        // A branch no option names starts the public branch's program.
        let game = app(vec![
            on("previousbuild", "Game_old.exe"),
            on("public", "Game.exe"),
        ]);
        let beta = configuration_on(&game, &owned, Platform::Windows, Some("beta")).unwrap();
        assert_eq!(beta.executable, "Game.exe");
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
    fn falling_back_to_another_branch_still_requires_its_dlc() {
        let game = app(vec![LaunchConfig {
            beta_key: Some("development".into()),
            required_dlc: Some(123),
            ..config("test.exe", "windows", "default")
        }]);
        assert!(configuration(&game, Platform::Windows).is_none());
    }

    #[test]
    fn resolves_bundle_and_working_directory_from_metadata() {
        let root = tempfile::tempdir().unwrap();
        file(root.path(), "My Game.app/Contents/MacOS/My Game");
        let mut launch = config("My Game.app", "macos", "default");
        launch.working_directory = "My Game.app/Contents".into();
        let resolved = plan(&app(vec![launch]), Platform::Mac, None, root.path()).unwrap();
        assert!(resolved.target.is_application_bundle);
        assert!(resolved.target.executable.ends_with("/My Game.app"));
        assert!(
            resolved
                .target
                .working_directory
                .ends_with("/My Game.app/Contents")
        );
        let explicit = config("My Game.app/Contents/MacOS/My Game", "macos", "default");
        let resolved = plan(&app(vec![explicit]), Platform::Mac, None, root.path()).unwrap();
        assert!(!resolved.target.is_application_bundle);
        assert!(
            resolved
                .target
                .executable
                .ends_with("/Contents/MacOS/My Game")
        );
    }

    #[test]
    fn launches_an_extended_platform_on_its_branch_alone() {
        // Garry's Mod's appinfo: the page names Windows, the extended list
        // adds macOS, and only the `x86-64` branch holds that build.
        let root = tempfile::tempdir().unwrap();
        file(root.path(), "hl2_osx");
        let mut game = app(vec![
            config("hl2_osx", "macos", "default"),
            config("hl2.exe", "windows", "default"),
        ]);
        game.os_list = vec!["windows".into()];
        game.extended_os_list = vec!["macos".into()];
        game.depots = vec![DepotInfo {
            depot_id: 4_004,
            os_list: vec!["macos".into()],
            public_manifest: Some(1),
            size_bytes: Some(8),
            branch_manifests: [(
                "x86-64".to_owned(),
                BranchManifest {
                    manifest_id: 2,
                    size_bytes: Some(260_252_697),
                },
            )]
            .into(),
            ..Default::default()
        }];
        let launched = plan(&game, Platform::Mac, Some("x86-64"), root.path()).unwrap();
        assert_eq!(launched.platform, Platform::Mac);
        assert!(launched.target.executable.ends_with("hl2_osx"));
        // The public version hides macOS: it keeps to the page's list.
        assert_eq!(
            plan(&game, Platform::Mac, None, root.path())
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.platformUnavailable"
        );
        // The public Windows build still starts.
        assert!(plan(&game, Platform::Windows, None, root.path()).is_err());
        file(root.path(), "hl2.exe");
        assert!(plan(&game, Platform::Windows, None, root.path()).is_ok());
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
            let resolved = plan(&app(vec![launch]), Platform::Windows, None, root.path()).unwrap();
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
                    None,
                    root.path()
                )
                .is_err(),
                "{path}"
            );
        }
        let mut app = app(vec![config("game.exe", "windows", "default")]);
        app.os_list = vec!["windows".into()];
        assert!(plan(&app, Platform::Mac, None, root.path()).is_err());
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
                None,
                root.path()
            )
            .is_err()
        );
        file(root.path(), "game");
        let mut config = config("game", "macos", "default");
        config.working_directory = "linked".into();
        assert!(plan(&app(vec![config]), Platform::Mac, None, root.path()).is_err());
    }

    #[test]
    fn shared_resolution_preserves_steam_error_keys_and_validation_order() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            plan(&app(vec![]), Platform::Mac, None, Path::new("missing"))
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.directoryMissing"
        );
        assert_eq!(
            plan(&app(vec![]), Platform::Mac, None, root.path())
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.noCompatibleConfiguration"
        );
        let mut windows_only = app(vec![]);
        windows_only.os_list = vec!["windows".into()];
        assert_eq!(
            plan(&windows_only, Platform::Mac, None, Path::new("missing"))
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.platformUnavailable"
        );
        assert_eq!(
            plan(
                &app(vec![config("../game", "macos", "default")]),
                Platform::Mac,
                None,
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
            plan(&app(vec![launch]), Platform::Mac, None, root.path())
                .unwrap_err()
                .to_string(),
            "backend.steam.launch.unclosedQuotes"
        );
    }
}
