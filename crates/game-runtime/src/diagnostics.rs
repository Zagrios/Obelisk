//! Diagnostics: the files that tell how a game ran, named once. The code
//! that writes them takes their names here, and a bug report finds them
//! here, so the two cannot drift apart.
use crate::queue::Storefront;
use obelisk_core::Platform;
use std::{
    fmt::Display,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::{Duration, SystemTime},
};

/// Obelisk's logs, in the user's home.
const LOGS: &str = "Library/Logs/Obelisk";
/// The words starting a launch's reports, in the order a report lists them.
const REPORTS: [&str; 2] = ["launch", "failed"];
/// An Obelisk report attaches the launch reports this recent.
const RECENT: Duration = Duration::from_secs(24 * 3600);

/// A game as its diagnostics name it: Steam's by app ID, Epic's by app name,
/// GOG's and Xbox's by product ID, an Added program by its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Game<'a> {
    Steam(u32),
    Epic(&'a str),
    Gog(&'a str),
    Xbox(&'a str),
    Added(&'a str),
}
impl<'a> From<crate::profile::Game<'a>> for Game<'a> {
    fn from(game: crate::profile::Game<'a>) -> Self {
        use crate::profile::Game::{Added, Epic, Gog, Steam, Xbox};
        // An Epic game's namespace names none of its files.
        match game {
            Steam { app_id } => Self::Steam(app_id),
            Epic { app_name, .. } => Self::Epic(app_name),
            Gog { product_id } => Self::Gog(product_id),
            Xbox { product_id } => Self::Xbox(product_id),
            Added { id } => Self::Added(id),
        }
    }
}
impl Game<'_> {
    /// Its diagnostics folder under `home`: its storefront's, or the Added
    /// programs' own.
    fn folder(self, home: &Path) -> PathBuf {
        let name = match self {
            Self::Steam(_) => folder_name(Storefront::Steam),
            Self::Epic(_) => folder_name(Storefront::Epic),
            Self::Gog(_) => folder_name(Storefront::Gog),
            Self::Xbox(_) => folder_name(Storefront::Xbox),
            Self::Added(_) => ADDED,
        };
        home.join(LOGS).join(name)
    }
    fn id(self) -> String {
        match self {
            Self::Steam(app_id) => app_id.to_string(),
            Self::Epic(id) | Self::Gog(id) | Self::Xbox(id) | Self::Added(id) => id.to_owned(),
        }
    }
}

/// The diagnostics folder of the Added programs, named as the sidebar names
/// them.
const ADDED: &str = "Other";

/// Every build, in the order that wins a tie between their logs.
const BUILDS: [Platform; 2] = [Platform::Windows, Platform::Mac];

/// How a build's log starts: Wine runs a Windows build, a Mac build runs as
/// itself.
fn word(build: Platform) -> &'static str {
    match build {
        Platform::Windows => "wine",
        Platform::Mac => "game",
    }
}

/// `store`'s diagnostics folder under `home`.
pub fn folder(home: &Path, store: Storefront) -> PathBuf {
    home.join(LOGS).join(folder_name(store))
}

/// The name of `store`'s diagnostics folder.
fn folder_name(store: Storefront) -> &'static str {
    match store {
        Storefront::Steam => "Steam",
        Storefront::Epic => "Epic",
        Storefront::Gog => "GOG",
        Storefront::Xbox => "Xbox",
    }
}

/// The file a `build` of `game` writes its standard error to while it runs.
pub fn game_log(home: &Path, game: Game<'_>, build: Platform) -> PathBuf {
    game.folder(home)
        .join(format!("{}-{}.log", word(build), game.id()))
}

/// The note of why `game` has no Cloud.
pub(crate) fn cloud_note(home: &Path, game: Game<'_>) -> PathBuf {
    game.folder(home).join(format!("cloud-{}.log", game.id()))
}

