use game_runtime::protocol::{Event, Failure};
use obelisk_steam_native::{host, native};

fn main() {
    let code = run();
    // SAFETY: process exit owns the native engine's teardown. No unverified
    // private C++ shutdown/destructor ABI is invoked after Rust cleanup.
    unsafe { libc::_exit(code) }
}
fn run() -> i32 {
    if native::disable_core_dumps().is_err() || native::translated() {
        return 2;
    }
    let args: Vec<_> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("process-identity") => return process_identity(args.get(2)),
        Some("supervise") => return supervise(),
        Some("epic-supervise") => return epic_supervise(),
        Some("gog-supervise") => return gog_supervise(),
        Some("xbox-supervise") => return xbox_supervise(),
        Some("added-supervise") => return added_supervise(),
        Some(game_runtime::supervisor::exec::SUBCOMMAND) => {
            // It returns only when this helper did not become the game.
            let _ = game_runtime::supervisor::exec::game_exec(std::io::stdin().lock());
            return 1;
        }
        _ => {}
    }
    let Ok(mut output) = host::event_pipe() else {
        return 2;
    };
    let result = match args.get(1).map(String::as_str) {
        // Offline packaging validation: load pinned libraries and resolve the
        // engine factories only. No global user, credentials or network login.
        Some("verify-runtime") if args.len() == 3 => {
            Some(obelisk_steam_native::abi::Engine::open(args[2].as_ref()).map(|_| ()))
        }
        Some("engine") if args.len() == 6 && args[5] == "-nofriendsui" => args[3]
            .parse::<u32>()
            .ok()
            .map(|app| host::serve(args[2].as_ref(), app, &args[4], &mut output)),
        _ => None,
    };
    match result {
        Some(Ok(())) => 0,
        _ => {
            let _ = host::emit(
                &mut output,
                &Event::Failed {
                    reason: Failure::Engine,
                },
            );
            1
        }
    }
}

fn process_identity(argument: Option<&String>) -> i32 {
    let Some(pid) = argument.and_then(|s| s.parse::<u32>().ok()) else {
        return 2;
    };
    let identity = native::process_identity(pid);
    if identity.is_none() && !native::process_is_absent(pid) {
        return 1;
    }
    use std::io::Write;
    let mut output = std::io::stdout().lock();
    let written = serde_json::to_writer(&mut output, &identity).is_ok()
        && output.write_all(b"\n").is_ok()
        && output.flush().is_ok();
    i32::from(!written)
}

/// Process inspection for a supervisor: a missing identity is absence only
/// when the kernel confirms it; otherwise it is uncertainty.
fn inspect(
    pid: u32,
) -> Result<Option<game_runtime::supervisor::Identity>, game_runtime::supervisor::Error> {
    let value = native::process_identity(pid);
    if value.is_none() && !native::process_is_absent(pid) {
        return Err(game_runtime::supervisor::Error::Unavailable);
    }
    Ok(value)
}

fn supervise() -> i32 {
    let served = native::detach_supervisor().is_ok()
        && game_runtime::steam::serve(
            std::io::stdin().lock(),
            native::Acknowledgement::new(),
            inspect,
        )
        .is_ok();
    i32::from(!served)
}

fn epic_supervise() -> i32 {
    let served = native::detach_supervisor().is_ok()
        && game_runtime::epic::serve(
            std::io::stdin().lock(),
            native::Acknowledgement::new(),
            inspect,
        )
        .is_ok();
    i32::from(!served)
}

fn gog_supervise() -> i32 {
    let served = native::detach_supervisor().is_ok()
        && game_runtime::gog::serve(
            std::io::stdin().lock(),
            native::Acknowledgement::new(),
            inspect,
        )
        .is_ok();
    i32::from(!served)
}

/// Supervises an Added program's Game session, which no storefront signs in.
fn added_supervise() -> i32 {
    let served = native::detach_supervisor().is_ok()
        && game_runtime::added::serve(
            std::io::stdin().lock(),
            native::Acknowledgement::new(),
            inspect,
        )
        .is_ok();
    i32::from(!served)
}

fn xbox_supervise() -> i32 {
    let served = native::detach_supervisor().is_ok()
        && game_runtime::xbox::serve(
            std::io::stdin().lock(),
            native::Acknowledgement::new(),
            inspect,
        )
        .is_ok();
    i32::from(!served)
}
