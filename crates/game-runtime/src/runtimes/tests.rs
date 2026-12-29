//! Runtimes through their interface, against runtimes the test stands in
//! for.
use super::*;
use crate::{epic::Epic, gog::Gog, installations::tests::eventually, steam::Steam};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::oneshot;

/// What `FakeRuntimes` does, shared with each of its downloads.
struct FakeRuntime {
    present: Vec<Runtime>,
    /// In place, while a newer release is offered.
    outdated: Vec<Runtime>,
    /// The next download's failure.
    failure: Option<Failure>,
    /// Downloads wait until they are cancelled, or until the test releases
    /// them.
    held: Option<CancelToken>,
    /// Network progress while the first chunk still awaits assembly.
    network_bytes: u64,
    record: Arc<dyn Fn(String) + Send + Sync>,
}

/// Runtimes a test stands in for. Those `present` are in place, and those
/// `outdate` names are in place while a newer release is offered, which a
/// game that needs a newer release cannot run in; the offer is
/// `fake_offer`. A download of another
/// records its name through `record`, then waits once `hold` is called until
/// it is cancelled or `release` lets it go on, then fails as `fail` says, or
/// else puts the newest release of its runtime in place. Reading the feed
/// and the profiles again records "refresh", and removing the replaced
/// releases "remove replaced".
pub(crate) struct FakeRuntimes(Arc<Mutex<FakeRuntime>>);

impl FakeRuntimes {
    pub(crate) fn new(
        present: &[Runtime],
        record: impl Fn(String) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self(Arc::new(Mutex::new(FakeRuntime {
            present: present.to_vec(),
            outdated: Vec::new(),
            failure: None,
            held: None,
            network_bytes: 0,
            record: Arc::new(record),
        }))))
    }
    /// `runtime` is in place, and a newer release of it is offered.
    pub(crate) fn outdate(&self, runtime: Runtime) {
        self.0.lock().unwrap().outdated.push(runtime);
    }
    pub(crate) fn fail(&self, failure: Failure) {
        self.0.lock().unwrap().failure = Some(failure);
    }
    pub(crate) fn hold(&self) {
        self.0.lock().unwrap().held = Some(CancelToken::new());
    }
    /// The downloads held go on, and the next ones no longer wait.
    pub(crate) fn release(&self) {
        if let Some(released) = self.0.lock().unwrap().held.take() {
            released.cancel();
        }
    }
    /// The runtimes in place now, in the order they came.
    pub(crate) fn in_place(&self) -> Vec<Runtime> {
        self.0.lock().unwrap().present.clone()
    }
}

/// Runtimes whose every runtime is in place.
pub(crate) fn ready() -> Arc<Runtimes> {
    Runtimes::from_source(FakeRuntimes::new(
        &[
            Runtime::SteamComponents,
            Runtime::Voile,
            Runtime::EosOverlay,
        ],
        |_| {},
    ))
}

pub(crate) fn runtime_name(runtime: Runtime) -> String {
    match runtime {
        Runtime::Voile => "voile".into(),
        Runtime::SteamComponents => "steam components".into(),
        Runtime::EosOverlay => "EOS overlay".into(),
    }
}

impl RuntimeSource for FakeRuntimes {
    fn standing(&self, runtime: Runtime, voile: Option<crate::voile::Requirement>) -> Standing {
        let state = self.0.lock().unwrap();
        match (state.outdated.contains(&runtime), voile) {
            (true, voile) => {
                Standing::Outdated(fake_offer(voile.is_some_and(|game| game.minimum.is_some())))
            }
            _ if state.present.contains(&runtime) => Standing::Current,
            _ => Standing::Missing,
        }
    }
    fn download(&self, runtime: Runtime) -> Arc<dyn RuntimeDownload> {
        Arc::new(FakeDownload {
            runtime,
            state: self.0.clone(),
            cancel: CancelToken::new(),
        })
    }
    fn refresh(&self) -> BoxFuture<'_, ()> {
        let record = self.0.lock().unwrap().record.clone();
        Box::pin(async move { record("refresh".into()) })
    }
    fn remove_replaced(&self) {
        let record = self.0.lock().unwrap().record.clone();
        record("remove replaced".into());
    }
}

