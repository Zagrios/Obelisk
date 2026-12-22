use super::*;

/// A crash: the game stopped by itself, early.
const CRASHED: End = End {
    started: true,
    seconds: 40,
    exit_code: Some(0),
    exit_signal: None,
    ended_by_obelisk: false,
};

/// The player quit the game in its own menus after an hour.
const QUIT: End = End {
    seconds: 3600,
    ..CRASHED
};

/// The player stopped the game from Obelisk.
const STOPPED: End = End {
    ended_by_obelisk: true,
    ..QUIT
};

const GAME: Program = Program {
    x86_64: true,
    direct3d12_only: false,
    linux_runs: true,
};

fn run(engine: Engine, graphics: Graphics, end: End) -> Run {
    Run {
        engine,
        graphics,
        render_percent: 100,
        program: Some(GAME),
        prerequisites_ran: true,
        end,
    }
}

fn found(log: &str, run: &Run) -> Option<Finding> {
    find(log, run, |_| false)
}

#[test]
fn a_healthy_run_s_usual_errors_explain_nothing() {
    let log = include_str!("healthy.log");
    for engine in [Engine::Rosetta, Engine::Linux] {
        for graphics in [Graphics::D3DMetal, Graphics::Dxmt] {
            assert_eq!(found(log, &run(engine, graphics, CRASHED)), None);
        }
    }
}

#[test]
fn a_missing_dll_runs_the_prerequisites_again_on_rosetta() {
    let log = include_str!("missing-dll.log");
    let rosetta = run(Engine::Rosetta, Graphics::D3DMetal, CRASHED);
    assert_eq!(
        found(log, &rosetta),
        Some(Finding {
            cause: Cause::MissingDll {
                dll: "msvcp140.dll".into()
            },
            fix: Some(Fix::Prerequisites),
        })
    );

    let arm64 = run(Engine::Arm64, Graphics::Dxmt, CRASHED);
    assert_eq!(found(log, &arm64).unwrap().fix, Some(Fix::Prerequisites));

    // The Linux engine's prefix keeps its prerequisites, as does a prefix
    // without any.
    let linux = run(Engine::Linux, Graphics::Dxmt, CRASHED);
    assert_eq!(found(log, &linux).unwrap().fix, None);
    let none_ran = Run {
        prerequisites_ran: false,
        ..rosetta.clone()
    };
    assert_eq!(found(log, &none_ran).unwrap().fix, None);

    // A DLL the runtime carries comes back at the next launch by itself.
    assert_eq!(find(log, &rosetta, |dll| dll == "msvcp140.dll"), None);
    // A game that ran on after a helper missed a DLL did not fail on it.
    assert_eq!(
        found(log, &run(Engine::Rosetta, Graphics::D3DMetal, QUIT)),
        None
    );
}

#[test]
fn an_illegal_instruction_on_rosetta_moves_the_game_to_the_linux_engine() {
    let log = include_str!("illegal-instruction.log");
    let rosetta = run(Engine::Rosetta, Graphics::D3DMetal, QUIT);
    assert_eq!(
        found(log, &rosetta),
        Some(Finding {
            cause: Cause::IllegalInstruction,
            fix: Some(Fix::Engine {
                engine: Engine::Linux
            }),
        })
    );

    // Not a program the Linux engine runs, nor a game on it already.
    let program = Program {
        linux_runs: false,
        ..GAME
    };
    let other = Run {
        program: Some(program),
        ..rosetta
    };
    assert_eq!(found(log, &other).unwrap().fix, None);
    let linux = run(Engine::Linux, Graphics::Dxmt, QUIT);
    assert_eq!(found(log, &linux).unwrap().fix, None);

    // ntdll's own line, when no debugger handled it.
    let ntdll = "0144:err:seh:NtRaiseException Unhandled exception code c000001d flags 0 addr 0x1412a6c10\n";
    assert_eq!(
        found(ntdll, &linux).map(|finding| finding.cause),
        Some(Cause::IllegalInstruction)
    );
}

