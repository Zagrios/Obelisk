//! The programs a storefront names to run once in a prefix before a game
//! first starts, such as Steam's install scripts: a redistributable, or a
//! service an anti-cheat registers. Both engines run them; each says how its
//! Wine starts a program and where the prefix is in it.
use super::{Config, Prerequisite};
use crate::launch::Error;
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

/// Where a prefix records the prerequisites it ran, one id per line.
pub(crate) const PREREQUISITES: &str = "obelisk-prerequisites";
/// Their output, rewritten by each launch that runs one.
pub(crate) const PREREQUISITES_LOG: &str = "obelisk-prerequisites.log";
/// An installer still running after this long is stopped.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Success, "a newer version is already installed" and "restart required".
const INSTALLED: [i32; 3] = [0, 1638, 3010];

/// How one engine's Wine starts a prerequisite's program and ends it.
pub(super) trait Runner {
    /// The command that starts `program`, a Mac path inside the installation
    /// `install` or the prefix, with no arguments yet. `home` is Obelisk's
    /// home.
    fn command(
        &self,
        config: &Config,
        home: &Path,
        install: &Path,
        program: &Path,
    ) -> Result<Command, Error>;
    /// Waits for the Wine server of the prefix: the game must not start
    /// while an installer's processes still run.
    fn wait(&self, config: &Config, home: &Path) -> Result<(), Error>;
    /// Stops every process of the prefix after an installer outlasted its
    /// timeout.
    fn kill(&self, config: &Config) -> Result<(), Error>;
}

/// Runs, in order, the prerequisites this prefix has not run yet. One that
/// fails or outlasts its timeout runs again on the next launch; the game
/// still starts, and may tell what it misses.
pub(super) fn install(
    runner: &(impl Runner + ?Sized),
    config: &Config,
    home: &Path,
    install: &Path,
    prerequisites: &[Prerequisite],
) -> Result<(), Error> {
    let mut ran = ran(&config.prefix)?;
    let pending: Vec<_> = prerequisites
        .iter()
        .filter(|prerequisite| !prerequisite.id.contains('\n') && !ran.contains(&prerequisite.id))
        .collect();
    if pending.is_empty() {
        return Ok(());
    }
    let log = fs::File::create(config.prefix.join(PREREQUISITES_LOG))?;
    for prerequisite in pending {
        if run(runner, config, home, install, prerequisite, &log)? {
            ran.insert(prerequisite.id.clone());
            record(&config.prefix, &ran)?;
        }
    }
    runner.wait(config, home)
}

/// The prerequisites `prefix` ran, as its record keeps them.
fn ran(prefix: &Path) -> std::io::Result<BTreeSet<String>> {
    match fs::read_to_string(prefix.join(PREREQUISITES)) {
        Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(error) => Err(error),
    }
}

/// Records `ran` as the prerequisites `prefix` ran.
fn record(prefix: &Path, ran: &BTreeSet<String>) -> std::io::Result<()> {
    let text: Vec<_> = ran.iter().map(String::as_str).collect();
    obelisk_core::write_atomic(&prefix.join(PREREQUISITES), text.join("\n").as_bytes())
}

/// Forgets the prerequisites `forget` picks among those `prefix` ran.
pub(crate) fn forget(prefix: &Path, forget: impl Fn(&str) -> bool) -> std::io::Result<()> {
    let mut ran = ran(prefix)?;
    let before = ran.len();
    ran.retain(|id| !forget(id));
    if ran.len() == before {
        return Ok(());
    }
    record(prefix, &ran)
}

/// Whether every program of `prerequisite` ran and reported success.
fn run(
    runner: &(impl Runner + ?Sized),
    config: &Config,
    home: &Path,
    install: &Path,
    prerequisite: &Prerequisite,
    log: &fs::File,
) -> Result<bool, Error> {
    for (program, arguments) in &prerequisite.programs {
        let Ok(program) = program.canonicalize() else {
            return Ok(false);
        };
        let mut command = runner.command(config, home, install, &program)?;
        command
            .args(super::command_line(arguments))
            .current_dir(program.parent().unwrap_or(&config.prefix))
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?);
        let code = super::wait(command.spawn()?, TIMEOUT)?;
        if code.is_none() {
            runner.kill(config)?;
        }
        if !code.is_some_and(|code| INSTALLED.contains(&code)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether `program` installs a Visual C++ runtime, as Microsoft names its
/// installers: vc_redist or, before 2015, vcredist.
pub(super) fn visual_cpp_installer(program: &Path) -> bool {
    program
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|name| name.starts_with("vc_redist") || name.starts_with("vcredist"))
}

/// Whether Wine starts `program` only through cmd, which reads Windows
/// paths.
pub(super) fn script(program: &Path) -> bool {
    program
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "cmd" | "bat"))
}

#[cfg(test)]
mod tests;