struct FakeDownload {
    runtime: Runtime,
    state: Arc<Mutex<FakeRuntime>>,
    cancel: CancelToken,
}

impl RuntimeDownload for FakeDownload {
    fn progress(&self) -> DownloadProgress {
        DownloadProgress {
            completed: 5,
            total: 10,
            network: self.state.lock().unwrap().network_bytes,
        }
    }
    fn cancel(&self) {
        self.cancel.cancel();
    }
    fn run(&self) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move {
            let (record, held) = {
                let state = self.state.lock().unwrap();
                (state.record.clone(), state.held.clone())
            };
            record(runtime_name(self.runtime));
            if let Some(released) = held {
                tokio::select! {
                    biased;
                    () = self.cancel.cancelled() => return Err(Failure::Cancelled),
                    () = released.cancelled() => {}
                }
            }
            let mut state = self.state.lock().unwrap();
            if let Some(failure) = state.failure.take() {
                return Err(failure);
            }
            state.outdated.retain(|outdated| *outdated != self.runtime);
            state.present.push(self.runtime);
            Ok(())
        })
    }
}

/// The question of a launch that finds nothing newer to offer.
fn never_asked(update: Update) -> oneshot::Receiver<Answer> {
    panic!("nothing newer to offer, yet {update:?} was")
}

pub(crate) fn recorded() -> (
    Arc<Mutex<Vec<String>>>,
    impl Fn(String) + Send + Sync + 'static,
) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let recording = events.clone();
    (events, move |event| recording.lock().unwrap().push(event))
}

#[tokio::test]
async fn a_build_gets_the_runtimes_its_storefront_and_platform_need_in_order() {
    /// What a build of `platform` from P downloads with nothing in place.
    async fn downloads<P: sessions::Storefront>(platform: Platform) -> Vec<String> {
        let (events, record) = recorded();
        let runtimes = Runtimes::from_source(FakeRuntimes::new(&[], record));
        runtimes
            .get::<P>(platform, &CancelToken::new(), |_| {})
            .await
            .unwrap();
        events.lock().unwrap().clone()
    }

    assert_eq!(
        downloads::<Steam>(Platform::Windows).await,
        ["steam components", "voile"]
    );
    assert_eq!(
        downloads::<Steam>(Platform::Mac).await,
        ["steam components"]
    );
    assert_eq!(downloads::<Epic>(Platform::Windows).await, ["voile"]);
    assert_eq!(downloads::<Epic>(Platform::Mac).await, Vec::<String>::new());
    assert_eq!(downloads::<Gog>(Platform::Windows).await, ["voile"]);
    assert_eq!(downloads::<Gog>(Platform::Mac).await, Vec::<String>::new());
}

#[tokio::test]
async fn runtimes_in_place_are_not_downloaded_again() {
    let (events, record) = recorded();
    let fake = FakeRuntimes::new(&[Runtime::Voile], record);
    let runtimes = Runtimes::from_source(fake.clone());
    let cancel = CancelToken::new();

    runtimes
        .get::<Steam>(Platform::Windows, &cancel, |_| {})
        .await
        .unwrap();
    runtimes
        .get::<Steam>(Platform::Windows, &cancel, |_| {})
        .await
        .unwrap();

    assert_eq!(*events.lock().unwrap(), ["steam components"]);
    assert_eq!(fake.in_place(), [Runtime::Voile, Runtime::SteamComponents]);
}

