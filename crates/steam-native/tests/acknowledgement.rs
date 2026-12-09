use obelisk_steam_native::native::Acknowledgement;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const FIXTURE: &str = "OBELISK_ACKNOWLEDGEMENT_FIXTURE";

#[test]
fn a_supervisor_survives_writing_errors_after_obelisk_closed_its_pipe() {
    if std::env::var_os(FIXTURE).is_some() {
        let mut acknowledgement = Acknowledgement::new();
        acknowledgement.write_all(b"acknowledged\n").unwrap();
        drop(acknowledgement);
        // Wait until the parent closed its end of the pipe, then write as
        // the Cloud's housekeeping does: a panic here exits with 101.
        let mut byte = [0];
        std::io::stdin().read_exact(&mut byte).unwrap();
        eprintln!("Cloud cache cleanup deferred");
        std::process::exit(0);
    }

    let mut fixture = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_supervisor_survives_writing_errors_after_obelisk_closed_its_pipe",
            "--nocapture",
        ])
        .env(FIXTURE, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = fixture.stderr.take().unwrap();
    let mut acknowledged = Vec::new();
    let mut byte = [0];
    while !acknowledged.ends_with(b"acknowledged\n") {
        assert_eq!(pipe.read(&mut byte).unwrap(), 1, "no acknowledgement");
        acknowledged.push(byte[0]);
    }
    drop(pipe);
    fixture.stdin.take().unwrap().write_all(b"x").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = fixture.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            fixture.kill().unwrap();
            fixture.wait().unwrap();
            panic!("acknowledgement fixture timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "supervisor fixture ended with {status}");
}
