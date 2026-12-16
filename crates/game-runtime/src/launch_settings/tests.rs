use super::*;
use crate::profile::Game;

/// A game no profile names.
const OTHER: Game<'static> = Game::Steam { app_id: 42 };
/// A game whose profile names the Linux engine and D3DMetal.
const ELDEN_RING: Game<'static> = Game::Steam { app_id: 1245620 };
/// A game whose profile names no engine.
const GROUNDED: Game<'static> = Game::Steam { app_id: 962130 };
/// A game whose profile starts another program than its publisher's.
const ROCKET_LEAGUE: Game<'static> = Game::Epic {
    namespace: "9773aa1aa54f4f7b80e44bef04986cea",
    app_name: "Sugar",
};
/// A game whose profile adds an argument and DLL overrides.
const MINDSEYE: Game<'static> = Game::Steam { app_id: 3265250 };
/// A game whose profile adds an environment variable.
const GOW_RAGNAROK: Game<'static> = Game::Steam { app_id: 2322010 };
/// A game whose profile names the oldest Voile release it runs in.
const FALL_GUYS: Game<'static> = Game::Epic {
    namespace: "50118b7f954e450f8823df1614b24e80",
    app_name: "0a2d9f6403244d12969e11da6713137b",
};
/// A game whose profile keeps macOS's Game Mode off, on the Linux engine.
const HELLDIVERS_2: Game<'static> = Game::Steam { app_id: 553850 };
/// Rocket League's Steam build, which reads its language from its command
/// line as its Epic one does.
const ROCKET_LEAGUE_ON_STEAM: Game<'static> = Game::Steam { app_id: 252950 };

/// An installation that holds no file of the table.
fn nowhere() -> &'static Path {
    Path::new("/nowhere")
}

/// Keeps `contents` as the choices file of the installation `/games/game`.
fn write_choices_file(library: &Path, contents: &str) {
    fs::create_dir_all(library.join("LaunchSettings")).unwrap();
    fs::write(library.join("LaunchSettings/game.json"), contents).unwrap();
}

/// The launch settings `choices` give `game`, kept in an empty library.
fn chosen(game: Game<'_>, choices: Choices) -> View {
    let directory = tempfile::tempdir().unwrap();
    choose(
        directory.path(),
        game,
        Install::new(Path::new("/library/Games/game")),
        None,
        None,
        choices,
    )
    .unwrap()
}

/// A storefront's launch of the program at `executable`.
fn publisher(executable: &str, arguments: &[&str]) -> LaunchTarget {
    let executable = Path::new(executable);
    LaunchTarget {
        executable: executable.to_string_lossy().into_owned(),
        arguments: arguments.iter().map(|&argument| argument.into()).collect(),
        working_directory: executable.parent().unwrap().to_string_lossy().into_owned(),
        is_application_bundle: false,
    }
}

#[test]
fn a_game_without_choices_runs_as_its_profile_says() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();

    let settings = of(library, OTHER, Install::new(nowhere()), None, None).settings;
    assert_eq!(settings, Settings::default());
    assert_eq!(settings.engine, Engine::Rosetta);
    assert_eq!(settings.graphics, Graphics::D3DMetal);
    assert!(settings.options.ray_tracing);
    assert_eq!(settings.render_percent, 100);

    let settings = of(library, ELDEN_RING, Install::new(nowhere()), None, None).settings;
    assert_eq!(settings.engine, Engine::Linux);
    assert_eq!(settings.graphics, Graphics::D3DMetal);
    assert_eq!(settings.render_percent, 100);
}

#[test]
fn another_engine_renders_with_its_own_default_backend_unless_the_player_picked_one() {
    let linux = Choices {
        engine: Some(Engine::Linux),
        ..Choices::default()
    };
    assert_eq!(
        chosen(OTHER, linux.clone()).settings.graphics,
        Graphics::Dxmt
    );

    let picked = Choices {
        graphics: Some(Graphics::D3DMetal),
        ..linux
    };
    assert_eq!(chosen(OTHER, picked).settings.graphics, Graphics::D3DMetal);

    let rosetta = Choices {
        engine: Some(Engine::Rosetta),
        ..Choices::default()
    };
    assert_eq!(
        chosen(ELDEN_RING, rosetta).settings.graphics,
        Graphics::D3DMetal
    );
}

/// Choices that each keep something different, and those that keep nothing.
fn every_kind_of_choices() -> [Choices; 5] {
    [
        Choices {
            arguments: Some("   ".into()),
            engine: Some(Engine::Rosetta),
            graphics: Some(Graphics::D3DMetal),
            ray_tracing: Some(true),
            compatibility: false,
            dlss_on_metalfx: Some(false),
            render_percent: Some(100),
            performance_hud: false,
            game_mode: Some(true),
            frame_cap: None,
            metalfx_spatial: false,
            low_latency: false,
            emulate_modes: false,
            scroll_percent: Some(100),
            variables: BTreeMap::new(),
            dll_overrides: BTreeMap::new(),
        },
        Choices {
            arguments: Some("-dx11 \"+exec autoexec.cfg\"".into()),
            graphics: Some(Graphics::Dxmt),
            ray_tracing: Some(false),
            performance_hud: true,
            ..Choices::default()
        },
        Choices {
            arguments: Some("  -dx11  ".into()),
            ..Choices::default()
        },
        Choices {
            engine: Some(Engine::Linux),
            graphics: Some(Graphics::Dxmt),
            ..Choices::default()
        },
        Choices {
            engine: Some(Engine::Rosetta),
            ray_tracing: Some(false),
            ..Choices::default()
        },
    ]
}

#[test]
fn only_what_differs_from_the_profile_is_kept() {
    let [same, dxmt, padded, linux, _] = every_kind_of_choices();

    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let install = Path::new("/library/Games/Steam/steam-42-windows");
    assert_eq!(
        choose(library, OTHER, Install::new(install), None, None, same)
            .unwrap()
            .choices,
        Choices::default()
    );
    assert!(
        !library
            .join("LaunchSettings/steam-42-windows.json")
            .exists()
    );

    assert_eq!(chosen(OTHER, dxmt.clone()).choices, dxmt);
    assert_eq!(
        chosen(OTHER, padded).choices.arguments.as_deref(),
        Some("-dx11")
    );

    // On the Linux engine, DXMT is the default: only the engine is kept.
    assert_eq!(
        chosen(OTHER, linux).choices,
        Choices {
            engine: Some(Engine::Linux),
            ..Choices::default()
        }
    );
}