#[tokio::test]
async fn a_download_shows_its_runtime_and_bytes_and_cancelling_stops_it() {
    let (events, record) = recorded();
    let fake = FakeRuntimes::new(&[], record);
    fake.hold();
    let runtimes = Runtimes::from_source(fake.clone());
    let cancel = CancelToken::new();
    let shown = Arc::new(Mutex::new(Vec::new()));
    let getting = {
        let (runtimes, cancel, shown) = (runtimes.clone(), cancel.clone(), shown.clone());
        tokio::spawn(async move {
            runtimes
                .get::<Epic>(Platform::Windows, &cancel, |progress| {
                    shown.lock().unwrap().push(progress)
                })
                .await
        })
    };
    eventually(|| !shown.lock().unwrap().is_empty()).await;
    assert_eq!(
        shown.lock().unwrap()[0],
        Progress {
            runtime: Runtime::Voile,
            received: 5,
            total: 10
        }
    );

    cancel.cancel();

    assert_eq!(getting.await.unwrap(), Err(Failure::Cancelled));
    assert!(fake.in_place().is_empty());
    // The same token gets nothing more; a fresh one downloads again.
    assert_eq!(
        runtimes
            .get::<Epic>(Platform::Windows, &cancel, |_| {})
            .await,
        Err(Failure::Cancelled)
    );
    assert_eq!(*events.lock().unwrap(), ["voile"]);
    fake.release();
    runtimes
        .get::<Epic>(Platform::Windows, &CancelToken::new(), |_| {})
        .await
        .unwrap();
    assert_eq!(*events.lock().unwrap(), ["voile", "voile"]);
    assert_eq!(fake.in_place(), [Runtime::Voile]);
}

#[tokio::test]
async fn a_failed_download_ends_the_wait_with_its_own_failure_before_the_next_runtime() {
    let (events, record) = recorded();
    let fake = FakeRuntimes::new(&[], record);
    let failure = Failure::Failed("backend.steam.components.downloadFailed".into());
    fake.fail(failure.clone());
    let runtimes = Runtimes::from_source(fake);

    let got = runtimes
        .get::<Steam>(Platform::Windows, &CancelToken::new(), |_| {})
        .await;

    assert_eq!(got, Err(failure));
    assert_eq!(*events.lock().unwrap(), ["steam components"]);
}

#[tokio::test]
async fn a_transfer_keeps_the_voile_releases_a_newer_one_replaced() {
    let (events, record) = recorded();
    let runtimes = Runtimes::from_source(FakeRuntimes::new(&[], record));

    for _ in 0..2 {
        runtimes
            .get::<Epic>(Platform::Windows, &CancelToken::new(), |_| {})
            .await
            .unwrap();
    }

    assert_eq!(*events.lock().unwrap(), ["voile"]);
}

#[tokio::test]
async fn a_launch_removes_the_replaced_voile_releases_once_no_game_may_run_from_one() {
    let (events, record) = recorded();
    let runtimes = Runtimes::from_source(FakeRuntimes::new(&[], record));
    let running = Arc::new(AtomicBool::new(true));
    let watched = running.clone();
    runtimes.watch_sessions(move || watched.load(Ordering::Acquire));
    runtimes.watch_sessions(|| false);
    let launch = |platform: Platform| {
        let runtimes = runtimes.clone();
        async move {
            runtimes
                .get_for_launch::<Epic>(platform, None, &CancelToken::new(), |_| {}, never_asked)
                .await
                .unwrap()
        }
    };

    launch(Platform::Windows).await;
    assert_eq!(*events.lock().unwrap(), ["voile"], "a game may run");

    running.store(false, Ordering::Release);
    // Voile is in place now: the releases go all the same.
    launch(Platform::Windows).await;
    assert_eq!(*events.lock().unwrap(), ["voile", "remove replaced"]);

    launch(Platform::Mac).await;
    assert_eq!(
        *events.lock().unwrap(),
        ["voile", "remove replaced"],
        "a Mac build needs no Voile"
    );
}

#[tokio::test]
async fn a_failed_or_cancelled_launch_removes_nothing() {
    let (events, record) = recorded();
    let fake = FakeRuntimes::new(&[], record);
    fake.fail(Failure::Failed("backend.voile.downloadFailed".into()));
    let runtimes = Runtimes::from_source(fake);

    let failed = runtimes
        .get_for_launch::<Gog>(
            Platform::Windows,
            None,
            &CancelToken::new(),
            |_| {},
            never_asked,
        )
        .await;
    let cancel = CancelToken::new();
    cancel.cancel();
    let cancelled = runtimes
        .get_for_launch::<Gog>(Platform::Windows, None, &cancel, |_| {}, never_asked)
        .await;

    assert_eq!(
        failed,
        Err(Failure::Failed("backend.voile.downloadFailed".into()))
    );
    assert_eq!(cancelled, Err(Failure::Cancelled));
    assert_eq!(*events.lock().unwrap(), ["voile"]);
}

