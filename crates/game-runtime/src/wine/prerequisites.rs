//! A prefix keeps a step only after every program of that step succeeded.
use std::{collections::BTreeSet, fs, path::Path, time::Duration};

use super::Prerequisite;
use crate::launch::Error;

/// A line per completed storefront step, local to this Wine prefix.
pub(super) const RECORD: &str = "obelisk-prerequisites";
const LOG: &str = "obelisk-prerequisites.log";
/// A stuck installer cannot delay launch indefinitely.
pub(super) const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// The prerequisites `prefix` ran, as its record keeps them.
fn completed(prefix: &Path) -> std::io::Result<BTreeSet<String>> {
    match fs::read_to_string(prefix.join(RECORD)) {
        Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(error) => Err(error),
    }
}

/// Whether `prefix` ran any prerequisite.
pub(super) fn ran(prefix: &Path) -> bool {
    completed(prefix).is_ok_and(|ran| !ran.is_empty())
}

/// Records `ran` as the prerequisites `prefix` ran.
fn record(prefix: &Path, ran: &BTreeSet<String>) -> std::io::Result<()> {
    let text: Vec<_> = ran.iter().map(String::as_str).collect();
    obelisk_core::write_atomic(&prefix.join(RECORD), text.join("\n").as_bytes())
}

/// Forgets the prerequisites `forget` picks among those `prefix` ran.
pub(super) fn forget(prefix: &Path, forget: impl Fn(&str) -> bool) -> std::io::Result<()> {
    let mut ran = completed(prefix)?;
    let before = ran.len();
    ran.retain(|id| !forget(id));
    if ran.len() == before {
        return Ok(());
    }
    record(prefix, &ran)
}

/// Check the whole step before starting its first program. Even a path
/// under the installation could resolve to another program through a link.
fn inside(root: &Path, step: &Prerequisite) -> bool {
    !step.programs.is_empty()
        && step.programs.iter().all(|(path, _)| {
            path.strip_prefix(root).is_ok_and(|relative| {
                obelisk_core::install::checked_file_path(root, relative)
                    .is_ok_and(|file| file.is_file())
            })
        })
}

/// Attempts each step the adapter supports at most once per launch. Only
/// a complete success is recorded. Returns whether any step was attempted.
pub(super) fn install<'a, T>(
    prefix: &Path,
    root: &Path,
    steps: &'a [Prerequisite],
    select: impl Fn(&'a Prerequisite) -> Option<T>,
    mut run: impl FnMut(T, &fs::File) -> Result<bool, Error>,
) -> Result<bool, Error> {
    if steps.is_empty() {
        return Ok(false);
    }
    let mut ran = completed(prefix)?;
    let mut attempted = BTreeSet::new();
    let mut log = None;
    for step in steps {
        let Some(selected) = select(step) else {
            continue;
        };
        if step.id.is_empty()
            || step.id.contains(['\n', '\r'])
            || ran.contains(&step.id)
            || !inside(root, step)
            || !attempted.insert(&step.id)
        {
            continue;
        }
        let output = match &log {
            Some(file) => file,
            None => log.insert(fs::File::create(prefix.join(LOG))?),
        };
        if run(selected, output)? {
            ran.insert(step.id.clone());
            record(prefix, &ran)?;
        }
    }
    Ok(log.is_some())
}