#[test]
fn choose_returns_what_the_next_launch_runs() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let install = Path::new("/library/Games/game");
    for game in [OTHER, ELDEN_RING, ROCKET_LEAGUE] {
        for choices in every_kind_of_choices() {
            let chosen = choose(
                library,
                game,
                Install::new(install),
                None,
                None,
                choices.clone(),
            )
            .unwrap();
            assert_eq!(
                chosen,
                of(library, game, Install::new(install), None, None),
                "{game:?} {choices:?}"
            );
        }
    }
    let [_, dxmt, ..] = every_kind_of_choices();
    let chosen = choose(
        library,
        ROCKET_LEAGUE,
        Install::new(install),
        Some("it_IT"),
        None,
        dxmt,
    )
    .unwrap();
    assert_eq!(
        chosen,
        of(
            library,
            ROCKET_LEAGUE,
            Install::new(install),
            Some("it_IT"),
            None
        )
    );
}

#[test]
fn choices_are_kept_per_installation_folder_and_none_leaves_no_file() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let file = library.join("LaunchSettings/steam-42-windows.json");
    let install = Path::new("/library/Games/Steam/steam-42-windows");
    let choices = Choices {
        arguments: Some("-windowed".into()),
        engine: Some(Engine::Linux),
        ray_tracing: Some(false),
        render_percent: Some(73),
        ..Choices::default()
    };

    choose(
        library,
        OTHER,
        Install::new(install),
        None,
        None,
        choices.clone(),
    )
    .unwrap();

    assert!(file.is_file());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap(),
        serde_json::json!({
            "arguments": "-windowed",
            "engine": "Linux",
            "ray_tracing": false,
            "render_percent": 73
        })
    );
    assert_eq!(
        of(library, OTHER, Install::new(install), None, None).choices,
        choices
    );
    assert_eq!(
        of(
            library,
            OTHER,
            Install::new(Path::new("/elsewhere/steam-43-windows")),
            None,
            None
        )
        .choices,
        Choices::default()
    );
    choose(
        library,
        OTHER,
        Install::new(install),
        None,
        None,
        Choices::default(),
    )
    .unwrap();
    assert!(!file.exists());
    remove(library, Install::new(install)).unwrap();
}

#[test]
fn an_unreadable_file_means_no_choices() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    for contents in [
        "not json",
        // A render resolution that is no whole number spoils the file, as any malformed field does.
        r#"{"arguments": "-windowed", "render_percent": "50"}"#,
        r#"{"arguments": "-windowed", "render_percent": 50.5}"#,
    ] {
        write_choices_file(library, contents);

        assert_eq!(
            of(
                library,
                OTHER,
                Install::new(Path::new("/games/game")),
                None,
                None
            )
            .choices,
            Choices::default(),
            "{contents}"
        );
    }
}

#[test]
fn the_view_shows_each_engine_s_defaults_and_the_player_s_choices() {
    let choices = Choices {
        engine: Some(Engine::Rosetta),
        ..Choices::default()
    };
    let view = chosen(ELDEN_RING, choices.clone());

    assert_eq!(view.settings.engine, Engine::Rosetta);
    assert_eq!(view.choices, choices);
    assert_eq!(view.default_engine, Engine::Linux);
    assert_eq!(
        view.default_graphics,
        [Graphics::D3DMetal, Graphics::D3DMetal]
    );
}

#[test]
fn only_the_linux_engine_offers_a_render_resolution_from_its_lowest_to_all_pixels() {
    let linux = offer(Engine::Linux);
    assert_eq!(linux.lowest_render_percent, Some(1));
    for percent in [1, 2, 50, 73, 99, 100] {
        assert!(linux.offers_render_percent(percent), "{percent}");
    }
    for percent in [0, 101, u32::MAX] {
        assert!(!linux.offers_render_percent(percent), "{percent}");
    }

    let rosetta = offer(Engine::Rosetta);
    assert_eq!(rosetta.lowest_render_percent, None);
    for percent in [0, 1, 50, 100, u32::MAX] {
        assert!(!rosetta.offers_render_percent(percent), "{percent}");
    }
}

#[test]
fn a_render_resolution_the_linux_engine_offers_applies_and_is_kept_but_all_pixels() {
    let linux = |render_percent| Choices {
        engine: Some(Engine::Linux),
        render_percent: Some(render_percent),
        ..Choices::default()
    };

    for percent in [1, 50, 73, 99] {
        let view = chosen(OTHER, linux(percent));

        assert_eq!(view.settings.render_percent, percent);
        assert_eq!(view.choices, linux(percent));
    }

    // A game whose profile names the Linux engine needs no engine choice.
    let on_profile = Choices {
        engine: None,
        ..linux(50)
    };
    let view = chosen(ELDEN_RING, on_profile.clone());
    assert_eq!(view.settings.render_percent, 50);
    assert_eq!(view.choices, on_profile);

    let view = chosen(OTHER, linux(100));
    assert_eq!(view.settings.render_percent, 100);
    assert_eq!(view.choices.render_percent, None);
}

#[test]
fn each_engine_keeps_game_mode_off_and_only_off_is_kept_where_the_profile_leaves_it_on() {
    let off = |engine| Choices {
        engine: Some(engine),
        game_mode: Some(false),
        ..Choices::default()
    };

    let linux = chosen(OTHER, off(Engine::Linux));
    assert!(!linux.settings.game_mode);
    assert_eq!(linux.choices, off(Engine::Linux));

    let rosetta = chosen(OTHER, off(Engine::Rosetta));
    assert!(!rosetta.settings.game_mode);
    // Rosetta is the engine without choices.
    assert_eq!(
        rosetta.choices,
        Choices {
            game_mode: Some(false),
            ..Choices::default()
        }
    );

    let on = Choices {
        game_mode: Some(true),
        ..off(Engine::Linux)
    };
    let view = chosen(OTHER, on);
    assert!(view.settings.game_mode);
    assert_eq!(view.choices.game_mode, None);
}