#[tokio::test]
async fn a_launch_reads_the_feed_and_the_profiles_before_its_game_is_read() {
    let (events, record) = recorded();
    let runtimes = Runtimes::from_source(FakeRuntimes::new(&[Runtime::Voile], record));
    runtimes.refresh_before_launch().await;
    assert_eq!(*events.lock().unwrap(), ["refresh"]);
}

/// Runtimes whose Voile is in place while a newer release is offered.
struct OutdatedVoile {
    events: Arc<Mutex<Vec<String>>>,
    fake: Arc<FakeRuntimes>,
    runtimes: Arc<Runtimes>,
}

fn outdated_voile() -> OutdatedVoile {
    let (events, record) = recorded();
    let fake = FakeRuntimes::new(&[], record);
    fake.outdate(Runtime::Voile);
    let runtimes = Runtimes::from_source(fake.clone());
    OutdatedVoile {
        events,
        fake,
        runtimes,
    }
}

/// A question the player answers with `answer` at once, and the updates it
/// was asked about.
fn answering(
    answer: Answer,
) -> (
    Arc<Mutex<Vec<Update>>>,
    impl Fn(Update) -> oneshot::Receiver<Answer> + Send,
) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asking = asked.clone();
    (asked, move |update| {
        asking.lock().unwrap().push(update);
        let (sender, receiver) = oneshot::channel();
        sender.send(answer).unwrap();
        receiver
    })
}

/// What `FakeRuntimes` offers over a release it outdated, which the game
/// needs when `required`.
pub(crate) fn fake_offer(required: bool) -> Update {
    Update {
        version: "v2".into(),
        required,
        releases: vec![crate::voile::Notes {
            version: "v2".into(),
            notes: "Fixes.".into(),
        }],
    }
}

#[tokio::test]
async fn a_skipped_newer_voile_starts_the_game_in_the_release_in_place_and_is_offered_again() {
    let OutdatedVoile {
        events,
        fake,
        runtimes,
    } = outdated_voile();
    let (asked, ask) = answering(Answer::Skip);

    for _ in 0..2 {
        runtimes
            .get_for_launch::<Epic>(Platform::Windows, None, &CancelToken::new(), |_| {}, &ask)
            .await
            .unwrap();
    }

    assert_eq!(
        *asked.lock().unwrap(),
        [fake_offer(false), fake_offer(false)]
    );
    assert_eq!(
        *events.lock().unwrap(),
        ["remove replaced", "remove replaced"],
        "nothing downloads, now or later"
    );
    assert_eq!(
        fake.standing(Runtime::Voile, None),
        Standing::Outdated(fake_offer(false))
    );
}

#[tokio::test]
async fn a_newer_voile_the_player_takes_downloads_before_the_game_starts() {
    let OutdatedVoile {
        events,
        fake,
        runtimes,
    } = outdated_voile();
    let (asked, ask) = answering(Answer::Update);
    let shown = Arc::new(Mutex::new(Vec::new()));

    runtimes
        .get_for_launch::<Gog>(
            Platform::Windows,
            None,
            &CancelToken::new(),
            |progress| shown.lock().unwrap().push(progress.runtime),
            &ask,
        )
        .await
        .unwrap();

    assert_eq!(*asked.lock().unwrap(), [fake_offer(false)]);
    assert_eq!(*events.lock().unwrap(), ["voile", "remove replaced"]);
    assert_eq!(shown.lock().unwrap()[0], Runtime::Voile);
    assert_eq!(fake.standing(Runtime::Voile, None), Standing::Current);
}

#[tokio::test]
async fn a_launch_whose_game_needs_a_newer_voile_offers_it_as_required() {
    let OutdatedVoile {
        events,
        fake,
        runtimes,
    } = outdated_voile();
    let (asked, ask) = answering(Answer::Update);
    runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(Windows {
                voile: crate::voile::Requirement {
                    minimum: Some("v26.3.0-16"),
                    ..Default::default()
                },
                ..Default::default()
            }),
            &CancelToken::new(),
            |_| {},
            &ask,
        )
        .await
        .unwrap();
    assert_eq!(*asked.lock().unwrap(), [fake_offer(true)]);
    assert_eq!(*events.lock().unwrap(), ["voile", "remove replaced"]);
    assert_eq!(fake.standing(Runtime::Voile, None), Standing::Current);
}

