//! A Windows game frozen on a lock. Wine logs a critical section wait that
//! times out after five seconds, then every minute while it still waits. The
//! same thread on the same section a minute apart is a freeze, and the Game
//! session keeps winedbg's backtrace of every thread beside the log.
use crate::wine::Config;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// ntdll's RtlpWaitForCriticalSection, each time a wait times out.
const TIMED_OUT: &str = " wait timed out in thread ";
/// How often the log is read.
const POLL: Duration = Duration::from_secs(5);
/// How long a wait that times out again has waited at least; shorter, or
/// three polls longer, it is another wait on the same section.
const HELD: Duration = Duration::from_secs(55);

/// Watches a running game's log until dropped.
pub(crate) struct Watch {
    stop: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Watches the log of `config`'s game, which runs with `environment`, for a
/// freeze; none on an engine that takes no backtrace. The backtrace of an
/// earlier run goes first.
pub(crate) fn watch(config: &Config, environment: &HashMap<String, String>) -> Option<Watch> {
    let backtrace = crate::diagnostics::backtrace(&config.log);
    let _ = fs::remove_file(&backtrace);
    let command = crate::wine::backtrace_command(config, environment)?;
    let stop = Arc::new(AtomicBool::new(false));
    let log = config.log.clone();
    let stopped = stop.clone();
    std::thread::spawn(move || {
        if froze(&log, &stopped, POLL, HELD) {
            let _ = crate::wine::backtrace(command, &backtrace);
        }
    });
    Some(Watch { stop })
}

/// Reads what `log` gained every `poll` until `stop`, and returns whether it
/// told of a wait that timed out again after `held`, within three polls.
fn froze(log: &Path, stop: &AtomicBool, poll: Duration, held: Duration) -> bool {
    let mut read = 0;
    let mut partial = Vec::new();
    let mut waits = HashMap::new();
    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(poll);
        // A game that ended meanwhile gets no backtrace.
        if stop.load(Ordering::Acquire) {
            break;
        }
        let Ok(mut file) = fs::File::open(log) else {
            continue;
        };
        let mut gained = Vec::new();
        if file.seek(SeekFrom::Start(read)).is_err() || file.read_to_end(&mut gained).is_err() {
            continue;
        }
        read += gained.len() as u64;
        partial.extend(gained);
        let Some(end) = partial.iter().rposition(|byte| *byte == b'\n') else {
            continue;
        };
        let lines: Vec<u8> = partial.drain(..=end).collect();
        let now = Instant::now();
        for wait in String::from_utf8_lossy(&lines).lines().filter_map(wait) {
            match waits.insert(wait.to_owned(), now) {
                Some(last) if (held..held + 3 * poll).contains(&(now - last)) => return true,
                _ => {}
            }
        }
    }
    false
}

/// The section and thread of a timed out wait in `line`.
fn wait(line: &str) -> Option<&str> {
    let (_, wait) = line.split_once(":err:sync:RtlpWaitForCriticalSection section ")?;
    let (wait, _) = wait.split_once(", blocked by ")?;
    wait.contains(TIMED_OUT).then_some(wait)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const FIRST: &str = "0130:err:sync:RtlpWaitForCriticalSection section 00006FFFFFC4B0E0 \"loader.c: loader_section\" wait timed out in thread 0130, blocked by 0124, retrying (60 sec)\n";
    const OTHER: &str = "0144:err:sync:RtlpWaitForCriticalSection section 00006FFFFFC4B0E0 \"loader.c: loader_section\" wait timed out in thread 0144, blocked by 0124, retrying (60 sec)\n";

    /// How often the tests read the log, and how long a wait held.
    const TEST_POLL: Duration = Duration::from_millis(200);
    const TEST_HELD: Duration = Duration::from_millis(600);

    /// Whether `froze` finds a freeze in `log`, which holds `lines`, while
    /// `write` adds to it, or within a second after.
    fn watched(log: &Path, lines: &[&str], write: impl FnOnce(&mut fs::File)) -> bool {
        fs::write(log, lines.concat()).unwrap();
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let watching = scope.spawn(|| froze(log, &stop, TEST_POLL, TEST_HELD));
            write(&mut fs::OpenOptions::new().append(true).open(log).unwrap());
            let deadline = Instant::now() + Duration::from_secs(3);
            while !watching.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            stop.store(true, Ordering::Release);
            watching.join().unwrap()
        })
    }

    #[test]
    fn a_wait_that_times_out_again_a_minute_later_is_a_freeze() {
        assert_eq!(
            wait(FIRST),
            Some("00006FFFFFC4B0E0 \"loader.c: loader_section\" wait timed out in thread 0130")
        );
        assert_eq!(wait(OTHER).map(|wait| wait.ends_with("0144")), Some(true));
        assert_eq!(wait("0130:err:sync:something else\n"), None);

        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("wine-42.log");
        // Two threads that each waited five seconds, then the first still
        // waiting, a line written in two halves.
        let (head, tail) = FIRST.split_at(40);
        assert!(watched(&log, &[FIRST, OTHER], |file| {
            std::thread::sleep(TEST_HELD);
            file.write_all(head.as_bytes()).unwrap();
            std::thread::sleep(TEST_POLL + TEST_POLL / 2);
            file.write_all(tail.as_bytes()).unwrap();
        }));
    }

    #[test]
    fn a_wait_that_times_out_again_much_later_is_another_wait() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("wine-42.log");
        assert!(!watched(&log, &[FIRST, OTHER], |file| {
            std::thread::sleep(TEST_HELD + 5 * TEST_POLL);
            file.write_all(FIRST.as_bytes()).unwrap();
        }));
    }

    #[test]
    fn short_waits_end_with_the_game() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("wine-42.log");
        // The first thread waits on the section twice, five seconds each.
        assert!(!watched(&log, &[FIRST, OTHER, FIRST], |_| {}));
    }
}