#[test]
fn a_profile_keeps_game_mode_off_until_its_player_turns_it_on_and_only_on_is_kept() {
    let with = |game_mode| Choices {
        game_mode,
        ..Choices::default()
    };

    let untouched = chosen(HELLDIVERS_2, Choices::default());
    assert!(!untouched.settings.game_mode);
    assert_eq!(untouched.choices, Choices::default());

    let off = chosen(HELLDIVERS_2, with(Some(false)));
    assert!(!off.settings.game_mode);
    assert_eq!(off.choices, Choices::default(), "the profile already says");

    let on = chosen(HELLDIVERS_2, with(Some(true)));
    assert!(on.settings.game_mode);
    assert_eq!(on.choices, with(Some(true)));

    // Rosetta's Wine keeps it off too, from the game's own bundle.
    let rosetta = chosen(
        HELLDIVERS_2,
        Choices {
            engine: Some(Engine::Rosetta),
            ..Choices::default()
        },
    );
    assert!(!rosetta.settings.game_mode);
    assert_eq!(rosetta.choices.game_mode, None);
}

#[test]
fn a_render_resolution_the_engine_does_not_offer_falls_back_to_all_pixels_and_is_not_kept() {
    for (engine, percent) in [
        (Engine::Rosetta, 50),
        (Engine::Linux, 0),
        (Engine::Linux, 101),
    ] {
        let view = chosen(
            OTHER,
            Choices {
                engine: Some(engine),
                render_percent: Some(percent),
                ..Choices::default()
            },
        );

        assert_eq!(view.settings.render_percent, 100, "{engine:?} {percent}");
        assert_eq!(view.choices.render_percent, None, "{engine:?} {percent}");
    }
}

#[test]
fn an_unoffered_render_resolution_on_disk_runs_at_all_pixels_and_loses_no_other_choice() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    for percent in ["0", "101", "4294967295"] {
        write_choices_file(
            library,
            &format!(
                r#"{{"arguments": "-windowed", "engine": "Linux", "performance_hud": true, "render_percent": {percent}}}"#
            ),
        );

        let settings = of(
            library,
            OTHER,
            Install::new(Path::new("/games/game")),
            None,
            None,
        )
        .settings;

        assert_eq!(settings.engine, Engine::Linux, "{percent}");
        assert_eq!(settings.arguments, ["-windowed"], "{percent}");
        assert!(settings.performance_hud, "{percent}");
        assert_eq!(settings.render_percent, 100, "{percent}");
    }

    // A file from before the option has none.
    write_choices_file(library, r#"{"engine": "Linux"}"#);
    let view = of(
        library,
        OTHER,
        Install::new(Path::new("/games/game")),
        None,
        None,
    );
    assert_eq!(view.settings.render_percent, 100);
    assert_eq!(view.choices.render_percent, None);
}

#[test]
fn each_engine_has_its_translator_and_each_backend_its_options() {
    assert_eq!(offer(Engine::Rosetta).translator, Translator::Rosetta);
    assert_eq!(offer(Engine::Linux).translator, Translator::Fex);
    for engine in [Engine::Rosetta, Engine::Linux] {
        for graphics in [Graphics::D3DMetal, Graphics::Dxmt] {
            let options = offer(engine).graphics(graphics).unwrap().options;
            let expected: &[GraphicsOption] = match (engine, graphics) {
                (Engine::Rosetta, Graphics::D3DMetal) => &[
                    GraphicsOption::RayTracing,
                    GraphicsOption::DlssOnMetalFx,
                    GraphicsOption::FrameCap,
                ],
                (Engine::Rosetta, Graphics::Dxmt) => &[
                    GraphicsOption::MetalFxSpatial,
                    GraphicsOption::LowLatency,
                    GraphicsOption::FrameCap,
                ],
                (Engine::Linux, _) => &[GraphicsOption::LowLatency, GraphicsOption::FrameCap],
            };
            assert_eq!(options, expected, "{engine:?} {graphics:?}");
        }
    }
}

#[test]
fn the_player_s_launch_settings_apply_over_the_profile_and_keep_its_program() {
    let choices = Choices {
        engine: Some(Engine::Rosetta),
        ray_tracing: Some(false),
        ..Choices::default()
    };

    let settings = chosen(ROCKET_LEAGUE, choices).settings;

    assert_eq!(settings.engine, Engine::Rosetta);
    assert_eq!(settings.graphics, Graphics::D3DMetal);
    assert!(!settings.options.ray_tracing);
    assert_eq!(
        settings.executable.as_deref(),
        Some("Binaries/Win64/RocketLeague_EAC.exe")
    );
}

#[test]
fn the_player_s_typed_arguments_are_split_outside_quotes() {
    let choices = Choices {
        arguments: Some("-dx11 \"+exec auto exec.cfg\"".into()),
        ..Choices::default()
    };

    assert_eq!(
        chosen(OTHER, choices).settings.arguments,
        ["-dx11", "+exec auto exec.cfg"]
    );
}

#[test]
fn a_substitute_starts_with_the_storefront_s_then_the_profile_s_then_the_player_s_arguments() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();

    let launcher = publisher(
        "/games/rl/Binaries/Win64/Launcher.exe",
        &["-AUTH_TYPE=exchangecode"],
    );
    let started = of(library, ROCKET_LEAGUE, Install::new(nowhere()), None, None)
        .settings
        .started(Path::new("/games/rl"), &launcher);
    assert_eq!(
        started.executable,
        "/games/rl/Binaries/Win64/RocketLeague_EAC.exe"
    );
    assert_eq!(started.working_directory, "/games/rl/Binaries/Win64");
    assert_eq!(started.arguments, launcher.arguments);

    let protected = publisher("/games/er/Game/start_protected_game.exe", &[]);
    let install = Path::new("/games/er");
    assert_eq!(
        of(library, ELDEN_RING, Install::new(nowhere()), None, None)
            .settings
            .started(install, &protected),
        protected
    );
    assert_eq!(Settings::default().started(install, &protected), protected);

    let choices = Choices {
        arguments: Some("-dx11 \"+exec a b.cfg\"".into()),
        ..Choices::default()
    };
    let game = publisher("/games/me/MindsEye.exe", &["-AUTH_TYPE=exchangecode"]);
    assert_eq!(
        chosen(MINDSEYE, choices)
            .settings
            .started(Path::new("/games/me"), &game)
            .arguments,
        [
            "-AUTH_TYPE=exchangecode",
            "-windowed",
            "-dx11",
            "+exec a b.cfg"
        ]
    );
}