#[tokio::test]
async fn a_launch_cancelled_before_or_by_the_player_s_answer_downloads_nothing() {
    let OutdatedVoile {
        events, runtimes, ..
    } = outdated_voile();
    let cancel = CancelToken::new();
    let waiting = Arc::new(Mutex::new(None));
    let asking = {
        let (runtimes, cancel, waiting) = (runtimes.clone(), cancel.clone(), waiting.clone());
        tokio::spawn(async move {
            runtimes
                .get_for_launch::<Epic>(
                    Platform::Windows,
                    None,
                    &cancel,
                    |_| {},
                    |_| {
                        let (sender, receiver) = oneshot::channel();
                        *waiting.lock().unwrap() = Some(sender);
                        receiver
                    },
                )
                .await
        })
    };
    eventually(|| waiting.lock().unwrap().is_some()).await;

    cancel.cancel();

    assert_eq!(asking.await.unwrap(), Err(Failure::Cancelled));
    let ended = runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            None,
            &CancelToken::new(),
            |_| {},
            |_| oneshot::channel().1,
        )
        .await;
    assert_eq!(ended, Err(Failure::Cancelled), "no answer will come");
    let (_, ask) = answering(Answer::Cancel);
    let declined = runtimes
        .get_for_launch::<Epic>(Platform::Windows, None, &CancelToken::new(), |_| {}, ask)
        .await;
    assert_eq!(declined, Err(Failure::Cancelled), "the player cancelled");
    assert!(events.lock().unwrap().is_empty());
}

fn windows(game: crate::profile::Game<'_>) -> Windows {
    let (_temp, root) = crate::wine::tests::installation();
    crate::wine::tests::windows_of(
        &crate::wine::tests::locations(&root),
        game,
        &root.join("game"),
    )
    .runtimes()
}

fn epic_windows(app_name: &str) -> Windows {
    windows(crate::profile::Game::Epic {
        namespace: "unlisted",
        app_name,
    })
}

#[tokio::test]
async fn skipping_a_voile_update_uses_the_selected_engines_overlay_support() {
    use crate::wine::{
        Engine,
        tests::{engine_runtime, installation, locations},
    };
    use std::fs;

    let (_temp, root) = installation();
    let locations = locations(&root);
    let release = locations.voile.join("v1.0.0-1");
    fs::create_dir_all(release.join("bin")).unwrap();
    fs::write(release.join("bin/wine"), "").unwrap();
    fs::write(release.join("runtime.json"), r#"{"version":"v1.0.0-1"}"#).unwrap();
    let runtimes = Runtimes::new(&locations);
    let mut game = epic_windows("unlisted");
    game.voile.engine = Engine::Rosetta;
    let (asked, ask) = answering(Answer::Skip);
    runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(game),
            &CancelToken::new(),
            |_| panic!("unexpected download"),
            ask,
        )
        .await
        .unwrap();
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(!locations.epic_runtime().exists());

    // A development engine can coexist with a different installed release.
    let linux = engine_runtime(&locations);
    let status = |engine| {
        runtimes.source.standing(
            Runtime::EosOverlay,
            Some(crate::voile::Requirement {
                engine,
                minimum: None,
            }),
        )
    };
    fs::write(linux.join("eos-overlay-v1"), "").unwrap();
    assert_eq!(status(Engine::Rosetta), Standing::Unsupported);
    assert_eq!(status(Engine::Linux), Standing::Missing);
    fs::remove_file(linux.join("eos-overlay-v1")).unwrap();
    fs::write(release.join("eos-overlay-v1"), "").unwrap();
    assert_eq!(status(Engine::Rosetta), Standing::Missing);
    assert_eq!(status(Engine::Linux), Standing::Unsupported);
}

