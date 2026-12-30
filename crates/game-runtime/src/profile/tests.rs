use super::*;
use std::collections::HashSet;

fn of(game: Game<'_>, install: &Path) -> Profile {
    resolve(game, install).profile
}

/// The profile of `game` found by its id, in an installation that holds no
/// file of the table.
fn by_id(game: Game<'_>) -> Profile {
    of(game, Path::new("/nowhere"))
}

const ROCKET_LEAGUE: Game<'static> = Game::Epic {
    namespace: "9773aa1aa54f4f7b80e44bef04986cea",
    app_name: "Sugar",
};

const FALL_GUYS: Game<'static> = Game::Epic {
    namespace: "50118b7f954e450f8823df1614b24e80",
    app_name: "0a2d9f6403244d12969e11da6713137b",
};

#[test]
fn rocket_league_fall_guys_and_elden_ring_run_on_the_linux_engine_and_nothing_else_does() {
    assert_eq!(by_id(ROCKET_LEAGUE).engine, Engine::Linux);
    assert_eq!(
        by_id(ROCKET_LEAGUE).executable,
        Some("Binaries/Win64/RocketLeague_EAC.exe")
    );
    assert_eq!(by_id(FALL_GUYS).engine, Engine::Linux);
    assert_eq!(by_id(FALL_GUYS).graphics, Graphics::Dxmt);
    assert_eq!(
        by_id(FALL_GUYS).executable,
        Some("start_protected_game.exe")
    );
    assert_eq!(by_id(FALL_GUYS).minimum_voile, Some("v26.3.0-16"));
    let rocket_league_on_steam = by_id(Game::Steam { app_id: 252950 });
    assert_eq!(rocket_league_on_steam.engine, Engine::Linux);
    assert_eq!(rocket_league_on_steam.graphics, Graphics::Dxmt);
    assert_eq!(rocket_league_on_steam.executable, None);
    assert_eq!(rocket_league_on_steam.minimum_voile, Some("v26.3.0-18"));
    assert_eq!(by_id(Game::Steam { app_id: 1245620 }).engine, Engine::Linux);
    for other in [
        Game::Epic {
            namespace: "9773aa1aa54f4f7b80e44bef04986cea",
            app_name: "Other",
        },
        Game::Epic {
            namespace: "5a6d34ba28bc45d081d9311c3885feef",
            app_name: "Sugar",
        },
        Game::Steam { app_id: 1172470 },
        Game::Gog {
            product_id: "1245620",
        },
    ] {
        assert_eq!(by_id(other), Profile::default(), "{other:?}");
        assert_eq!(by_id(other).engine, Engine::Rosetta);
    }
}

#[test]
fn elden_ring_renders_through_d3dmetal_rocket_league_through_dxmt_and_others_through_d3dmetal() {
    assert_eq!(
        by_id(Game::Steam { app_id: 1245620 }).graphics,
        Graphics::D3DMetal
    );
    assert_eq!(by_id(ROCKET_LEAGUE).graphics, Graphics::Dxmt);
    assert_eq!(Profile::default().graphics, Graphics::D3DMetal);
    assert_eq!(Profile::default().options, GraphicsOptions::default());
}

#[test]
fn nightreign_runs_as_elden_ring_with_its_gamepads_served_through_steam_input() {
    let profile = by_id(Game::Steam { app_id: 2622380 });
    assert_eq!(profile.engine, Engine::Linux);
    assert_eq!(profile.graphics, Graphics::D3DMetal);
    assert_eq!(
        profile.variables.get("OBELISK_STEAM_INPUT").map(String::as_str),
        Some("1")
    );
    assert_eq!(profile.minimum_voile, Some("v26.3.0-28"));
}