#[test]
fn the_profile_s_variables_and_dll_overrides_and_the_player_s_hud_are_carried() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();

    assert_eq!(
        of(library, MINDSEYE, Install::new(nowhere()), None, None)
            .settings
            .dll_overrides["vcruntime140_1"],
        "n,b"
    );
    assert_eq!(
        of(library, GOW_RAGNAROK, Install::new(nowhere()), None, None)
            .settings
            .variables["SteamDeck"],
        "1"
    );
    let hud = Choices {
        performance_hud: true,
        ..Choices::default()
    };
    assert!(chosen(OTHER, hud).settings.performance_hud);
}

/// `entries` as a map of names to values.
fn map(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|&(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

#[test]
fn a_player_s_dll_override_replaces_the_profile_s_however_its_dll_is_spelled() {
    let view = chosen(
        MINDSEYE,
        Choices {
            dll_overrides: map(&[("VCRuntime140_1.DLL", "b"), ("Dinput8.dll", "n")]),
            ..Choices::default()
        },
    );

    assert_eq!(
        view.choices.dll_overrides,
        map(&[("dinput8", "n"), ("vcruntime140_1", "b")])
    );
    assert_eq!(
        view.settings.dll_overrides,
        map(&[
            ("dinput8", "n"),
            ("msvcp140_2", "n,b"),
            ("vcruntime140_1", "b")
        ])
    );
}

#[test]
fn the_player_s_variables_and_dll_overrides_apply_over_the_profile_s_and_only_new_ones_are_kept() {
    let choices = Choices {
        variables: map(&[("SteamDeck", "0"), ("DXMT_LOG_LEVEL", "info")]),
        dll_overrides: map(&[("xinput1_3", "n,b")]),
        ..Choices::default()
    };

    let view = chosen(GOW_RAGNAROK, choices.clone());

    assert_eq!(view.choices, choices);
    assert_eq!(
        view.settings.variables,
        map(&[("SteamDeck", "0"), ("DXMT_LOG_LEVEL", "info")])
    );
    assert_eq!(view.settings.dll_overrides, map(&[("xinput1_3", "n,b")]));

    // What the profile already gives is not kept, and adds nothing.
    let view = chosen(
        MINDSEYE,
        Choices {
            variables: map(&[("SteamDeck", "1")]),
            dll_overrides: map(&[("vcruntime140_1", "n,b"), ("dinput8", "n")]),
            ..Choices::default()
        },
    );
    assert_eq!(
        view.choices,
        Choices {
            variables: map(&[("SteamDeck", "1")]),
            dll_overrides: map(&[("dinput8", "n")]),
            ..Choices::default()
        }
    );
    assert_eq!(
        view.settings.dll_overrides,
        map(&[
            ("dinput8", "n"),
            ("msvcp140_2", "n,b"),
            ("vcruntime140_1", "n,b")
        ])
    );
    let view = chosen(
        GOW_RAGNAROK,
        Choices {
            variables: map(&[("SteamDeck", "1")]),
            ..Choices::default()
        },
    );
    assert_eq!(view.choices, Choices::default());
}

/// Variables and DLL overrides a profile may not set either: Obelisk's own
/// on either engine, those that load code, malformed ones.
fn refused() -> Choices {
    Choices {
        variables: map(&[
            ("WINEPREFIX", "/tmp/elsewhere"),
            ("WINEDLLOVERRIDES", "d3d11=b"),
            ("HOME", "/tmp"),
            ("DYLD_INSERT_LIBRARIES", "/tmp/a.dylib"),
            ("LD_PRELOAD", "/tmp/a.so"),
            ("1ST", "x"),
            ("WITH SPACE", "x"),
            ("", "x"),
            ("MULTILINE", "a\nb"),
            ("NUL", "a\0b"),
        ]),
        dll_overrides: map(&[
            ("mscoree", "n"),
            ("MSHTML", "n"),
            ("d3d11.dll", "b"),
            ("DXGI.DLL", "b"),
            ("winemenubuilder.exe", "n"),
            ("a,b", "n"),
            ("xinput1_3", "native"),
            ("", "n"),
        ]),
        ..Choices::default()
    }
}

#[test]
fn variables_and_dll_overrides_a_profile_may_not_set_are_refused() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let install = Path::new("/library/Games/game");
    for game in [OTHER, ELDEN_RING] {
        let view = choose(library, game, Install::new(install), None, None, refused()).unwrap();

        assert_eq!(view.choices, Choices::default(), "{game:?}");
        assert_eq!(view.settings.variables, BTreeMap::new());
        assert_eq!(view.settings.dll_overrides, BTreeMap::new());
        assert!(!library.join("LaunchSettings/game.json").exists());
    }
}

#[test]
fn refused_variables_and_dll_overrides_written_in_the_file_still_do_not_apply() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let mut choices = refused();
    choices
        .variables
        .insert("DXMT_LOG_LEVEL".into(), "info".into());
    choices.dll_overrides.insert("dinput8".into(), "n".into());
    write_choices_file(library, &serde_json::to_string(&choices).unwrap());

    let view = of(
        library,
        OTHER,
        Install::new(Path::new("/games/game")),
        None,
        None,
    );

    assert_eq!(view.choices, choices);
    assert_eq!(view.settings.variables, map(&[("DXMT_LOG_LEVEL", "info")]));
    assert_eq!(view.settings.dll_overrides, map(&[("dinput8", "n")]));
}

#[test]
fn a_file_from_before_variables_and_dll_overrides_keeps_its_choices_and_saves_none() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let install = Path::new("/games/game");
    write_choices_file(library, r#"{"arguments": "-windowed", "engine": "Linux"}"#);

    let view = of(library, OTHER, Install::new(install), None, None);

    assert_eq!(
        view.choices,
        Choices {
            arguments: Some("-windowed".into()),
            engine: Some(Engine::Linux),
            ..Choices::default()
        }
    );
    choose(
        library,
        OTHER,
        Install::new(install),
        None,
        None,
        view.choices,
    )
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(
            &fs::read(library.join("LaunchSettings/game.json")).unwrap()
        )
        .unwrap(),
        serde_json::json!({"arguments": "-windowed", "engine": "Linux"})
    );
}