#[tokio::test]
async fn an_epic_launch_gets_the_overlay_after_updating_voile() {
    let OutdatedVoile {
        events, runtimes, ..
    } = outdated_voile();
    let (_, ask) = answering(Answer::Update);
    runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(epic_windows("unlisted")),
            &CancelToken::new(),
            |_| {},
            ask,
        )
        .await
        .unwrap();
    assert_eq!(
        *events.lock().unwrap(),
        ["voile", "EOS overlay", "remove replaced"]
    );
}

#[tokio::test]
async fn only_epic_windows_installations_request_the_overlay() {
    use crate::profile::Game;
    let fake = FakeRuntimes::new(&[Runtime::Voile, Runtime::SteamComponents], |_| {});
    let runtimes = Runtimes::from_source(fake.clone());
    let cancel = CancelToken::new();
    let unexpected = |_| panic!("unexpected download");
    runtimes
        .get_for_launch::<Epic>(Platform::Mac, None, &cancel, unexpected, never_asked)
        .await
        .unwrap();
    for other in [
        Game::Steam { app_id: 42 },
        Game::Gog { product_id: "42" },
        Game::Xbox { product_id: "42" },
        Game::Added { id: "42" },
    ] {
        assert!(!windows(other).eos_overlay);
    }
    assert!(epic_windows("game").eos_overlay);
}

#[tokio::test]
async fn epic_games_retry_after_an_overlay_failure_then_reuse_the_same_download() {
    let fake = FakeRuntimes::new(&[Runtime::Voile], |_| {});
    let runtimes = Runtimes::from_source(fake.clone());
    let cancel = CancelToken::new();
    let unexpected = |_| panic!("unexpected download");
    fake.fail(Failure::Failed("offline".into()));
    let progress = Mutex::new(Vec::new());
    let shown = |p: Progress| progress.lock().unwrap().push(p.runtime);
    runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(epic_windows("first")),
            &cancel,
            shown,
            never_asked,
        )
        .await
        .unwrap();
    assert_eq!(fake.in_place(), [Runtime::Voile]);
    assert!(progress.lock().unwrap().contains(&Runtime::EosOverlay));

    runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(epic_windows("second")),
            &cancel,
            shown,
            never_asked,
        )
        .await
        .unwrap();
    assert_eq!(fake.in_place(), [Runtime::Voile, Runtime::EosOverlay]);
    runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(epic_windows("first")),
            &cancel,
            unexpected,
            never_asked,
        )
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn overlay_bytes_on_the_wire_keep_a_slow_download_alive_without_inflating_installed_bytes() {
    let fake = FakeRuntimes::new(&[Runtime::Voile], |_| {});
    let runtimes = Runtimes::from_source(fake.clone());
    fake.hold();
    let started = tokio::time::Instant::now();
    runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(epic_windows("slow")),
            &CancelToken::new(),
            |progress| {
                assert_eq!(progress.runtime, Runtime::EosOverlay);
                assert_eq!((progress.received, progress.total), (5, 10));
                if started.elapsed() > OVERLAY_STALL {
                    fake.release();
                } else if started.elapsed() >= OVERLAY_STALL / 2 {
                    fake.0.lock().unwrap().network_bytes = 1;
                }
            },
            never_asked,
        )
        .await
        .unwrap();
    assert!(fake.in_place().contains(&Runtime::EosOverlay));
}

#[tokio::test(start_paused = true)]
async fn a_stalled_overlay_download_lets_the_game_start_but_the_player_can_cancel_the_launch() {
    let fake = FakeRuntimes::new(&[Runtime::Voile], |_| {});
    let runtimes = Runtimes::from_source(fake.clone());
    fake.hold();
    let cancel = CancelToken::new();
    let started = tokio::time::Instant::now();
    runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(epic_windows("first")),
            &cancel,
            |_| {},
            never_asked,
        )
        .await
        .unwrap();
    assert!(started.elapsed() >= OVERLAY_STALL);
    assert!(!cancel.is_cancelled());
    assert!(!fake.in_place().contains(&Runtime::EosOverlay));
    let cancelled = runtimes
        .get_for_launch::<Epic>(
            Platform::Windows,
            Some(epic_windows("first")),
            &cancel,
            |_| cancel.cancel(),
            never_asked,
        )
        .await;
    assert_eq!(cancelled, Err(Failure::Cancelled));
}