#[test]
fn gta_v_legacy_uses_dxmt_on_both_stores_and_the_direct3d_12_games_keep_d3dmetal() {
    for legacy in [
        Game::Steam { app_id: 271590 },
        Game::Epic {
            namespace: "0584d2013f0149a791e7b9bad0eec102",
            app_name: "9d2d0eb64d5c44529cece33fe2a46482",
        },
    ] {
        assert_eq!(by_id(legacy).graphics, Graphics::Dxmt);
    }
    for app_id in [3240220, 1174180] {
        assert_eq!(by_id(Game::Steam { app_id }).graphics, Graphics::D3DMetal);
    }
}

#[test]
fn games_that_call_visual_cpp_stubs_prefer_only_the_affected_native_library() {
    for (app_id, library) in [(387990, "concrt140"), (2706370, "msvcp140_2")] {
        let profile = by_id(Game::Steam { app_id });
        assert_eq!(profile.dll_overrides.len(), 1, "{app_id}");
        assert_eq!(profile.dll_overrides[library], "n,b", "{app_id}");
        assert_eq!(profile.engine, Profile::default().engine);
        assert_eq!(profile.graphics, Profile::default().graphics);
    }
}

/// Every game of `profiles.json` as written there.
fn entries() -> Vec<serde_json::Map<String, serde_json::Value>> {
    let table: serde_json::Value = serde_json::from_str(TABLE).unwrap();
    table["games"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry.as_object().unwrap().clone())
        .collect()
}

#[test]
fn every_game_of_the_table_passes_the_checks_a_table_read_from_main_passes() {
    assert_eq!(PROFILES.entries().len(), entries().len());
}

/// A table entry Obelisk keeps, with `key` set to `value`, or removed
/// without one.
fn entry_with(key: &str, value: Option<serde_json::Value>) -> Option<Known> {
    let mut entry = serde_json::json!({
        "name": "A game",
        "note": "Why it runs so.",
        "steam": 42,
        "engine": "Linux",
        "graphics": "Dxmt",
        "executable": "Binaries/Win64/Game.exe",
        "variables": {"SteamDeck": "1"},
        "dll_overrides": {"xaudio2_7": "n,b"},
        "minimum_voile": "v26.3.0-16"
    });
    let fields = entry.as_object_mut().unwrap();
    match value {
        Some(value) => fields.insert(key.into(), value),
        None => fields.remove(key),
    };
    checked(entry)
}

#[test]
fn macos_s_game_mode_stays_off_only_for_a_game_whose_entry_says_so() {
    use serde_json::json;
    let helldivers = by_id(Game::Steam { app_id: 553850 });
    assert_eq!(helldivers.engine, Engine::Linux);
    assert_eq!(helldivers.graphics, Graphics::D3DMetal);
    assert!(!helldivers.game_mode);

    assert!(Profile::default().game_mode);
    assert!(by_id(ROCKET_LEAGUE).game_mode, "an entry that does not say");
    let off = entry_with("game_mode", Some(json!(false))).unwrap();
    assert_eq!(off.game_mode, Some(false));
}