#[test]
fn on_the_linux_engine_a_launcher_it_cannot_run_gives_way_to_the_easy_anti_cheat_bootstrapper() {
    use crate::{
        easy_anti_cheat::tests::{protect, write},
        pe::tests::Fixture,
    };
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path().join("library");
    let install = directory.path().join("game");
    protect(&install, "", "start_protected_game.exe", "VRChat.exe");
    let dotnet = Fixture {
        dotnet: true,
        ..Fixture::default()
    };
    write(&install, "launch.exe", &dotnet.bytes());
    write(&install, "native.exe", &Fixture::default().bytes());
    let launch = |name: &str| publisher(&install.join(name).to_string_lossy(), &["--no-vr"]);
    let settings = of(&library, OTHER, Install::new(&install), None, None).settings;
    assert_eq!(settings.engine, Engine::Linux);

    assert_eq!(
        settings.started(&install, &launch("launch.exe")),
        launch("start_protected_game.exe")
    );
    // A native launcher runs there and starts the bootstrapper itself.
    for program in ["native.exe", "start_protected_game.exe"] {
        assert_eq!(
            settings.started(&install, &launch(program)),
            launch(program),
            "{program}"
        );
    }

    // On Rosetta's Wine, which runs the publisher's launcher.
    let rosetta = Choices {
        engine: Some(Engine::Rosetta),
        ..Choices::default()
    };
    let settings = choose(&library, OTHER, Install::new(&install), None, None, rosetta)
        .unwrap()
        .settings;
    assert_eq!(
        settings.started(&install, &launch("launch.exe")),
        launch("launch.exe")
    );

    // Without Easy Anti-Cheat, nothing starts instead.
    let linux = Choices {
        engine: Some(Engine::Linux),
        ..Choices::default()
    };
    let bare = directory.path().join("bare");
    write(&bare, "launch.exe", &dotnet.bytes());
    let target = publisher(&bare.join("launch.exe").to_string_lossy(), &[]);
    let settings = choose(&library, OTHER, Install::new(&bare), None, None, linux)
        .unwrap()
        .settings;
    assert_eq!(settings.started(&bare, &target), target);
}

/// An installation the table does not name, in `directory`, that holds
/// Easy Anti-Cheat.
fn protected(directory: &Path) -> PathBuf {
    let install = directory.join("protected");
    crate::easy_anti_cheat::tests::protect(&install, "", "start_protected_game.exe", "Game.exe");
    install
}

#[test]
fn a_game_that_reads_its_language_from_its_command_line_gets_the_players() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    // What its launch settings add after its profile's own arguments.
    let added = |game: Game<'static>, locale: Option<&'static str>| {
        let profile = of(library, game, Install::new(nowhere()), None, None)
            .settings
            .profile_arguments;
        let arguments = of(library, game, Install::new(nowhere()), locale, None)
            .settings
            .profile_arguments;
        assert_eq!(arguments[..profile.len()], profile[..], "{game:?}");
        arguments[profile.len()..].to_vec()
    };
    assert_eq!(added(ROCKET_LEAGUE, Some("it_IT")), ["-language=ITA"]);
    assert_eq!(
        added(ROCKET_LEAGUE_ON_STEAM, Some("en_GB")),
        ["-language=INT"]
    );
    // A language it has no value for, a game without a flag, and a player
    // without a language add nothing.
    assert!(added(ROCKET_LEAGUE, Some("ja_JP")).is_empty());
    assert!(added(OTHER, Some("it_IT")).is_empty());
    assert!(added(ROCKET_LEAGUE, None).is_empty());
    // The player's own language wins, whatever its case.
    for chosen in ["-language=FRA", "-LANGUAGE=FRA"] {
        let choices = Choices {
            arguments: Some(chosen.into()),
            ..Choices::default()
        };
        let settings = choose(
            library,
            ROCKET_LEAGUE,
            Install::new(nowhere()),
            Some("it_IT"),
            None,
            choices,
        )
        .unwrap()
        .settings;
        assert_eq!(settings.profile_arguments, Vec::<String>::new(), "{chosen}");
        assert_eq!(settings.arguments, [chosen], "{chosen}");
    }
}

#[test]
fn the_players_locale_is_one_of_the_launch_settings_and_no_choice_of_theirs() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let install = Path::new("/library/Games/game");
    for game in [OTHER, ELDEN_RING, ROCKET_LEAGUE] {
        assert_eq!(
            of(library, game, Install::new(install), Some("it_IT"), None)
                .settings
                .locale,
            Some("it_IT".to_owned()),
            "{game:?}"
        );
        assert_eq!(
            of(library, game, Install::new(install), None, None)
                .settings
                .locale,
            None,
            "{game:?}"
        );
    }
    let hud = Choices {
        performance_hud: true,
        ..Choices::default()
    };

    let chosen = choose(
        library,
        OTHER,
        Install::new(install),
        Some("fr_FR"),
        None,
        hud,
    )
    .unwrap();

    assert_eq!(chosen.settings.locale, Some("fr_FR".to_owned()));
    assert!(chosen.settings.performance_hud);
    let kept = fs::read_to_string(library.join("LaunchSettings/game.json")).unwrap();
    assert!(!kept.contains("fr_FR"), "{kept}");
}

#[test]
fn the_language_starts_after_the_profile_s_arguments_and_before_the_player_s() {
    let directory = tempfile::tempdir().unwrap();
    let choices = Choices {
        arguments: Some("-x".into()),
        ..Choices::default()
    };
    let settings = choose(
        directory.path(),
        ROCKET_LEAGUE,
        Install::new(nowhere()),
        Some("fr_FR"),
        None,
        choices,
    )
    .unwrap()
    .settings;
    let launcher = publisher(
        "/games/rl/Binaries/Win64/Launcher.exe",
        &["-AUTH_TYPE=exchangecode"],
    );

    assert_eq!(
        settings
            .started(Path::new("/games/rl"), &launcher)
            .arguments,
        ["-AUTH_TYPE=exchangecode", "-language=FRA", "-x"]
    );
}

