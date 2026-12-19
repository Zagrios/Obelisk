//! Why a Windows game's last run went wrong, when its log says so plainly
//! enough to name a fix. Once the game exits, its Game session reads the end
//! of the game's log against a few markers that voile-wine, DXMT and Neptune
//! write, and keeps what it found beside the log, for the installation that
//! ran, where the page of that installation reads it until its next launch.
//! A finding names at most one fix, always one of the player's own: a launch
//! setting, or the prerequisites run again. A run the player ended from
//! Obelisk explains nothing: stopping a game tears down what it renders with,
//! which Neptune logs as a lost device.
use crate::wine::{Config, Engine, Graphics};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

/// How much of the end of the log is read.
const TAIL_BYTES: u64 = 1024 * 1024;
/// A game that stopped by itself sooner than this failed, whatever its exit
/// code: through steam.exe or the Linux engine's launcher, a crashed game
/// often exits 0.
const SHORT_RUN_SECONDS: u64 = 120;
/// The lower render resolutions an out-of-memory finding offers, in order.
const LOWER_RENDER_PERCENTS: [u32; 2] = [75, 50];

/// What a game's last run went wrong on, and what may fix it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub cause: Cause,
    pub fix: Option<Fix>,
}

/// What the log says went wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cause", rename_all = "snake_case")]
pub enum Cause {
    /// Wine found no `dll` that the game, or one of its DLLs, imports.
    MissingDll { dll: String },
    /// The game ran an instruction its engine's translator does not have.
    IllegalInstruction,
    /// The Linux engine's render server went away under the game.
    DeviceRemoved,
    /// Wine or Neptune could not get the memory the game asked for.
    OutOfMemory,
    /// The game asked DXMT for Direct3D 12, which it does not have.
    Direct3D12,
}

/// The player's choice that may fix it, applied from the next launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "fix", rename_all = "snake_case")]
pub enum Fix {
    /// The prefix runs its prerequisites again.
    Prerequisites,
    Graphics {
        graphics: Graphics,
    },
    /// The game moves to `engine`, and to that engine's Wine prefix.
    Engine {
        engine: Engine,
    },
    RenderPercent {
        percent: u32,
    },
}

/// How a run ended, as its Game session saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct End {
    /// The game ran: Obelisk saw its program start.
    pub started: bool,
    pub seconds: u64,
    pub exit_code: Option<i32>,
    pub exit_signal: Option<i32>,
    pub ended_by_obelisk: bool,
}

impl End {
    /// Whether the game failed by itself within `seconds`: it did not start,
    /// or it ended on a signal or with an error. A player's quit is no
    /// failure, however soon. `failed` counts a short clean run too, as a
    /// finding still needs a cause to name; here nothing would back it.
    pub(crate) fn failed_within(&self, seconds: u64) -> bool {
        !self.ended_by_obelisk
            && self.seconds < seconds
            && (!self.started
                || self.exit_signal.is_some()
                || self.exit_code.is_some_and(|code| code != 0))
    }

    /// Whether the game stopped by itself, early or not cleanly.
    fn failed(&self) -> bool {
        !self.started
            || self.exit_signal.is_some()
            || self.exit_code.is_some_and(|code| code != 0)
            || self.seconds < SHORT_RUN_SECONDS
    }
}

/// What the run ran, beside its log.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    engine: Engine,
    graphics: Graphics,
    render_percent: u32,
    /// The started program, when it could be read.
    program: Option<Program>,
    /// Its prefix ran prerequisites, which can run again.
    prerequisites_ran: bool,
    end: End,
}

/// What the started program is, as the fixes ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Program {
    x86_64: bool,
    /// It imports Direct3D 12 without Direct3D 11, so no DXMT renders it.
    direct3d12_only: bool,
    /// The Linux engine runs it.
    linux_runs: bool,
}

impl Program {
    fn of(path: &Path) -> Option<Self> {
        let program = crate::pe::Program::open(path)?;
        let imports = program.imports();
        let imported = |dll: &str| imports.iter().any(|import| import == dll);
        Some(Self {
            x86_64: program.machine() == crate::pe::Machine::X86_64,
            direct3d12_only: imported("d3d12.dll") && !imported("d3d11.dll"),
            linux_runs: Engine::Linux.runs(path),
        })
    }
}

/// Explains the run of `config`'s game, installed in `install`, that just
/// ended, which started `program`, and keeps the finding beside its log; a
/// run it cannot explain leaves none.
pub(crate) fn record(config: &Config, install: &Path, program: Option<&Path>, end: End) {
    let path = crate::diagnostics::finding(&config.log, install);
    let run = Run {
        engine: config.settings.engine,
        graphics: config.settings.graphics,
        render_percent: config.settings.render_percent,
        program: program.and_then(Program::of),
        prerequisites_ran: crate::wine::prerequisites_ran(config),
        end,
    };
    let finding = tail(&config.log)
        .ok()
        .and_then(|log| find(&log, &run, |dll| crate::wine::carries(config, dll)));
    match finding.and_then(|finding| serde_json::to_vec(&finding).ok()) {
        Some(bytes) => {
            let _ = obelisk_core::write_atomic(&path, &bytes);
        }
        None => forget(&config.log, install),
    }
}