#[test]
fn a_removed_device_switches_the_graphics_backend() {
    let log = include_str!("device-removed.log");
    let d3dmetal = run(Engine::Linux, Graphics::D3DMetal, CRASHED);
    assert_eq!(
        found(log, &d3dmetal),
        Some(Finding {
            cause: Cause::DeviceRemoved,
            fix: Some(Fix::Graphics {
                graphics: Graphics::Dxmt
            }),
        })
    );
    let dxmt = run(Engine::Linux, Graphics::Dxmt, CRASHED);
    assert_eq!(
        found(log, &dxmt).unwrap().fix,
        Some(Fix::Graphics {
            graphics: Graphics::D3DMetal
        })
    );

    // DXMT has no Direct3D 12 to give a game that needs it.
    let direct3d12 = Run {
        program: Some(Program {
            direct3d12_only: true,
            ..GAME
        }),
        ..d3dmetal
    };
    assert_eq!(found(log, &direct3d12).unwrap().fix, None);
}

#[test]
fn a_removed_device_the_game_survived_explains_nothing() {
    let log = include_str!("device-removed.log");
    for graphics in [Graphics::D3DMetal, Graphics::Dxmt] {
        assert_eq!(found(log, &run(Engine::Linux, graphics, QUIT)), None);
    }
}

#[test]
fn stopping_a_game_from_obelisk_explains_nothing() {
    for log in [
        include_str!("device-removed.log"),
        include_str!("illegal-instruction.log"),
        include_str!("missing-dll.log"),
    ] {
        for engine in [Engine::Rosetta, Engine::Linux] {
            assert_eq!(found(log, &run(engine, Graphics::D3DMetal, STOPPED)), None);
        }
    }
}

#[test]
fn running_out_of_memory_lowers_the_render_resolution_where_the_engine_offers_one() {
    let log = include_str!("out-of-memory.log");
    let linux = run(Engine::Linux, Graphics::Dxmt, CRASHED);
    assert_eq!(
        found(log, &linux),
        Some(Finding {
            cause: Cause::OutOfMemory,
            fix: Some(Fix::RenderPercent { percent: 75 }),
        })
    );
    let lowered = Run {
        render_percent: 75,
        ..linux.clone()
    };
    assert_eq!(
        found(log, &lowered).unwrap().fix,
        Some(Fix::RenderPercent { percent: 50 })
    );
    let lowest = Run {
        render_percent: 50,
        ..linux
    };
    assert_eq!(found(log, &lowest).unwrap().fix, None);
    let rosetta = run(Engine::Rosetta, Graphics::Dxmt, CRASHED);
    assert_eq!(found(log, &rosetta).unwrap().fix, None);
    let neptune = "neptune: out of memory\n";
    assert_eq!(
        found(neptune, &rosetta).map(|finding| finding.cause),
        Some(Cause::OutOfMemory)
    );
}

#[test]
fn direct3d_12_on_dxmt_switches_to_d3dmetal() {
    let switched = Some(Finding {
        cause: Cause::Direct3D12,
        fix: Some(Fix::Graphics {
            graphics: Graphics::D3DMetal,
        }),
    });
    let rosetta = run(Engine::Rosetta, Graphics::Dxmt, CRASHED);
    assert_eq!(
        found(include_str!("direct3d12-dxmt.log"), &rosetta),
        switched
    );
    let linux = run(Engine::Linux, Graphics::Dxmt, CRASHED);
    assert_eq!(
        found(include_str!("direct3d12-neptune.log"), &linux),
        switched
    );

    // A program that imports only Direct3D 12 needs no line to tell.
    let direct3d12 = Run {
        program: Some(Program {
            direct3d12_only: true,
            ..GAME
        }),
        ..rosetta.clone()
    };
    assert_eq!(found(include_str!("healthy.log"), &direct3d12), switched);

    // D3DMetal renders it already, or the game fell back on Direct3D 11.
    let d3dmetal = run(Engine::Linux, Graphics::D3DMetal, CRASHED);
    assert_eq!(
        found(include_str!("direct3d12-neptune.log"), &d3dmetal),
        None
    );
    let fell_back = run(Engine::Linux, Graphics::Dxmt, QUIT);
    assert_eq!(
        found(include_str!("direct3d12-neptune.log"), &fell_back),
        None
    );
    // D3DMetal runs no 32-bit program.
    let x86 = Run {
        program: Some(Program {
            x86_64: false,
            ..GAME
        }),
        ..rosetta
    };
    assert_eq!(
        found(include_str!("direct3d12-dxmt.log"), &x86)
            .unwrap()
            .fix,
        None
    );
}