#[test]
fn a_game_waits_for_the_voile_release_its_profile_names_whatever_the_player_chose() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path().join("library");
    let rosetta = Choices {
        engine: Some(Engine::Rosetta),
        ..Choices::default()
    };

    assert_eq!(
        of(&library, FALL_GUYS, Install::new(nowhere()), None, None).minimum_voile,
        Some("v26.3.0-16")
    );
    assert_eq!(chosen(FALL_GUYS, rosetta).minimum_voile, Some("v26.3.0-16"));
    assert_eq!(
        of(
            &library,
            ROCKET_LEAGUE_ON_STEAM,
            Install::new(nowhere()),
            None,
            None
        )
        .minimum_voile,
        Some("v26.3.0-18")
    );
    assert_eq!(
        of(&library, OTHER, Install::new(nowhere()), None, None).minimum_voile,
        None
    );
    let install = protected(directory.path());
    assert_eq!(
        of(&library, OTHER, Install::new(&install), None, None).minimum_voile,
        None
    );
}

#[test]
fn the_engine_alone_is_the_launch_settings_engine() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path().join("library");
    let protected = protected(directory.path());
    for (game, install, engine_without_choice) in [
        (OTHER, nowhere(), Engine::Rosetta),
        (ELDEN_RING, nowhere(), Engine::Linux),
        (ROCKET_LEAGUE, nowhere(), Engine::Linux),
        // Easy Anti-Cheat alone moves only a game the table does not name.
        (OTHER, protected.as_path(), Engine::Linux),
        (GROUNDED, protected.as_path(), Engine::Rosetta),
    ] {
        assert_eq!(
            engine(&library, game, Install::new(install)),
            engine_without_choice,
            "{game:?} {install:?}"
        );
        assert_eq!(
            of(&library, game, Install::new(install), None, None)
                .settings
                .engine,
            engine_without_choice,
            "{game:?} {install:?}"
        );
        let other = match engine_without_choice {
            Engine::Rosetta => Engine::Linux,
            Engine::Linux => Engine::Rosetta,
        };
        let choices = Choices {
            engine: Some(other),
            ..Choices::default()
        };
        choose(&library, game, Install::new(install), None, None, choices).unwrap();
        assert_eq!(
            engine(&library, game, Install::new(install)),
            other,
            "{game:?} {install:?}"
        );
        assert_eq!(
            of(&library, game, Install::new(install), None, None)
                .settings
                .engine,
            other,
            "{game:?} {install:?}"
        );
        remove(&library, Install::new(install)).unwrap();
    }
}

#[test]
fn only_rosetta_s_wine_renders_in_compatibility_mode_and_only_on_is_kept() {
    assert!(offer(Engine::Rosetta).compatibility);
    assert!(!offer(Engine::Linux).compatibility);
    let with = |engine, compatibility| Choices {
        engine: Some(engine),
        compatibility,
        ..Choices::default()
    };

    let rosetta = chosen(OTHER, with(Engine::Rosetta, true));
    assert!(rosetta.settings.compatibility);
    assert_eq!(rosetta.settings.graphics, Graphics::D3DMetal);
    assert!(rosetta.choices.compatibility);

    // The backend chosen beside it is kept for when it is turned off.
    let dxmt = Choices {
        graphics: Some(Graphics::Dxmt),
        ..with(Engine::Rosetta, true)
    };
    assert_eq!(
        chosen(OTHER, dxmt.clone()).choices.graphics,
        Some(Graphics::Dxmt)
    );

    let linux = chosen(OTHER, with(Engine::Linux, true));
    assert!(!linux.settings.compatibility);
    assert!(!linux.choices.compatibility);

    let off = chosen(OTHER, with(Engine::Rosetta, false));
    assert!(!off.settings.compatibility);
    assert_eq!(off.choices, Choices::default());
}

#[test]
fn only_rosetta_s_dxmt_upscales_through_metalfx_spatial_and_only_on_is_kept() {
    let upscaled = |engine, graphics, compatibility| {
        chosen(
            OTHER,
            Choices {
                engine: Some(engine),
                graphics: Some(graphics),
                compatibility,
                metalfx_spatial: true,
                ..Choices::default()
            },
        )
    };

    let view = upscaled(Engine::Rosetta, Graphics::Dxmt, false);
    assert!(view.settings.metalfx_spatial);
    assert!(view.choices.metalfx_spatial);
    for (engine, graphics, compatibility) in [
        (Engine::Rosetta, Graphics::D3DMetal, false),
        (Engine::Rosetta, Graphics::Dxmt, true),
        (Engine::Linux, Graphics::Dxmt, false),
    ] {
        let view = upscaled(engine, graphics, compatibility);
        assert!(!view.settings.metalfx_spatial, "{engine:?} {graphics:?}");
        assert!(!view.choices.metalfx_spatial, "{engine:?} {graphics:?}");
    }
}

#[test]
fn low_input_delay_is_kept_where_its_backend_takes_it() {
    for (engine, graphics, compatibility, taken) in [
        (Engine::Rosetta, Graphics::Dxmt, false, true),
        (Engine::Linux, Graphics::Dxmt, false, true),
        (Engine::Linux, Graphics::D3DMetal, false, true),
        (Engine::Rosetta, Graphics::D3DMetal, false, false),
        (Engine::Rosetta, Graphics::Dxmt, true, false),
    ] {
        let choices = Choices {
            engine: Some(engine),
            graphics: Some(graphics),
            compatibility,
            low_latency: true,
            ..Choices::default()
        };
        let view = chosen(OTHER, choices);
        assert_eq!(view.settings.low_latency, taken, "{engine:?} {graphics:?}");
        assert_eq!(view.choices.low_latency, taken, "{engine:?} {graphics:?}");
    }
}

#[test]
fn only_rosetta_s_wine_emulates_display_modes_and_only_on_is_kept() {
    for (engine, taken) in [(Engine::Rosetta, true), (Engine::Linux, false)] {
        let choices = Choices {
            engine: Some(engine),
            emulate_modes: true,
            ..Choices::default()
        };
        let view = chosen(OTHER, choices);
        assert_eq!(view.settings.emulate_modes, taken, "{engine:?}");
        assert_eq!(view.choices.emulate_modes, taken, "{engine:?}");
    }
}