/// Writes `text` as `note`, in its game's diagnostics folder. A failure to
/// write it changes nothing.
pub(crate) fn write_note(note: &Path, text: &str) {
    if note
        .parent()
        .is_some_and(|folder| crate::files::private_directory(folder).is_ok())
    {
        let _ = obelisk_core::write_atomic(note, text.as_bytes());
    }
}

/// The most a note keeps: its newest lines, as failures add to it.
const NOTE_BYTES: usize = 4096;

/// Adds `text` at the end of `note`, which then keeps its newest
/// `NOTE_BYTES` from a line's start. A failure to write it changes nothing.
pub(crate) fn add_to_note(note: &Path, text: &str) {
    let mut whole = fs::read_to_string(note).unwrap_or_default();
    whole.push_str(text);
    if whole.len() > NOTE_BYTES {
        let cut = whole.len() - NOTE_BYTES;
        let start = whole[cut..]
            .find('\n')
            .map_or(whole.len(), |line| cut + line + 1);
        whole.drain(..start);
    }
    write_note(note, &whole);
}

/// Where Obelisk's unified log takes what the runtime tells it, which a bug
/// report attaches. Obelisk sets it as it starts; a supervisor has none, so
/// what it tells goes nowhere.
static LOG: OnceLock<Log> = OnceLock::new();
type Log = Box<dyn Fn(&str) + Send + Sync>;

/// Sends what the runtime tells to `log`, from the first call on.
pub fn set_log(log: impl Fn(&str) + Send + Sync + 'static) {
    let _ = LOG.set(Box::new(log));
}

/// Tells Obelisk's unified log `message`.
pub(crate) fn log(message: &str) {
    if let Some(log) = LOG.get() {
        log(message);
    }
}

/// Tells the log a file error that becomes a storage failure, and where in
/// the runtime it happened: the player only sees that storage failed.
#[track_caller]
pub(crate) fn storage_failed(error: &io::Error) {
    let at = std::panic::Location::caller();
    log(&format!(
        "Storage failed at {}:{}: {error}",
        at.file(),
        at.line()
    ));
}

/// Opens `log` empty for a new launch. The last launch's log stays beside it
/// as `<name>.previous.log`: a player who relaunches a game that crashed
/// still has the crash's log to send.
pub(crate) fn open_log(log: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    let _ = fs::rename(log, previous_log(log));
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(log)
}

fn previous_log(log: &Path) -> PathBuf {
    log.with_extension("previous.log")
}

/// Left by the Game session of the installation in `install`, of the game
/// logging to `log`, that failed early with DLSS on MetalFX, until its next
/// launch.
pub(crate) fn dlss_on_metalfx_stopped(log: &Path, install: &Path) -> PathBuf {
    of_installation(log, install, "dlss-on-metalfx-stopped")
}

/// The log of the input service that serves the game logging to `log`.
pub(crate) fn input_log(log: &Path) -> PathBuf {
    log.with_extension("input.log")
}

/// What the last run of the installation in `install`, of the game logging
/// to `log`, went wrong on, until its next launch.
pub(crate) fn finding(log: &Path, install: &Path) -> PathBuf {
    of_installation(log, install, "finding.json")
}

/// The file `extension` names beside `log`, of the installation in `install`
/// alone: one per version of the game, named after its folder as its Wine
/// prefix is.
fn of_installation(log: &Path, install: &Path, extension: &str) -> PathBuf {
    let mut name = install.file_name().unwrap_or_default().to_owned();
    name.push(".");
    name.push(extension);
    log.with_extension(name)
}

/// The backtrace of every thread of the game logging to `log`, taken the
/// last time it froze.
pub(crate) fn backtrace(log: &Path) -> PathBuf {
    log.with_extension("backtrace.log")
}

/// The report of Steam launch `run` of `app_id`, in `folder`.
pub(crate) fn launch_report(folder: &Path, app_id: u32, run: uuid::Uuid) -> PathBuf {
    report(folder, REPORTS[0], app_id, run)
}