#[test]
fn an_unhandled_exception_wins_over_what_led_to_it() {
    let log = [
        include_str!("out-of-memory.log"),
        include_str!("device-removed.log"),
        include_str!("illegal-instruction.log"),
    ]
    .concat();
    let linux = run(Engine::Linux, Graphics::Dxmt, CRASHED);
    assert_eq!(
        found(&log, &linux).map(|finding| finding.cause),
        Some(Cause::IllegalInstruction)
    );
    let without = [
        include_str!("out-of-memory.log"),
        include_str!("device-removed.log"),
    ]
    .concat();
    assert_eq!(
        found(&without, &linux).map(|finding| finding.cause),
        Some(Cause::OutOfMemory)
    );
}

#[test]
fn a_finding_is_kept_beside_the_log_for_its_installation_until_its_next_launch() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("wine-42.log");
    fs::write(&log, include_str!("missing-dll.log")).unwrap();
    let config = Config {
        runtime: folder.path().join("runtime"),
        prefix: folder.path().join("prefix"),
        log: log.clone(),
        fsr4: None,
        settings: crate::launch_settings::Settings::default(),
    };
    let (install, other) = (Path::new("/Games/Game"), Path::new("/Games/Game (beta)"));

    record(&config, install, None, CRASHED);
    // No prerequisite ran in this prefix: nothing to run again.
    assert_eq!(
        read(&log, install),
        Some(Finding {
            cause: Cause::MissingDll {
                dll: "msvcp140.dll".into()
            },
            fix: None,
        })
    );
    assert!(folder.path().join("wine-42.Game.finding.json").is_file());
    // Another version of the game ran nothing wrong.
    assert_eq!(read(&log, other), None);
    forget(&log, other);
    assert!(read(&log, install).is_some());

    forget(&log, install);
    assert_eq!(read(&log, install), None);
    // A run the player stopped takes the last finding with it.
    record(&config, install, None, CRASHED);
    record(&config, install, None, STOPPED);
    assert_eq!(read(&log, install), None);
}

#[test]
fn only_the_end_of_a_long_log_is_read_from_a_whole_line() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("wine-42.log");
    let early =
        "wine: Unhandled illegal instruction at address 0 (thread 0144), starting debugger...\n";
    let filler = "x".repeat(99) + "\n";
    let text = early.to_owned() + &filler.repeat(TAIL_BYTES as usize / 100 + 1) + "last\n";
    fs::write(&log, text).unwrap();

    let tail = tail(&log).unwrap();

    assert!(!tail.contains("illegal"));
    assert!(tail.starts_with(&filler));
    assert!(tail.ends_with("last\n"));
}

#[test]
fn a_quick_quit_is_no_failure_but_a_crash_a_signal_or_no_start_is() {
    let quit = End {
        seconds: 40,
        ..QUIT
    };
    // A quick quit, with or without Obelisk, is no failure.
    assert!(!quit.failed_within(180));
    assert!(!STOPPED.failed_within(180));
    for failed in [
        End {
            exit_code: Some(1),
            ..quit
        },
        End {
            exit_code: None,
            exit_signal: Some(11),
            ..quit
        },
        End {
            started: false,
            ..quit
        },
    ] {
        assert!(failed.failed_within(180));
        assert!(!failed.failed_within(40));
        assert!(
            !End {
                ended_by_obelisk: true,
                ..failed
            }
            .failed_within(180)
        );
    }
}