#[test]
fn an_entry_that_sets_what_a_profile_may_not_is_left_out() {
    use serde_json::json;
    let kept = entry_with("gog", Some(json!("1207658924"))).unwrap();
    assert_eq!(kept.minimum_voile.as_deref(), Some("v26.3.0-16"));

    for (what, key, value) in [
        ("a key Obelisk does not read", "launcher", Some(json!("x"))),
        ("no note", "note", None),
        ("no id nor file", "steam", None),
        (
            "an Epic id with more",
            "epic",
            Some(json!({"namespace": "n", "app_name": "a", "id": "i"})),
        ),
        (
            "a forced experimental engine",
            "engine",
            Some(json!("Arm64")),
        ),
        (
            "the Steam bridge path",
            "variables",
            Some(json!({"WINEDLLPATH": "/tmp"})),
        ),
        (
            "the Windows account",
            "variables",
            Some(json!({"USER": "other"})),
        ),
        (
            "the Steam bridge",
            "dll_overrides",
            Some(json!({"lsteamclient": "n"})),
        ),
        ("an unknown engine", "engine", Some(json!("Windows"))),
        (
            "one of Obelisk's variables",
            "variables",
            Some(json!({"WINEPREFIX": "/tmp"})),
        ),
        (
            "a variable the macOS loader reads",
            "variables",
            Some(json!({"DYLD_INSERT_LIBRARIES": "/tmp/x.dylib"})),
        ),
        (
            "a variable the Linux loader reads",
            "variables",
            Some(json!({"LD_LIBRARY_PATH": "/tmp"})),
        ),
        (
            "a variable no shell names",
            "variables",
            Some(json!({"1A": "x"})),
        ),
        (
            "one of Obelisk's DLLs",
            "dll_overrides",
            Some(json!({"MSCOREE": "n"})),
        ),
        (
            "an unknown DLL mode",
            "dll_overrides",
            Some(json!({"xaudio2_7": "native"})),
        ),
        (
            "a program outside the installation",
            "executable",
            Some(json!("../Game.exe")),
        ),
        (
            "a program at an absolute path",
            "executable",
            Some(json!("/Applications/Game.exe")),
        ),
        (
            "a file outside the installation",
            "path",
            Some(json!("../Game.exe")),
        ),
        (
            "a release that is no version",
            "minimum_voile",
            Some(json!("latest")),
        ),
        (
            "a Game Mode that is no bool",
            "game_mode",
            Some(json!("off")),
        ),
    ] {
        assert!(entry_with(key, value).is_none(), "{what}");
    }
}

#[test]
fn no_two_games_of_the_table_share_a_storefront_s_name() {
    let mut names = HashSet::new();
    for known in PROFILES.entries() {
        let ids = [
            known.steam.map(|app_id| format!("steam {app_id}")),
            known
                .epic
                .as_ref()
                .map(|epic| format!("epic {}:{}", epic.namespace, epic.app_name)),
            known.gog.as_ref().map(|product| format!("gog {product}")),
        ];
        for id in ids.into_iter().flatten() {
            assert!(names.insert(id.clone()), "{id}");
        }
    }
}

#[test]
fn a_game_of_the_table_keeps_the_defaults_it_does_not_change_and_adds_its_arguments() {
    let known: &'static Known = Box::leak(Box::new(
        serde_json::from_str(
            r#"{
                "name": "A game",
                "note": "Why it runs so.",
                "steam": 42,
                "arguments": ["-dx11"],
                "variables": {"WINENCPU": "10"},
                "dll_overrides": {"xaudio2_7": "n,b"}
            }"#,
        )
        .unwrap(),
    ));
    let profile = known.profile();
    assert_eq!(profile.engine, Engine::Rosetta);
    assert_eq!(profile.graphics, Graphics::D3DMetal);
    assert_eq!(profile.variables["WINENCPU"], "10");
    assert_eq!(profile.dll_overrides["xaudio2_7"], "n,b");
    assert_eq!(profile.arguments, ["-dx11"]);
}

