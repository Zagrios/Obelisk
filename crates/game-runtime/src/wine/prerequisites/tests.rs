use super::*;
use crate::wine::{
    Config,
    tests::{installation, recording_runtime},
};
use std::{cell::RefCell, fs, process::Command};

/// An executable at `path` that exits with `code`.
fn script(path: &Path, code: i32) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, format!("#!/bin/sh\nexit {code}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The Rosetta adapter's runner, recording the programs it was asked to run.
#[derive(Default)]
struct Recording {
    commands: RefCell<Vec<String>>,
}

impl Runner for Recording {
    fn command(
        &self,
        _config: &Config,
        _home: &Path,
        _install: &Path,
        program: &Path,
    ) -> Result<Command, Error> {
        self.commands
            .borrow_mut()
            .push(program.display().to_string());
        Ok(Command::new(program))
    }

    fn wait(&self, _config: &Config, _home: &Path) -> Result<(), Error> {
        Ok(())
    }

    fn kill(&self, _config: &Config) -> Result<(), Error> {
        Ok(())
    }
}

#[test]
fn each_prerequisite_runs_once_and_a_failed_one_again() {
    let (_directory, root) = installation();
    let config = recording_runtime(&root);
    let program = root.join("game/redist/setup.exe");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    script(&program, 0);
    let failing = root.join("game/redist/fail.exe");
    script(&failing, 1);
    let prerequisites = [
        Prerequisite {
            id: "setup".into(),
            programs: vec![(program.clone(), String::new())],
        },
        Prerequisite {
            id: "broken".into(),
            programs: vec![(failing.clone(), String::new())],
        },
    ];
    let runner = Recording::default();

    install(
        &runner,
        &config,
        &root.join("home"),
        &root.join("game"),
        &prerequisites,
    )
    .unwrap();
    install(
        &runner,
        &config,
        &root.join("home"),
        &root.join("game"),
        &prerequisites,
    )
    .unwrap();

    assert_eq!(
        *runner.commands.borrow(),
        [
            program.display().to_string(),
            failing.display().to_string(),
            failing.display().to_string(),
        ]
    );
    assert_eq!(
        fs::read_to_string(config.prefix.join(PREREQUISITES)).unwrap(),
        "setup"
    );
}

#[test]
fn an_id_with_a_line_break_never_runs() {
    let (_directory, root) = installation();
    let config = recording_runtime(&root);
    let program = root.join("game/setup.exe");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    script(&program, 0);
    let runner = Recording::default();

    install(
        &runner,
        &config,
        &root.join("home"),
        &root.join("game"),
        &[Prerequisite {
            id: "two\nids".into(),
            programs: vec![(program, String::new())],
        }],
    )
    .unwrap();

    assert!(runner.commands.borrow().is_empty());
}

#[test]
fn forgetting_an_id_runs_it_again_and_keeps_the_others() {
    let (_directory, root) = installation();
    let prefix = root.join("prefix");
    fs::create_dir_all(&prefix).unwrap();
    fs::write(prefix.join(PREREQUISITES), "gog:isi:1\nvcredist").unwrap();

    forget(&prefix, |id| id.starts_with("gog:isi:")).unwrap();

    assert_eq!(
        fs::read_to_string(prefix.join(PREREQUISITES)).unwrap(),
        "vcredist"
    );
}