/// The finding kept beside `log` for the installation in `install`, until
/// it launches again.
pub fn read(log: &Path, install: &Path) -> Option<Finding> {
    let bytes = fs::read(crate::diagnostics::finding(log, install)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Forgets the finding kept beside `log` for the installation in `install`:
/// it launches again, its player applied the fix, or it is uninstalled.
pub fn forget(log: &Path, install: &Path) {
    let _ = fs::remove_file(crate::diagnostics::finding(log, install));
}

/// The end of `log`, from its first whole line.
fn tail(log: &Path) -> std::io::Result<String> {
    let mut file = fs::File::open(log)?;
    let start = file.metadata()?.len().saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(match text.split_once('\n') {
        Some((_, whole)) if start > 0 => whole.to_owned(),
        _ => text.into_owned(),
    })
}

/// What `log`, the end of `run`'s log, says went wrong. `carried` tells the
/// DLLs the runtime carries, whose missing placeholders the next launch puts
/// back by itself. An illegal instruction counts on any run the player did
/// not end; the other markers can be a failure the game survives, and count
/// only on a run that failed.
fn find(log: &str, run: &Run, carried: impl Fn(&str) -> bool) -> Option<Finding> {
    if run.end.ended_by_obelisk {
        return None;
    }
    let lines = || log.lines();
    let failed = run.end.failed();
    let cause = if lines().any(illegal_instruction) {
        Cause::IllegalInstruction
    } else if failed
        && let Some(dll) = lines()
            .filter_map(crate::wine::dll_not_found)
            .find(|dll| !carried(dll))
    {
        Cause::MissingDll { dll }
    } else if failed
        && run.graphics == Graphics::Dxmt
        && (lines().any(direct3d12_refused) || run.program.is_some_and(|p| p.direct3d12_only))
    {
        Cause::Direct3D12
    } else if failed && lines().any(out_of_memory) {
        Cause::OutOfMemory
    } else if failed && lines().any(device_removed) {
        Cause::DeviceRemoved
    } else {
        return None;
    };
    let fix = fix(&cause, run);
    Some(Finding { cause, fix })
}

/// The fix `run` can take for `cause`: only a change the engine offers, and
/// never one that leaves the game without its Direct3D.
fn fix(cause: &Cause, run: &Run) -> Option<Fix> {
    let offer = crate::launch_settings::offer(run.engine);
    let x86_64 = run.program.is_none_or(|program| program.x86_64);
    let direct3d12_only = run.program.is_some_and(|program| program.direct3d12_only);
    match cause {
        // Only the prefixes of Wine for macOS forget their prerequisites.
        Cause::MissingDll { .. } => {
            (run.engine != Engine::Linux && run.prerequisites_ran).then_some(Fix::Prerequisites)
        }
        // FEX translates some instructions Rosetta lacks. A game on the Linux
        // engine runs there for its anti-cheat, which Rosetta's Wine would not
        // pass, and never moves back.
        Cause::IllegalInstruction => (run.engine == Engine::Rosetta
            && run.program.is_some_and(|program| program.linux_runs))
        .then_some(Fix::Engine {
            engine: Engine::Linux,
        }),
        Cause::DeviceRemoved => {
            let other = match run.graphics {
                Graphics::D3DMetal => Graphics::Dxmt,
                Graphics::Dxmt => Graphics::D3DMetal,
            };
            let renders = match other {
                Graphics::Dxmt => !direct3d12_only,
                Graphics::D3DMetal => x86_64,
            };
            (offer.graphics(other).is_some() && renders)
                .then_some(Fix::Graphics { graphics: other })
        }
        Cause::OutOfMemory => LOWER_RENDER_PERCENTS
            .into_iter()
            .find(|percent| *percent < run.render_percent && offer.offers_render_percent(*percent))
            .map(|percent| Fix::RenderPercent { percent }),
        Cause::Direct3D12 => {
            (offer.graphics(Graphics::D3DMetal).is_some() && x86_64).then_some(Fix::Graphics {
                graphics: Graphics::D3DMetal,
            })
        }
    }
}

/// kernelbase's message as it starts the debugger, winedbg's, or ntdll's
/// when no debugger handles it.
fn illegal_instruction(line: &str) -> bool {
    line.contains("Unhandled illegal instruction")
        || line.starts_with("Unhandled exception: illegal instruction")
        || line.contains(":err:seh:NtRaiseException Unhandled exception code c000001d ")
}

/// Neptune's guest, once the render server closed its connection or its ring
/// reads as the zero page.
fn device_removed(line: &str) -> bool {
    line.starts_with("neptune: ") && line.contains(" -- device removed")
}

/// ntdll's virtual memory, or Neptune's own allocations.
fn out_of_memory(line: &str) -> bool {
    (line.contains(":err:virtual:") && line.contains(" out of memory for "))
        || line == "neptune: out of memory"
}

/// DXMT's D3D11CreateDevice asked for no feature level below 12_0, or
/// Neptune's guest asked a render server without Direct3D 12.
fn direct3d12_refused(line: &str) -> bool {
    line.contains("Minimum required feature level D3D_FEATURE_LEVEL_12_")
        || line.starts_with("neptune: D3D12CreateDevice: host advertises no D3D12 support")
}

#[cfg(test)]
mod tests;
