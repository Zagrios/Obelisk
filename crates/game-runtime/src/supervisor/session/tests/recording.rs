//! A recording storefront: the core's lifecycle with nothing else around it.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Recording;
/// The same storefront, waiting for its UI's Begin.
pub(crate) struct Gated;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Game {
    name: String,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Failure {
    #[error("fixture.cancelled")]
    Cancelled,
    #[error("fixture.{0:?}")]
    Core(Error),
}
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Cancelled => Self::Cancelled,
            error => Self::Core(error),
        }
    }
}

impl Provider for Recording {
    type Account = u64;
    type Store = Game;
    type Control = crate::supervisor::NoControl;
    type Error = Failure;
    const SUPERVISE: &'static str = "unused";
    const CANCELLED: &'static [&'static str] = &["fixture.cancelled"];

    fn valid(_: &Record<Self>) -> bool {
        true
    }
    fn cancelled(error: &Failure) -> bool {
        matches!(error, Failure::Cancelled)
    }
    fn same_game(a: &Game, b: &Game) -> bool {
        a == b
    }
    fn orphaned(_: &mut Record<Self>, _: bool) {}
}

const ACCOUNT: u64 = 7;

#[derive(Serialize, Deserialize)]
struct Request {
    sessions: PathBuf,
    directory: PathBuf,
    id: String,
}

fn handoff(
    directory: &Path,
    sessions: &Path,
    id: &str,
    pipe: &mut std::os::unix::net::UnixStream,
) -> Result<(), Error> {
    storage::send(
        pipe,
        &Request {
            sessions: sessions.into(),
            directory: directory.into(),
            id: id.into(),
        },
    )
}

impl Harness for Recording {
    type P = Recording;
    const NAME: &'static str = "recording";
    fn account() -> u64 {
        ACCOUNT
    }
    fn other_account() -> u64 {
        ACCOUNT + 1
    }
    fn handoff(
        directory: &Path,
        sessions: &Path,
        id: &str,
        pipe: &mut std::os::unix::net::UnixStream,
    ) -> Result<(), Error> {
        handoff(directory, sessions, id, pipe)
    }
    fn serve(
        input: std::io::StdinLock<'static>,
        output: std::io::StderrLock<'static>,
    ) -> Result<(), String> {
        serve::<Recorder<false>>(input, output, inspect).map_err(|error| format!("{error:?}"))
    }
    fn previous_build_record(id: &str, live: &Identity, socket: &Path) -> serde_json::Value {
        serde_json::json!({
            "id": id, "account_id": ACCOUNT, "phase": "Running", "revision": 3,
            "supervisor": live, "game": live, "socket": socket,
        })
    }
}

impl Harness for Gated {
    type P = Recording;
    const NAME: &'static str = "gated";
    fn account() -> u64 {
        ACCOUNT
    }
    fn other_account() -> u64 {
        ACCOUNT + 1
    }
    fn handoff(
        directory: &Path,
        sessions: &Path,
        id: &str,
        pipe: &mut std::os::unix::net::UnixStream,
    ) -> Result<(), Error> {
        handoff(directory, sessions, id, pipe)
    }
    fn serve(
        input: std::io::StdinLock<'static>,
        output: std::io::StderrLock<'static>,
    ) -> Result<(), String> {
        serve::<Recorder<true>>(input, output, inspect).map_err(|error| format!("{error:?}"))
    }
    fn previous_build_record(id: &str, live: &Identity, socket: &Path) -> serde_json::Value {
        serde_json::json!({
            "id": id, "account_id": ACCOUNT, "phase": "Running", "revision": 3,
            "supervisor": live, "game": live, "socket": socket,
        })
    }
}

struct Recorder<const BEGIN: bool> {
    directory: PathBuf,
    script: Script,
}

impl<const BEGIN: bool> Launch for Recorder<BEGIN> {
    type P = Recording;
    type Host = ();
    type Cloud = Cloud;
    const BEGIN: bool = BEGIN;

    fn open(input: &mut dyn Read) -> Result<(Opening<Recording>, Self), Failure> {
        let request: Request = storage::packet(input)?;
        let (directory, script) = fixture_directory();
        write_helper(&directory.join("helper"), &directory, &script);
        Ok((
            Opening {
                root: request.sessions,
                id: request.id,
                account_id: ACCOUNT,
                store: Game {
                    name: "fixture".into(),
                },
                helpers: directory.clone(),
                status: obelisk_core::OnlineStatus::default(),
            },
            Self { directory, script },
        ))
    }

    async fn authenticate(&mut self, _: &Arc<Session<Recording>>) -> Result<(), Failure> {
        record(&self.directory, "authenticate");
        Ok(())
    }

    async fn cloud(&mut self, session: &Arc<Session<Recording>>) -> Result<Option<Cloud>, Failure> {
        Ok(Some(Cloud {
            directory: self.directory.clone(),
            script: self.script.clone(),
            session: session.clone(),
        }))
    }

    async fn target(
        &mut self,
        _: &Arc<Session<Recording>>,
    ) -> Result<(Target, Option<Architecture>), Failure> {
        record(&self.directory, "target");
        let mut game = target(&self.directory, &self.script);
        let updater = self.directory.join("updater");
        if updater.is_dir() {
            game.installation = Some(updater);
        }
        Ok((game, self.script.intel.then_some(Architecture::Intel)))
    }