#[test]
fn a_file_of_the_table_is_inside_the_installation_and_only_one_game_holds_it() {
    const SHARED: [&str; 10] = [
        "start_protected_game.exe",
        "launcher.exe",
        "game.exe",
        "client.exe",
        "start.exe",
        "setup.exe",
        "play.exe",
        "crashreportclient.exe",
        "unitycrashhandler64.exe",
        "unitycrashhandler32.exe",
    ];
    let mut paths = HashSet::new();
    for path in PROFILES
        .entries()
        .iter()
        .filter_map(|known| known.path.as_deref())
    {
        let name = Path::new(path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_lowercase();
        assert!(!SHARED.contains(&name.as_str()), "{path}");
        assert!(paths.insert(path.to_lowercase()), "{path}");
    }
}

#[test]
fn a_game_is_found_by_its_storefront_s_id_first_then_by_a_file_of_its_installation() {
    let directory = tempfile::tempdir().unwrap();
    let install = directory.path();
    let fallout_4 = by_id(Game::Steam { app_id: 377160 });
    let gog = Game::Gog {
        product_id: "not in the table",
    };
    assert_eq!(of(gog, install), Profile::default());

    std::fs::write(install.join("Fallout4.exe"), "").unwrap();

    assert_eq!(of(gog, install), fallout_4);
    assert_eq!(
        of(Game::Steam { app_id: 1245620 }, install),
        by_id(Game::Steam { app_id: 1245620 })
    );
}

#[test]
fn the_named_games_are_the_ones_the_table_names_by_a_storefront_s_id() {
    let named: Vec<_> = named().collect();

    assert!(named.contains(&Game::Steam { app_id: 1245620 }));
    assert!(named.contains(&Game::Steam { app_id: 377160 }));
    assert!(named.contains(&Game::Steam { app_id: 252950 }));
    assert!(!named.contains(&Game::Steam { app_id: 1172470 }));
    assert!(named.contains(&ROCKET_LEAGUE));
}

#[test]
fn a_game_the_table_does_not_name_runs_on_the_linux_engine_when_its_installation_holds_easy_anti_cheat()
 {
    use crate::{
        easy_anti_cheat::tests::{protect, write},
        pe::tests::Fixture,
    };
    let directory = tempfile::tempdir().unwrap();
    let install = directory.path();
    protect(install, "Game", "start_protected_game.exe", "eldenring.exe");
    write(
        install,
        "Game/eldenring.exe",
        &Fixture::importing(&["d3d12.dll", "dxgi.dll"]).bytes(),
    );
    let other = Game::Steam { app_id: 42 };

    assert_eq!(
        of(other, install),
        Profile {
            engine: Engine::Linux,
            graphics: Graphics::D3DMetal,
            bootstrapper: Some("Game/start_protected_game.exe".into()),
            ..Profile::default()
        }
    );
    assert_eq!(known(other, install), None);
}

#[test]
fn the_table_s_entry_for_a_game_wins_over_its_easy_anti_cheat_whose_bootstrapper_it_keeps() {
    let directory = tempfile::tempdir().unwrap();
    let install = directory.path();
    crate::easy_anti_cheat::tests::protect(
        install,
        "Game",
        "start_protected_game.exe",
        "eldenring.exe",
    );
    for game in [
        Game::Steam { app_id: 1245620 },
        Game::Steam { app_id: 377160 },
    ] {
        assert_eq!(
            of(game, install),
            Profile {
                bootstrapper: Some("Game/start_protected_game.exe".into()),
                ..by_id(game)
            }
        );
    }
    assert_eq!(
        of(Game::Steam { app_id: 377160 }, install).engine,
        Engine::Rosetta
    );
}

#[test]
fn the_engine_alone_is_the_profile_s_and_only_an_untabled_installation_is_searched_for_its_anti_cheat()
 {
    let directory = tempfile::tempdir().unwrap();
    let protected = directory.path().join("protected");
    crate::easy_anti_cheat::tests::protect(
        &protected,
        "Game",
        "start_protected_game.exe",
        "eldenring.exe",
    );
    let other = Game::Steam { app_id: 42 };
    let fallout_4 = Game::Steam { app_id: 377160 };

    for game in [ROCKET_LEAGUE, FALL_GUYS, fallout_4, other] {
        assert_eq!(
            engine(game, Path::new("/nowhere")),
            by_id(game).engine,
            "{game:?}"
        );
    }
    assert_eq!(engine(other, &protected), Engine::Linux);
    assert_eq!(engine(other, &protected), of(other, &protected).engine);
    let bare = directory.path().join("bare");
    std::fs::create_dir(&bare).unwrap();
    assert_eq!(engine(other, &bare), Engine::Rosetta);
    // The table wins over the installation's Easy Anti-Cheat.
    assert_eq!(engine(fallout_4, &protected), Engine::Rosetta);
    assert_eq!(
        engine(fallout_4, &protected),
        of(fallout_4, &protected).engine
    );
}

#[test]
fn process_rules_require_store_identity_and_safe_fields() {
    let entry = |processes: serde_json::Value| {
        serde_json::json!({
            "name":"Test", "note":"fixture", "steam": 42, "processes": processes
        })
    };
    let rule = |path: &str, flag: &str| {
        entry(serde_json::json!({
            "rules":[{"path_suffix":path, "arguments":[flag]}]
        }))
    };
    let mut valid = rule("Vendor/App.exe", "--use-gl=angle");
    assert!(checked(valid.clone()).is_some());
    valid["path"] = "App.exe".into();
    assert!(checked(valid).is_none());
    for path in [
        "",
        "x",
        "Vendor/.exe",
        "../Game.exe",
        "/Game.exe",
        "C:/Game.exe",
        "x\ty.exe",
        "x\nGame.exe",
    ] {
        assert!(checked(rule(path, "--test")).is_none(), "{path:?}");
    }
    for flag in ["", "bad", "-x\t", "--foo bar", "-x\nNew.exe", "--x=\""] {
        assert!(checked(rule("App.exe", flag)).is_none(), "{flag:?}");
    }
    for invalid in [
        serde_json::json!({}),
        serde_json::json!({"epic_parent":"Test.exe"}),
        serde_json::json!({"epic_updater":"Vendor/Launcher.exe"}),
        serde_json::json!({"agility_sdk":"../Test.exe"}),
        serde_json::json!({"rules":[{"path_suffix":"App.exe","graphics":"D3DMetal"}]}),
        serde_json::json!({"rules":[{"path_suffix":"App.exe","graphics":"Dxmt"},
                                    {"path_suffix":"app.exe","graphics":"WineD3D"}]}),
    ] {
        assert!(checked(entry(invalid)).is_none());
    }
    for key in [
        "WINE_OBELISK_PROCESSES",
        "WINE_OBELISK_AGILITY",
        "WINE_OBELISK_EPIC_APP",
        "WINE_OBELISK_EPIC_SIGNAL",
        "WINE_OBELISK_EPIC_UPDATER",
    ] {
        assert!(!variable_allowed(key));
    }
}

#[test]
fn gta_v_enhanced_shares_the_game_rules_but_only_epic_manages_its_parent_and_updater() {
    let steam = by_id(Game::Steam { app_id: 3240220 }).processes.unwrap();
    let epic = by_id(Game::Epic {
        namespace: "b0cd075465c44f87be3b505ac04a2e46",
        app_name: "8769e24080ea413b8ebca3f1b8c50951",
    })
    .processes
    .unwrap();
    assert_eq!(
        steam.table(Rendering::PerProcess),
        epic.table(Rendering::PerProcess)
    );
    assert_eq!(steam.agility_sdk, epic.agility_sdk);
    assert!(steam.epic_parent.is_none());
    assert!(steam.epic_updater().is_none());
    assert_eq!(epic.epic_parent.as_deref(), Some(Path::new("PlayGTAV.exe")));
    assert_eq!(
        epic.epic_updater().as_deref(),
        Some(r"\Rockstar Games\Launcher\Launcher.exe")
    );
}

#[test]
fn gta_v_enhanced_rules_are_not_selected_by_filename_or_other_ids() {
    let install = tempfile::tempdir().unwrap();
    for file in ["PlayGTAV.exe", "Launcher.exe", "GTA5_Enhanced.exe"] {
        std::fs::write(install.path().join(file), "").unwrap();
    }
    for game in [
        Game::Steam { app_id: 271590 },
        Game::Steam { app_id: 42 },
        Game::Epic {
            namespace: "0584d2013f0149a791e7b9bad0eec102",
            app_name: "9d2d0eb64d5c44529cece33fe2a46482",
        },
        Game::Epic {
            namespace: "wrong",
            app_name: "8769e24080ea413b8ebca3f1b8c50951",
        },
        Game::Epic {
            namespace: "b0cd075465c44f87be3b505ac04a2e46",
            app_name: "wrong",
        },
        Game::Added { id: "local" },
        ROCKET_LEAGUE,
    ] {
        assert!(of(game, install.path()).processes.is_none(), "{game:?}");
    }
}

#[test]
fn rockstar_games_share_the_launcher_but_not_the_game_switches_or_sdk() {
    let rdr = by_id(Game::Steam { app_id: 1174180 }).processes.unwrap();
    let gta = by_id(Game::Steam { app_id: 3240220 }).processes.unwrap();
    let rdr_table = rdr
        .table(Rendering::PerProcess)
        .expect("RDR2 process rules");
    let gta_table = gta.table(Rendering::PerProcess).expect("GTA process rules");
    assert!(rdr_table.lines().take(2).eq(gta_table.lines().take(2)));
    assert!(rdr_table.ends_with("\\RDR2.exe\t\t-sgadriver=d3d12"));
    assert!(!rdr.requires_support());
    assert!(!gta_table.contains("sgadriver"));
    let compatible = rdr
        .table(Rendering::Compatibility)
        .expect("switches still apply");
    assert!(!compatible.contains("wined3d"));
    assert!(compatible.contains("-sgadriver=d3d12"));
}

#[test]
fn steam_defaults_do_not_match_another_store_or_a_similarly_named_program() {
    let install = tempfile::tempdir().unwrap();
    for file in [
        "Launcher.exe",
        "RDR2.exe",
        "OuterWilds.exe",
        "Tower Wizard.exe",
        "wwm.exe",
    ] {
        std::fs::write(install.path().join(file), "").unwrap();
    }
    for game in [
        Game::Steam { app_id: 42 },
        Game::Gog {
            product_id: "1174180",
        },
        Game::Added { id: "local" },
    ] {
        assert_eq!(of(game, install.path()), Profile::default());
    }
    for app_id in [753640, 3564740, 281990, 505460, 298110] {
        assert_eq!(
            by_id(Game::Steam { app_id }),
            Profile {
                graphics: Graphics::Dxmt,
                ..Profile::default()
            }
        );
    }
    for app_id in [2694490, 238960, 244210, 374320, 1888160, 976730] {
        assert_eq!(
            by_id(Game::Steam { app_id }),
            Profile::default(),
            "{app_id}"
        );
    }
}

#[test]
fn cyberpunk_limits_wine_on_both_stores_but_leaves_the_bonus_content_alone() {
    let epic = |app_name| Game::Epic {
        namespace: "77f2b98e2cef40c8a7437518bf420e47",
        app_name,
    };
    let steam = by_id(Game::Steam { app_id: 1091500 });
    assert_eq!(steam.variables["WINENCPU"], "10");
    assert_eq!(by_id(epic("Ginger")), steam);
    assert_eq!(
        by_id(epic("81ed1e946da54050af4b3be7774ea038")),
        Profile::default()
    );
}

#[test]
fn conditional_settings_require_a_matching_action_and_safe_paths() {
    use serde_json::json;
    for (key, value) in [
        ("replace_only", json!("../launcher.exe")),
        ("arguments_unless", json!(["-dx11 -dx12"])),
        ("arguments_unless", json!([""])),
        ("hide_avx", json!(true)), // the fixture selects Linux
    ] {
        assert!(entry_with(key, Some(value)).is_none());
    }
    for (field, value) in [
        ("replace_only", json!("Launcher.exe")),
        ("arguments_unless", json!(["-dx11"])),
    ] {
        let mut entry = json!({"name":"Example", "steam":42, "note":"fixture"});
        entry[field] = value;
        assert!(checked(entry).is_none());
    }
    assert!(!variable_allowed("ROSETTA_ADVERTISE_AVX"));
}