/// The report of failed Steam launch `run` of `app_id`, in `folder`.
pub(crate) fn failure_report(folder: &Path, app_id: u32, run: uuid::Uuid) -> PathBuf {
    report(folder, REPORTS[1], app_id, run)
}

fn report(folder: &Path, word: &str, id: impl Display, run: uuid::Uuid) -> PathBuf {
    folder.join(format!("{}{run}.json", report_prefix(word, id)))
}

/// The start of every `word` report of the game `id`. Its last `-` keeps the
/// reports of app 12456201 from counting as app 1245620's.
fn report_prefix(word: &str, id: impl Display) -> String {
    format!("{}{id}-", report_start(word))
}

/// The start of every `word` report, whichever game it is of.
fn report_start(word: &str) -> String {
    format!("{word}-")
}

/// The diagnostics a bug report attaches, most telling first. For `game`:
/// the logs of the build it launched last, then its newest launch and
/// failure report, then the note of why it has no Cloud. For Obelisk: every launch and failure report of the day
/// before `now`, newest first. What cannot be read is left out.
pub fn files(home: &Path, game: Option<Game<'_>>, now: SystemTime) -> Vec<PathBuf> {
    match game {
        Some(game) => game_files(home, game),
        None => recent_reports(home, now),
    }
}

fn game_files(home: &Path, game: Game<'_>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    // A build's logs are dated by its last launch; the input log is not.
    let mut played: Option<(Platform, SystemTime)> = None;
    for build in BUILDS {
        let log = game_log(home, game, build);
        let Some(modified) = [modified(&log), modified(&previous_log(&log))]
            .into_iter()
            .flatten()
            .max()
        else {
            continue;
        };
        if played.is_none_or(|(_, best)| modified > best) {
            played = Some((build, modified));
        }
    }
    if let Some((build, _)) = played {
        let log = game_log(home, game, build);
        let logs = [previous_log(&log), input_log(&log), backtrace(&log)];
        files.extend(
            std::iter::once(log)
                .chain(logs)
                .filter(|path| modified(path).is_some()),
        );
    }
    let listing = listing(&game.folder(home));
    for word in REPORTS {
        let prefix = report_prefix(word, game.id());
        let mut newest: Option<&(String, PathBuf, SystemTime)> = None;
        for entry in &listing {
            let (name, _, modified) = entry;
            if name.starts_with(&prefix)
                && name.ends_with(".json")
                && newest.is_none_or(|(.., best)| modified > best)
            {
                newest = Some(entry);
            }
        }
        files.extend(newest.map(|(_, path, _)| path.clone()));
    }
    let note = cloud_note(home, game);
    if note.exists() {
        files.push(note);
    }
    files
}

fn recent_reports(home: &Path, now: SystemTime) -> Vec<PathBuf> {
    let since = now.checked_sub(RECENT);
    let mut reports: Vec<(PathBuf, SystemTime)> =
        [Storefront::Steam, Storefront::Epic, Storefront::Gog]
            .into_iter()
            .flat_map(|store| listing(&folder(home, store)))
            .filter(|(name, _, modified)| {
                REPORTS
                    .iter()
                    .any(|word| name.starts_with(&report_start(word)))
                    && name.ends_with(".json")
                    && since.is_none_or(|since| *modified >= since)
            })
            .map(|(_, path, modified)| (path, modified))
            .collect();
    reports.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    reports.into_iter().map(|(path, _)| path).collect()
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// The files in `folder` with their names and when they last changed,
/// hidden ones left out; nothing when it cannot be read.
fn listing(folder: &Path) -> Vec<(String, PathBuf, SystemTime)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.') {
                return None;
            }
            let path = entry.path();
            let modified = modified(&path)?;
            Some((name, path, modified))
        })
        .collect()
}

#[cfg(test)]
mod tests;