#[test]
fn a_scroll_speed_outside_the_steps_scrolls_as_wine_does_and_wine_s_own_is_not_kept() {
    for (percent, applied, kept) in [
        (Some(150), 150, Some(150)),
        (Some(25), 25, Some(25)),
        (Some(400), 400, Some(400)),
        (Some(100), 100, None),
        (Some(0), 100, None),
        (Some(401), 100, None),
        (None, 100, None),
    ] {
        let choices = Choices {
            scroll_percent: percent,
            ..Choices::default()
        };
        let view = chosen(OTHER, choices);
        assert_eq!(view.settings.scroll_percent, applied, "{percent:?}");
        assert_eq!(view.choices.scroll_percent, kept, "{percent:?}");
    }
}

#[test]
fn a_frame_cap_snaps_to_whole_refreshes_per_frame_at_or_below_it() {
    for (cap, rate, expected) in [
        (60, Some(120), Some(60)),
        (30, Some(120), Some(30)),
        (60, Some(60), Some(60)),
        (120, Some(60), Some(60)),
        (60, Some(144), Some(48)),
        (75, Some(144), Some(72)),
        (30, Some(144), Some(28)),
        (60, Some(100), Some(50)),
        (50, Some(100), Some(50)),
        (60, Some(165), Some(55)),
        (30, Some(165), Some(27)),
        (60, Some(75), Some(37)),
        (60, Some(61), Some(30)),
        (DISPLAY_FRAME_CAP, Some(120), Some(120)),
        (DISPLAY_FRAME_CAP, None, None),
        (60, None, Some(60)),
    ] {
        assert_eq!(frame_cap(cap, rate), expected, "{cap} {rate:?}");
    }
}

#[test]
fn a_frame_cap_is_kept_as_chosen_and_applies_as_the_screen_allows() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let install = Path::new("/library/Games/game");
    let capped = |frame_cap, compatibility| Choices {
        frame_cap: Some(frame_cap),
        compatibility,
        ..Choices::default()
    };

    let view = choose(
        library,
        OTHER,
        Install::new(install),
        None,
        Some(144),
        capped(60, false),
    )
    .unwrap();
    assert_eq!(view.settings.frame_cap, Some(48));
    assert_eq!(view.choices.frame_cap, Some(60));
    assert_eq!(
        view,
        of(library, OTHER, Install::new(install), None, Some(144))
    );
    assert_eq!(
        of(library, OTHER, Install::new(install), None, Some(120))
            .settings
            .frame_cap,
        Some(60)
    );

    let view = choose(
        library,
        OTHER,
        Install::new(install),
        None,
        Some(120),
        capped(DISPLAY_FRAME_CAP, false),
    )
    .unwrap();
    assert_eq!(view.settings.frame_cap, Some(120));
    assert_eq!(view.choices.frame_cap, Some(DISPLAY_FRAME_CAP));

    let linux = Choices {
        engine: Some(Engine::Linux),
        ..capped(60, false)
    };
    let view = choose(
        library,
        OTHER,
        Install::new(install),
        None,
        Some(120),
        linux,
    )
    .unwrap();
    assert_eq!(view.settings.frame_cap, Some(60));
    assert_eq!(view.choices.frame_cap, Some(60));

    // Wine's own Direct3D has none, and the cap waits for the backend.
    let view = choose(
        library,
        OTHER,
        Install::new(install),
        None,
        Some(120),
        capped(60, true),
    )
    .unwrap();
    assert_eq!(view.settings.frame_cap, None);
    assert_eq!(view.choices.frame_cap, Some(60));
}

/// `Choices` as Obelisk 0.6.4 (51755d4) reads a launch settings file.
#[derive(Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
struct ChoicesOf064 {
    arguments: Option<String>,
    engine: Option<Engine>,
    graphics: Option<Graphics>,
    ray_tracing: Option<bool>,
    render_percent: Option<u32>,
    performance_hud: bool,
    game_mode: Option<bool>,
}

/// Choices that set every field, the newer ones too.
fn every_choice() -> Choices {
    Choices {
        arguments: Some("-windowed".into()),
        engine: Some(Engine::Rosetta),
        graphics: Some(Graphics::Dxmt),
        ray_tracing: Some(false),
        compatibility: true,
        dlss_on_metalfx: Some(true),
        render_percent: Some(50),
        performance_hud: true,
        game_mode: Some(false),
        frame_cap: Some(60),
        metalfx_spatial: true,
        low_latency: true,
        emulate_modes: true,
        scroll_percent: Some(150),
        variables: map(&[("DXMT_LOG_LEVEL", "info")]),
        dll_overrides: map(&[("dinput8", "n")]),
    }
}

#[test]
fn a_file_with_the_newer_choices_still_opens_in_an_older_build_with_its_own_choices() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    let choices = every_choice();
    // Kept as chosen, not through `choose`, which drops what the engine does not offer.
    save(library, Install::new(Path::new("/games/game")), &choices).unwrap();
    let file = fs::read(library.join("LaunchSettings/game.json")).unwrap();

    let older: ChoicesOf064 = serde_json::from_slice(&file).unwrap();

    assert_eq!(
        older,
        ChoicesOf064 {
            arguments: choices.arguments.clone(),
            engine: choices.engine,
            graphics: choices.graphics,
            ray_tracing: choices.ray_tracing,
            render_percent: choices.render_percent,
            performance_hud: choices.performance_hud,
            game_mode: choices.game_mode,
        }
    );
    assert_eq!(
        load(library, Install::new(Path::new("/games/game"))),
        choices
    );
}

#[test]
fn a_file_of_an_older_build_opens_without_the_newer_choices() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path();
    write_choices_file(
        library,
        r#"{"arguments": "-windowed", "engine": "Linux", "graphics": "D3DMetal", "ray_tracing": false, "render_percent": 50, "performance_hud": true, "game_mode": false}"#,
    );

    assert_eq!(
        load(library, Install::new(Path::new("/games/game"))),
        Choices {
            arguments: Some("-windowed".into()),
            engine: Some(Engine::Linux),
            graphics: Some(Graphics::D3DMetal),
            ray_tracing: Some(false),
            render_percent: Some(50),
            performance_hud: true,
            game_mode: Some(false),
            ..Choices::default()
        }
    );
}