    async fn prepare_host(
        &mut self,
        _: &Arc<Session<Recording>>,
        target: &Target,
        _: Option<&Cloud>,
    ) -> Result<Prepared<()>, Failure> {
        record(&self.directory, "host.prepare");
        Ok(Prepared {
            host: (),
            helper: self.directory.join("helper"),
            environment: target.environment.clone(),
        })
    }

    fn running(&self, _: &Arc<()>, _: u32) -> crate::supervisor::session::Publish {
        let directory = self.directory.clone();
        Box::new(move |shown| {
            record(
                &directory,
                &crate::supervisor::session::presence_event(shown),
            )
        })
    }

    fn relaunch_requested(&self, _: &()) -> bool {
        self.directory.join("requested").is_file()
    }

    fn stopped(&self, _: &(), _: Option<i32>) {}

    fn rosetta(helper: &Path) -> Result<bool, Error> {
        Ok(helper.exists())
    }
}

mod lifecycle_of_the_core {
    super::super::lifecycle_suite!(super::Recording);
    super::super::rosetta_suite!(super::Recording);
}

#[test]
fn begin_opens_the_start_gate_once_and_only_for_its_account() {
    super::begin_opens_the_start_gate_once_and_only_for_its_account::<Gated>();
}

/// The recorded Cloud sync, which follows the test's script.
pub(crate) struct Cloud {
    directory: PathBuf,
    script: Script,
    session: Arc<Session<Recording>>,
}

impl LaunchCloud<Failure> for Cloud {
    fn prepare<'a>(&'a mut self, _: &'a SessionAlive<'a>) -> Operation<'a, Result<(), Failure>> {
        Box::pin(async move {
            record(&self.directory, "cloud.prepare");
            if self.script.hold_cloud {
                fs::write(self.directory.join("cloud-ready"), b"").unwrap();
                hold(&self.directory, "release-cloud", || self.session.check()).await?;
            }
            if self.script.ask {
                let cloud = self.session.cloud();
                let answer = cloud
                    .ask(crate::cloud::Question::Conflict, None)
                    .await
                    .map_err(|_| Failure::Cancelled)?;
                record(&self.directory, &format!("answered:{answer:?}"));
                cloud.show(crate::cloud::Phase::Ready, None);
            }
            Ok(())
        })
    }
    fn started(&mut self) -> Result<(), Failure> {
        record(&self.directory, "cloud.started");
        Ok(())
    }
    fn finished(&mut self, confirmed: bool) -> Operation<'_, ()> {
        Box::pin(async move {
            if self.script.hold_finish {
                fs::write(self.directory.join("finish-ready"), b"").unwrap();
                let _ = hold(&self.directory, "release-finish", || Ok::<_, Error>(())).await;
            }
            record(&self.directory, &format!("cloud.finished:{confirmed}"));
        })
    }
    fn aborted(&mut self) {
        record(&self.directory, "cloud.aborted");
    }
}

#[test]
fn force_quitting_ends_what_the_game_left_running_apart_from_it() {
    super::force_quitting_ends_what_the_game_left_running_apart_from_it::<Recording>();
}

#[test]
fn one_handoff_refreshes_the_plan_without_reopening_cloud_or_presence() {
    let run = launch::<Recording>(script("touch requested\nexit 0\n"));
    let finished = run.until(Record::finished);
    assert_eq!(finished.exit_code, Some(0));
    assert_eq!(
        run.events(),
        [
            "cloud.prepare",
            "target",
            "cloud.started",
            "presence:online",
            "target",
            "presence:offline",
            "cloud.finished:true"
        ]
    );
}

#[test]
fn a_failed_updater_never_relaunches() {
    let run = launch::<Recording>(script("touch requested\nexit 2\n"));
    let finished = run.until(Record::finished);
    assert_eq!(finished.exit_code, Some(2));
    assert_eq!(run.events().iter().filter(|e| *e == "target").count(), 1);
}

#[test]
fn quitting_an_updater_prevents_a_handoff_even_when_it_exits_successfully() {
    let run = launch::<Recording>(script(&format!(
        "if [ -f requested ]; then exit 7; fi\ntrap 'exit 0' TERM\ntouch requested\n{HELD}"
    )));
    run.until(|record| record.phase == Phase::Running);
    run.wait_for("ran");
    run.client.quit().expect("ask the updater to quit");
    let finished = run.until(Record::finished);
    assert_eq!(finished.exit_code, Some(0));
    assert!(
        finished
            .played
            .is_some_and(|played| played.ended_by_obelisk)
    );
    assert_eq!(run.events().iter().filter(|e| *e == "target").count(), 1);
}

#[test]
fn force_quit_after_a_handoff_sweeps_the_games_installation() {
    let update = "if rmdir updater 2>/dev/null; then touch requested; exit 0; fi";
    let run = launch_without_begin::<Gated>(script(&format!("{update}\n{STRAY}")));
    fs::create_dir(run.directory.join("updater")).expect("create the updater installation");
    run.client.begin().expect("begin the updater");
    force_quit_and_check_stray(&run);
}