#[test]
fn a_chosen_engine_needs_no_profile() {
    let directory = tempfile::tempdir().unwrap();
    let library = directory.path().join("library");
    let missing = directory.path().join("missing");
    let linux = Choices {
        engine: Some(Engine::Linux),
        ..Choices::default()
    };
    choose(&library, OTHER, Install::new(&missing), None, None, linux).unwrap();
    assert_eq!(
        engine(&library, OTHER, Install::new(&missing)),
        Engine::Linux
    );

    // Its Easy Anti-Cheat alone would put it on the Linux engine.
    let install = protected(directory.path());
    let rosetta = Choices {
        engine: Some(Engine::Rosetta),
        ..Choices::default()
    };
    choose(&library, OTHER, Install::new(&install), None, None, rosetta).unwrap();
    assert_eq!(
        engine(&library, OTHER, Install::new(&install)),
        Engine::Rosetta
    );
}

/// Obelisk's library, with a runtime that has D3DMetal's NGX.
fn with_ngx() -> tempfile::TempDir {
    let library = tempfile::tempdir().unwrap();
    let runtime = crate::voile::root(library.path()).join("current");
    for file in ["bin/wine", "lib/d3dmetal/x86_64-windows/nvngx.dll"] {
        fs::create_dir_all(runtime.join(file).parent().unwrap()).unwrap();
        fs::write(runtime.join(file), "").unwrap();
    }
    library
}

/// An installation that ships DLSS where Unreal's plugin keeps it.
fn with_dlss() -> tempfile::TempDir {
    let install = tempfile::tempdir().unwrap();
    let folder = install
        .path()
        .join("Engine/Plugins/Runtime/Nvidia/DLSS/Binaries/ThirdParty/Win64");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("NVNGX_DLSS.dll"), b"").unwrap();
    install
}

#[test]
fn dlss_on_metalfx_is_offered_and_kept_only_for_a_game_that_ships_dlss_on_rosetta_s_d3dmetal() {
    let library = with_ngx();
    let install = with_dlss();
    let on = Choices {
        dlss_on_metalfx: Some(true),
        ..Choices::default()
    };

    let view = choose(
        library.path(),
        OTHER,
        Install::new(install.path()),
        None,
        None,
        on.clone(),
    )
    .unwrap();
    assert!(view.dlss);
    assert!(view.settings.options.dlss_on_metalfx);
    assert_eq!(view.choices.dlss_on_metalfx, Some(true));

    // DXMT has none, nor does a game without DLSS, and neither has its
    // installation searched.
    let dxmt = Choices {
        graphics: Some(Graphics::Dxmt),
        ..on.clone()
    };
    let view = choose(
        library.path(),
        OTHER,
        Install::new(install.path()),
        None,
        None,
        dxmt,
    )
    .unwrap();
    assert!(!view.dlss);
    assert!(!view.settings.options.dlss_on_metalfx);
    assert_eq!(view.choices.dlss_on_metalfx, None);
    let plain = tempfile::tempdir().unwrap();
    let view = choose(
        library.path(),
        OTHER,
        Install::new(plain.path()),
        None,
        None,
        on.clone(),
    )
    .unwrap();
    assert!(!view.dlss);
    assert!(!view.settings.options.dlss_on_metalfx);
    assert_eq!(view.choices.dlss_on_metalfx, None);

    // Nor does compatibility mode, which drops it as it drops the backend's
    // other options.
    let compatibility = Choices {
        compatibility: true,
        ..on.clone()
    };
    let view = choose(
        library.path(),
        OTHER,
        Install::new(install.path()),
        None,
        None,
        compatibility,
    )
    .unwrap();
    assert!(!view.dlss);
    assert!(!view.settings.options.dlss_on_metalfx);
    assert_eq!(view.choices.dlss_on_metalfx, None);

    // Nor a runtime without D3DMetal's NGX.
    let without = tempfile::tempdir().unwrap();
    let view = choose(
        without.path(),
        OTHER,
        Install::new(install.path()),
        None,
        None,
        on,
    )
    .unwrap();
    assert!(!view.dlss);
    assert!(!view.settings.options.dlss_on_metalfx);
    assert_eq!(view.choices.dlss_on_metalfx, None);
}

#[test]
fn an_early_failure_turns_dlss_on_metalfx_off_until_the_player_turns_it_on_again() {
    let library = with_ngx();
    let install = with_dlss();
    let stopped = library.path().join("wine-42.game.dlss-on-metalfx-stopped");
    let on = Choices {
        dlss_on_metalfx: Some(true),
        arguments: Some("-dx12".into()),
        ..Choices::default()
    };
    choose(
        library.path(),
        OTHER,
        Install::new(install.path()),
        None,
        None,
        on.clone(),
    )
    .unwrap();
    let read = || {
        of_after_stop(
            library.path(),
            OTHER,
            Install::new(install.path()),
            None,
            None,
            &stopped,
        )
    };
    let view = read();
    assert!(!view.dlss_on_metalfx_stopped);
    assert!(view.settings.options.dlss_on_metalfx);

    // Reading tells, and only the launch keeps it.
    std::thread::sleep(std::time::Duration::from_millis(10));
    fs::write(&stopped, []).unwrap();
    let view = read();
    assert!(view.dlss_on_metalfx_stopped);
    assert!(!view.settings.options.dlss_on_metalfx);
    assert_eq!(view.choices.dlss_on_metalfx, None);
    assert_eq!(view.choices.arguments.as_deref(), Some("-dx12"));
    assert_eq!(load(library.path(), Install::new(install.path())), on);
    stop_dlss_on_metalfx(library.path(), Install::new(install.path()), &stopped);
    let kept = load(library.path(), Install::new(install.path()));
    assert_eq!(kept.dlss_on_metalfx, None);
    assert_eq!(kept.arguments.as_deref(), Some("-dx12"));
    assert!(read().dlss_on_metalfx_stopped);

    std::thread::sleep(std::time::Duration::from_millis(10));
    choose(
        library.path(),
        OTHER,
        Install::new(install.path()),
        None,
        None,
        on,
    )
    .unwrap();
    assert!(!read().dlss_on_metalfx_stopped);
    stop_dlss_on_metalfx(library.path(), Install::new(install.path()), &stopped);
    assert_eq!(
        load(library.path(), Install::new(install.path())).dlss_on_metalfx,
        Some(true)
    );
}
