//! One account's installed games of one storefront, and the actions on them:
//! Transfers, moves into the games folder, launches, uninstalls and Cloud
//! maintenance. Every action, and the download queue's turns, ask one
//! Reservation rule, whose gate the state publishes so the UI shows exactly
//! what may start. The account's Installation receipts live in its receipt
//! book, and each action names one of them: the Transfers it needs are built
//! here and wait in the process's download queue. So is the account's one
//! Cloud question, whichever sync asks it. Its update watch says when the
//! storefront is asked for newer builds, what it then knows of them, and
//! which Obelisk installs on its own. The storefront's other accounts signed
//! in at once are its neighbours: they share its installations.
mod neighbours;
mod receipt;
mod receipt_book;
mod recovery;
mod reservation;
mod update_watch;

use crate::{
    cloud, cloud_status, explain,
    games_folder::{GamesFolder, Resident},
    launch_settings,
    queue::{self, DownloadQueue, Owner},
    runtimes::{self, Runtime},
    sessions::{self, Admission, Canceller, Failure, Sessions},
};
use neighbours::Neighbours;
use obelisk_core::{
    Platform,
    build_choice::MAC_REFUSED,
    installation::TransferProgress,
    platform::Spelling,
    transfer::{CancelToken, TransferState},
};
pub use receipt::{Offer, Receipt, Transfer};
use receipt_book::ReceiptBook;
use reservation::{Claims, Reservation};
pub use reservation::{Gate, Opening};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;
use update_watch::{Asked, UpdateWatch};

/// How often a running Transfer's progress is read.
const PROGRESS: Duration = Duration::from_millis(250);
/// How long one installation's update check may take. A launch that waits
/// longer starts the installed build.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(15);

pub use crate::sessions::BoxFuture;

/// What a storefront adds to its installations.
pub trait Storefront: sessions::Storefront {
    /// What an Offer, a Transfer and an Installation receipt name of one game
    /// beside its platform: Steam's app and depot language, Epic's catalog
    /// item, GOG's product. The receipt file keeps its fields beside the
    /// receipt's own.
    type Product: Clone + fmt::Debug + PartialEq + Eq + Serialize + DeserializeOwned + Send + Sync;
    /// How the storefront spells a platform in its receipt file, receipt ids
    /// and folder names: its kit's.
    const PLATFORM: Spelling;
    /// Shown when the receipt file cannot be read, or saved.
    const RECEIPTS_UNAVAILABLE: &'static str;
    const RECEIPTS_NOT_SAVED: &'static str;
    /// Where its installations go, inside the games folder.
    const GAMES_DIRECTORY: &'static str;
    /// The storefront, as the download queue shows it.
    const QUEUE: queue::Storefront;
    /// What a launch may ask its game to join, such as a friend's lobby.
    type Join: Clone + fmt::Debug + Send + Sync + 'static;

    /// The game `product` names.
    fn product_game(product: &Self::Product) -> Self::Game;
    /// The game `product` names, as Obelisk's profiles look it up.
    fn profile_game(product: &Self::Product) -> crate::profile::Game<'_>;
    /// An installation's id, one per game and platform, as Swift names it.
    fn receipt_id(game: &Self::Game, platform: Platform) -> String;
    /// The name a Transfer's progress gives the game.
    fn transfer_name(game: &Self::Game) -> String;
    /// Reconstructs an account receipt from a completed Transfer in its own
    /// folder. The account and the folder name are checked by recovery.
    fn recover(directory: &Path) -> Option<Receipt<Self>>;
    /// Whether the storefront serves `version` of a game: its current one
    /// alone, unless it says otherwise. A Transfer of another one fails
    /// before it begins.
    fn serves(version: &obelisk_core::Version) -> bool {
        version.is_current()
    }
    /// Fills in what an older receipt file did not record, from the
    /// installation itself. `true` when it changed the receipt.
    fn complete(receipt: &mut Receipt<Self>) -> bool {
        let _ = receipt;
        false
    }
}

/// A storefront's part of one account's installations: where its games
/// live, and what its session does for them. Steam's and Epic's are
/// `steam::content` and `epic::content`.
pub trait Content<S: Storefront>: Send + Sync {
    /// Starts `transfer` before its runtimes: renews and saves the account's
    /// credentials for a storefront whose session rotates them, and returns
    /// the platform of the build it installs, the one it names or else the
    /// one the storefront picks.
    fn begin<'a>(&'a self, transfer: &'a Transfer<S>) -> BoxFuture<'a, Result<Platform, Failure>>;
    /// Downloads the game's files of `transfer`, whose platform is settled
    /// and whose runtimes are in place, and returns the receipt of the
    /// completed installation.
    fn download<'a>(
        &'a self,
        transfer: &'a Transfer<S>,
    ) -> BoxFuture<'a, Result<Receipt<S>, Failure>>;
    /// The progress of the game's files.
    fn progress(&self) -> Option<TransferProgress>;
    /// Stops the Transfer's account calls and the download of its files.
    fn cancel(&self);
    /// Whether the storefront offers a newer build than the one `receipt`
    /// installed. It asks the storefront, never reads the game's files.
    fn update_available<'a>(
        &'a self,
        receipt: &'a Receipt<S>,
    ) -> BoxFuture<'a, Result<bool, Failure>>;
    /// Waits until the storefront's session reaches it through another
    /// connection than `connection`, and returns that one's number; the
    /// first is 0. Only Steam's account session connects again by itself:
    /// the others never return.
    fn reconnected(&self, connection: u64) -> BoxFuture<'_, u64> {
        let _ = connection;
        Box::pin(std::future::pending())
    }
    /// Hands a verified installation to its supervisor for its admission, its
    /// game joining `join` when set, and returns once the session is finished.
    fn launch<'a>(
        &'a self,
        receipt: &'a Receipt<S>,
        admission: Admission<S>,
        join: Option<&'a S::Join>,
    ) -> BoxFuture<'a, Result<(), Failure>>;
    /// The account's Cloud saves between Game sessions. None for a
    /// storefront that keeps no Cloud saves for Obelisk yet.
    fn cloud(&self) -> Option<Box<dyn cloud::saves::Saves<S> + '_>> {
        None
    }
    /// The dedicated folder name the storefront installed `receipt` into.
    fn directory_name(&self, receipt: &Receipt<S>) -> String;
    /// Follows the installation `receipt` names, which moved from `from`:
    /// what Obelisk keeps of it by its folder names its new place. It blocks
    /// on file writes.
    fn relocated(&self, receipt: &Receipt<S>, from: &Path) -> Result<(), String>;
    /// Deletes a Windows installation's Wine prefix once its folder is gone.
    /// `None` when the installation has none.
    fn remove_prefix(&self, receipt: &Receipt<S>) -> Option<Result<(), String>>;
}

/// Cloud maintenance of one game, which the player asked for: its sync's
/// progress and the Cloud question it waits on.
#[derive(Clone, Debug, PartialEq)]
pub struct Maintenance<S: Storefront> {
    pub game: S::Game,
    pub cloud: cloud::Status,
}

/// Why a Cloud sync runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncKind {
    /// Before a launch's game starts.
    Launch,
    /// After its game exited.
    Exit,
    /// On the player's request.
    Maintenance,
}

/// What a Cloud question asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestionKind {
    /// Which saves to keep.
    Conflict,
    /// Whether to retry, cancel or launch anyway after a launch check failed.
    Failed,
}

/// The one Cloud question the account asks, until it has its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub decision_id: u64,
    pub kind: QuestionKind,
    /// Localization key of what the sync reports.
    pub error: Option<String>,
    pub choices: Vec<cloud::Choice>,
}

/// The account's Cloud sync running now, whichever asks: a launch's, an
/// exit's or a maintenance's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudSync<G> {
    pub game: G,
    pub kind: SyncKind,
    /// Binds a cancellation to the sync as it shows now.
    pub decision_id: u64,
    /// It compares or transfers saves now.
    pub working: bool,
    /// Its Game session's control connection was lost: nothing reaches it.
    pub reconnecting: bool,
    /// The player may cancel it: a launch check still in progress.
    pub cancellable: bool,
    pub question: Option<Question>,
}

/// A failure the player sees, and what it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// A storefront's localization key.
    Storefront(String),
    /// The chosen folder could not be created.
    DownloadDirectory(String),
    /// An uninstall failed for this reason, a localization key.
    Uninstall(String),
    /// A move into the games folder failed for this reason, a localization
    /// key or the system's message.
    Move(String),
    /// The games folder's disk is not connected: this folder.
    GamesFolderUnavailable(PathBuf),
}

/// Everything the account's installations present. `revision` grows with
/// every change.
#[derive(Clone, Debug, PartialEq)]
pub struct State<S: Storefront> {
    pub revision: u64,
    /// What the receipt book shows: the installations whose disk is connected.
    pub receipts: Vec<Receipt<S>>,
    /// The last Transfer progress.
    pub transfer: Option<TransferProgress>,
    /// The game the last Transfer progress belongs to.
    pub transfer_game: Option<S::Game>,
    pub downloading: bool,
    pub launching: bool,
    /// The launch runs a Transfer first: it repairs an interrupted one, or
    /// installs the storefront's newer build.
    pub verifying_before_launch: bool,
    pub launch_game: Option<S::Game>,
    pub uninstall_game: Option<S::Game>,
    /// A Transfer that stopped before its receipt, which the player can resume.
    pub last_download: Option<Transfer<S>>,
    /// The records of the new installations whose Transfer has not
    /// succeeded yet, kept apart from the installed games' receipts: their
    /// files stay in their folder until the player resumes or deletes them,
    /// even after Obelisk quits.
    pub incomplete: Vec<Receipt<S>>,
    /// The failure shown, until the next action clears it.
    pub report: Option<Report>,
    /// A storage warning, a localization key, with an id that changes each
    /// time one is raised.
    pub warning: Option<(u64, String)>,
    pub maintenance: Option<Maintenance<S>>,
    pub gate: Gate<S::Game>,
    pub cloud_sync: Option<CloudSync<S::Game>>,
    /// The receipts whose storefront offers a newer build, by their id.
    pub updates: Vec<String>,
    /// The games whose Transfer waits in the download queue.
    pub queued: Vec<QueuedTransfer<S::Game>>,
}

/// A game whose Transfer waits in the download queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedTransfer<G> {
    pub game: G,
    /// The build it installs, where it is known before the storefront picks:
    /// the game's other build still launches meanwhile.
    pub build: Option<Platform>,
    /// The version it installs.
    pub version: obelisk_core::Version,
}

/// One of the account's Transfers in the download queue.
struct Queued<S: Storefront> {
    id: u64,
    transfer: Transfer<S>,
    job: Job,
}

impl<S: Storefront> Queued<S> {
    /// Its game, as a game's page shows it queued.
    fn shown(&self) -> QueuedTransfer<S::Game> {
        QueuedTransfer {
            game: self.transfer.game(),
            build: self.transfer.build(),
            version: self.transfer.version.clone(),
        }
    }
}

/// What a queued Transfer does once its turn comes.
#[derive(PartialEq)]
enum Job {
    /// It transfers files. `automatic` names the receipt Obelisk updates on
    /// its own.
    Transfer { automatic: Option<String> },
    /// A launch's own Transfer, which the launch runs itself.
    Launch,
    /// It moves the installation `transfer` lands on into the games folder,
    /// rather than transferring files.
    Move,
}

impl Job {
    /// The receipt Obelisk updates on its own with it, by its id.
    fn automatic(&self) -> Option<&str> {
        match self {
            Job::Transfer { automatic } => automatic.as_deref(),
            Job::Launch | Job::Move => None,
        }
    }
}

/// Where an account's Transfers queue, and how the queue names them.
pub struct Queueing<S: Storefront> {
    pub queue: Arc<DownloadQueue>,
    /// The account, as the queue shows it.
    pub account: String,
    /// A game, as the queue shows it.
    pub name: fn(&S::Game) -> String,
}

struct Inner<S: Storefront> {
    /// Its `receipts` and `incomplete` show what `book` holds as of the last
    /// `Shared::show_book`, the only code that writes them: a change to the
    /// book reads the book.
    state: State<S>,
    /// The account's receipts and the files that keep them.
    book: ReceiptBook<S>,
    signed_out: bool,
    /// A DEBUG diagnostic fences the storefront like a Game session would.
    diagnostic: bool,
    /// Stops the Transfer under way, its runtimes included.
    transfer_cancel: CancelToken,
    /// The player stopped the launch still preparing.
    launch_cancelled: bool,
    /// Cancels the launch still preparing.
    launch: Option<Canceller<S>>,
    warnings: u64,
    /// The running maintenance, which its number tells from a later one.
    maintenance: Option<(u64, Arc<cloud::Control>)>,
    maintenances: u64,
    /// The last question answered, by the sync that asked it: it no longer
    /// shows, until that sync asks another.
    answered: Option<(String, u64)>,
    /// The account's update watch. The state's `updates` show what it knows
    /// as of the last `Shared::update`, the only code that writes them.
    updates: UpdateWatch,
    /// The account's Transfers in the download queue, waiting or running.
    queued: Vec<Queued<S>>,
    /// The queue id of the account's Transfer under way.
    running: Option<u64>,
    /// The games the account's library lists: it takes the receipt of the
    /// installations its neighbours hold of them.
    listed: Vec<S::Game>,
    /// What the change under way did to installations its neighbours may
    /// hold too, which `Shared::update` tells them once it has unlocked.
    told: Vec<Told<S>>,
}

struct Shared<S: Storefront> {
    inner: Mutex<Inner<S>>,
    published: watch::Sender<State<S>>,
    content: Arc<dyn Content<S>>,
    sessions: Arc<Sessions<S>>,
    account: S::Account,
    /// The storefront's accounts signed in at once, and the account's seat
    /// among them.
    neighbours: Arc<Neighbours<S>>,
    seat: u64,
    /// Where new installations go and every installation moves, inside
    /// Obelisk's library directory unless the player chose another.
    folder: Arc<GamesFolder>,
    /// Obelisk's library directory and the user's home: never removed.
    protected: Vec<PathBuf>,
    queueing: Queueing<S>,
    /// A new library or a disk change may reveal unindexed installations.
    recover: watch::Sender<()>,
    /// The tasks that follow the Game sessions, the state, the storefront
    /// session's connections and the neighbours' claims.
    watchers: Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

/// What the download queue asks of an account's installations.
impl<S: Storefront> Owner for Shared<S> {
    /// Whether the queued Transfer `id` may start now, as the Reservation
    /// says.
    fn ready(&self, id: u64) -> bool {
        let inner = self.inner.lock().unwrap();
        inner
            .queued
            .iter()
            .find(|queued| queued.id == id)
            .is_some_and(|queued| {
                self.reservation(&inner)
                    .starts(&queued.transfer.game(), &queued.job)
            })
    }

    /// Starts the queued Transfer `id`, whose turn came.
    fn start(self: Arc<Self>, id: u64) {
        let moving = self.update(|inner| {
            let queued = inner.queued.iter().find(|queued| queued.id == id)?;
            (queued.job == Job::Move).then(|| queued.transfer.clone())
        });
        if let Some(transfer) = moving {
            // A move goes to the games folder as its turn comes.
            let folder = self.folder.path();
            runtime().spawn(async move { self.relocate(id, &transfer, &folder).await });
            return;
        }
        let started = self.update(|inner| {
            let queued = inner.queued.iter().find(|queued| queued.id == id)?;
            let transfer = queued.transfer.clone();
            let automatic = queued.job.automatic().is_some();
            inner.updates.started(&queued.job);
            self.begin_in(inner, id, &transfer);
            Some((transfer, automatic))
        });
        let Some((transfer, automatic)) = started else {
            self.queueing.queue.finished(id);
            return;
        };
        runtime().spawn(async move {
            let outcome = self.run(id, &transfer).await;
            self.update(|inner| {
                if let Err(Failure::Failed(key)) = outcome
                    && !automatic
                    && !inner.transfer_cancel.is_cancelled()
                    && !inner.signed_out
                {
                    inner.state.report = Some(Report::Storefront(key));
                }
            });
        });
    }

    /// Stops the Transfer `id` when it is the one under way.
    fn stop(&self, id: u64) {
        let stopping = self.update(|inner| {
            let stopping = inner.running == Some(id);
            if stopping {
                inner.transfer_cancel.cancel();
            }
            // A move has no storefront call to stop.
            stopping
                && inner
                    .queued
                    .iter()
                    .any(|queued| queued.id == id && queued.job != Job::Move)
        });
        if stopping {
            self.content.cancel();
        }
    }

    fn removed(&self, id: u64) {
        self.update(|inner| inner.queued.retain(|queued| queued.id != id));
    }
}

impl<S: Storefront> Drop for Shared<S> {
    fn drop(&mut self) {
        for watcher in self.watchers.lock().unwrap().drain(..) {
            watcher.abort();
        }
        self.neighbours.leave(self.seat);
    }
}

/// The runtime every installation action runs on.
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("obelisk-installations")
            .enable_all()
            .build()
            .expect("the installations runtime starts")
    })
}

impl<S: Storefront> Shared<S> {
    /// Applies `change`, publishes the state it leaves, and tells the
    /// neighbours what it did to the installations they may hold too. One
    /// change runs at a time among the storefront's accounts, so what a
    /// change reads of its neighbours' claims still holds when it posts its
    /// own.
    fn update<T>(&self, change: impl FnOnce(&mut Inner<S>) -> T) -> T {
        let turn = self.neighbours.turn();
        let mut inner = self.inner.lock().unwrap();
        let before = inner.state.clone();
        let result = change(&mut inner);
        Self::show_book(&mut inner);
        inner.state.downloading = inner.running.is_some();
        let sessions = self.sessions.state();
        let own = Claims::of(&inner);
        let neighbours = self.neighbours.claims(&self.account);
        inner.state.gate = Reservation::of(&inner, &sessions, &own, &neighbours).gate();
        self.neighbours.claim(self.seat, own);
        inner.state.cloud_sync = cloud_sync(&inner, &sessions, &self.account);
        if inner.state.receipts != before.receipts {
            let Inner { updates, book, .. } = &mut *inner;
            updates.receipts_changed(book.shown());
        }
        if inner.state.updates != inner.updates.known() {
            inner.state.updates = inner.updates.known().to_vec();
        }
        // A game whose move waits still launches until its turn. A
        // neighbour's Transfer of a game shows as queued here too, under way
        // or not: its progress is the neighbour's to show.
        let waiting = inner.queued.iter().filter(|waiting| {
            Some(waiting.id) != inner.running && matches!(waiting.job, Job::Transfer { .. })
        });
        let theirs = neighbours.iter().flat_map(|claims| &claims.transfers);
        let mut queued: Vec<QueuedTransfer<S::Game>> = Vec::new();
        for transfer in waiting.map(Queued::shown).chain(theirs.cloned()) {
            if !queued.iter().any(|queued| queued.game == transfer.game) {
                queued.push(transfer);
            }
        }
        inner.state.queued = queued;
        let mut after = inner.state.clone();
        after.revision = before.revision;
        if after != before {
            inner.state.revision += 1;
            self.published.send_replace(inner.state.clone());
        }
        let told = std::mem::take(&mut inner.told);
        // A neighbour's change runs as any other: no lock is held.
        drop(inner);
        drop(turn);
        self.tell(&told);
        result
    }

    /// Tells the neighbours what the account did to installations they may
    /// hold too.
    fn tell(&self, told: &[Told<S>]) {
        if told.is_empty() {
            return;
        }
        for neighbour in self.neighbours.of(&self.account) {
            neighbour.update(|inner| told.iter().for_each(|told| inner.take(told)));
        }
    }

    fn warn(inner: &mut Inner<S>, key: &str) {
        inner.warnings += 1;
        inner.state.warning = Some((inner.warnings, key.to_owned()));
    }

    /// Shows what the receipt book holds, and raises the warnings its writes
    /// queued.
    fn show_book(inner: &mut Inner<S>) {
        for key in inner.book.take_warnings() {
            Self::warn(inner, key);
        }
        if inner.state.receipts != inner.book.shown() {
            inner.state.receipts = inner.book.shown().to_vec();
        }
        if inner.state.incomplete != inner.book.incomplete() {
            inner.state.incomplete = inner.book.incomplete().to_vec();
        }
    }

    /// Records the new installation `transfer`, whose platform is settled,
    /// as incomplete before its files arrive: a download Obelisk quits
    /// during still resumes where it stopped, or has its files deleted. A
    /// folder already there is not this download's: its folder carries no
    /// account, so it may be another account's installation.
    fn record_incomplete(&self, inner: &mut Inner<S>, transfer: &Transfer<S>) {
        let Some(platform) = transfer.platform else {
            return;
        };
        if inner.book.landing_or_incomplete(transfer).is_some() {
            return;
        }
        let mut receipt = Receipt {
            product: transfer.product.clone(),
            name: transfer.name.clone(),
            directory: String::new(),
            platform,
            total_bytes: 0,
            needs_verification: true,
            version: transfer.version.clone(),
        };
        let directory = transfer
            .directory
            .join(self.content.directory_name(&receipt));
        if directory.exists() {
            return;
        }
        receipt.directory = directory.to_string_lossy().into_owned();
        inner.book.began(receipt);
    }

    /// Marks `game`'s files as going, when the gate lets them.
    fn begin_removal(&self, inner: &mut Inner<S>, game: S::Game) -> bool {
        if !self.gate(inner).uninstall.allows(&game) {
            return false;
        }
        inner.state.uninstall_game = Some(game);
        inner.state.report = None;
        true
    }

    /// What holds the installations now, which every action and the
    /// download queue's turns ask.
    fn reservation(&self, inner: &Inner<S>) -> Reservation<S::Game> {
        Reservation::of(
            inner,
            &self.sessions.state(),
            &Claims::of(inner),
            &self.neighbours.claims(&self.account),
        )
    }

    /// What may start now, which each action asks before it starts.
    fn gate(&self, inner: &Inner<S>) -> Gate<S::Game> {
        self.reservation(inner).gate()
    }

    /// Shows maintenance `number`'s progress while it runs. Retry and Launch
    /// anyway belong to a launch.
    fn show_maintenance(&self, number: u64, mut status: cloud::Status) {
        status
            .allowed_choices
            .retain(|choice| !matches!(choice, cloud::Choice::Retry | cloud::Choice::LaunchAnyway));
        self.update(|inner| {
            if inner
                .maintenance
                .as_ref()
                .is_some_and(|(running, _)| *running == number)
                && let Some(maintenance) = &mut inner.state.maintenance
            {
                maintenance.cloud = status;
            }
        });
    }

    /// Marks the queued Transfer `id`'s game before its first progress
    /// snapshot arrives.
    fn begin_in(&self, inner: &mut Inner<S>, id: u64, transfer: &Transfer<S>) {
        inner.running = Some(id);
        inner.transfer_cancel = CancelToken::new();
        inner.state.last_download = Some(transfer.clone());
        inner.state.transfer_game = Some(transfer.game());
        inner.state.transfer = Some(TransferProgress::new(transfer.progress_name()));
        inner.book.unverified(transfer);
        if let Some(receipt) = inner.book.landing(transfer).cloned() {
            let automatic = inner
                .queued
                .iter()
                .any(|queued| queued.id == id && queued.job.automatic().is_some());
            inner.told.push(Told::Started { receipt, automatic });
        }
    }

    /// What the queue shows of `transfer`.
    fn queue_request(
        &self,
        transfer: &Transfer<S>,
        kind: queue::Kind,
        automatic: bool,
    ) -> queue::Request {
        queue::Request {
            storefront: S::QUEUE,
            account: self.queueing.account.clone(),
            game: (self.queueing.name)(&transfer.game()),
            name: transfer.shown_name(),
            kind,
            automatic,
        }
    }

    /// Queues `transfer` when the gate lets it. `automatic` names the receipt
    /// Obelisk updates on its own: its failure shows only on its game, and it
    /// waits for the next update check.
    fn download(self: &Arc<Self>, transfer: Transfer<S>, automatic: Option<String>) {
        let queued = self.update(|inner| {
            let game = transfer.game();
            if !self.gate(inner).modify.allows(&game) {
                return false;
            }
            if !transfer.directory.is_dir() && !self.folder.connected() {
                if automatic.is_none() {
                    inner.state.report = Some(Report::GamesFolderUnavailable(self.folder.path()));
                }
                return false;
            }
            if let Err(error) = std::fs::create_dir_all(&transfer.directory) {
                if automatic.is_none() {
                    inner.state.report = Some(Report::DownloadDirectory(error.to_string()));
                }
                return false;
            }
            if automatic.is_none() {
                inner.state.report = None;
            }
            let kind = inner.updates.transfer_kind(inner.book.landing(&transfer));
            // The queue calls no owner while it adds: the game is queued at once.
            let id = self.queueing.queue.push(
                &self.owner(),
                self.queue_request(&transfer, kind, automatic.is_some()),
            );
            inner.queued.push(Queued {
                id,
                transfer: transfer.clone(),
                job: Job::Transfer {
                    automatic: automatic.clone(),
                },
            });
            true
        });
        if queued {
            self.queueing.queue.advance();
        }
    }

    /// Runs a launch's own Transfer: it goes first in the queue, and the one
    /// under way pauses until it is done. A Transfer of the game already
    /// queued becomes this one.
    async fn launch_transfer(
        self: &Arc<Self>,
        transfer: &Transfer<S>,
        kind: queue::Kind,
    ) -> Result<Receipt<S>, Failure> {
        let game = transfer.game();
        // The game's move waits behind it.
        let superseded: Vec<u64> = self.update(|inner| {
            inner
                .queued
                .iter()
                .filter(|queued| {
                    queued.transfer.game() == game
                        && queued.job != Job::Move
                        // The install of the game's other build or version
                        // keeps its place.
                        && queued.transfer.version == transfer.version
                        && queued
                            .transfer
                            .build()
                            .is_none_or(|build| Some(build) == transfer.build())
                })
                .map(|queued| queued.id)
                .collect()
        });
        for id in superseded {
            self.queueing.queue.remove(id);
        }
        let (id, turn) = self
            .queueing
            .queue
            .push_first(&self.owner(), self.queue_request(transfer, kind, false));
        self.update(|inner| {
            inner.queued.push(Queued {
                id,
                transfer: transfer.clone(),
                job: Job::Launch,
            })
        });
        if turn.await.is_err() {
            self.update(|inner| inner.queued.retain(|queued| queued.id != id));
            return Err(Failure::Cancelled);
        }
        self.update(|inner| self.begin_in(inner, id, transfer));
        self.run(id, transfer).await
    }

    /// Runs the queued Transfer `id` `begin_in` announced, and ends it in
    /// the queue. One the queue stopped to pause it stays queued.
    async fn run(self: &Arc<Self>, id: u64, transfer: &Transfer<S>) -> Result<Receipt<S>, Failure> {
        let outcome = self.perform(transfer).await;
        self.finish(id);
        outcome
    }

    /// Ends the queued Transfer `id` in the queue. One the queue stopped to
    /// pause it stays queued.
    fn finish(&self, id: u64) {
        if !self.queueing.queue.finished(id) {
            self.update(|inner| inner.queued.retain(|queued| queued.id != id));
        }
    }

    fn owner(self: &Arc<Self>) -> Arc<dyn Owner> {
        self.clone()
    }

    /// Queues the Transfer of every installation with a newer build when the
    /// player keeps games up to date. The queue runs them one at a time, and
    /// holds them while a game runs.
    fn update_automatically(self: &Arc<Self>) {
        let transfers: Vec<(Transfer<S>, String)> = {
            let inner = self.inner.lock().unwrap();
            let modify = self.gate(&inner).modify;
            inner
                .updates
                .due(inner.book.shown(), &modify)
                .map(|receipt| {
                    let transfer = inner
                        .resumable(&receipt.game())
                        .filter(|stopped| stopped.lands_on(receipt))
                        .unwrap_or_else(|| receipt.transfer());
                    (transfer, receipt.id())
                })
                .collect()
        };
        for (transfer, id) in transfers {
            self.download(transfer, Some(id));
        }
    }

    /// Whether the storefront offers a newer build of `receipt`'s
    /// installation. `None` when it could not tell in time. A past build
    /// never updates: the storefront is not asked.
    async fn ask_update(&self, receipt: &Receipt<S>) -> Option<bool> {
        if receipt.version.is_pinned() {
            return Some(false);
        }
        tokio::time::timeout(UPDATE_TIMEOUT, self.content.update_available(receipt))
            .await
            .ok()?
            .ok()
    }

    /// Asks whether each installation has a newer build, when the update
    /// watch lets a check start: `asked` tells why. A signed-out account
    /// asks nothing.
    fn check_updates(self: &Arc<Self>, asked: Asked) {
        let started = self.update(|inner| {
            if inner.signed_out {
                return None;
            }
            let Inner { updates, book, .. } = inner;
            updates.check(asked, Instant::now(), book.shown())
        });
        let Some(receipts) = started else {
            return;
        };
        let shared = self.clone();
        runtime().spawn(async move {
            // Every installation is asked at once, each within its timeout.
            let mut checks = tokio::task::JoinSet::new();
            for receipt in receipts {
                let shared = shared.clone();
                checks.spawn(async move {
                    let available = shared.ask_update(&receipt).await;
                    (receipt, available)
                });
            }
            let mut found = Vec::new();
            while let Some(checked) = checks.join_next().await {
                if let Ok((receipt, Some(available))) = checked {
                    found.push((receipt, available));
                }
            }
            // The answers are read against the receipts as they are now: a
            // Transfer may have replaced one while the storefront was asked.
            let again = shared.update(|inner| {
                let Inner { updates, book, .. } = inner;
                updates.checked(Instant::now(), found, book.shown())
            });
            shared.update_automatically();
            if again {
                shared.check_updates(Asked::Reconnected);
            }
        });
    }

    /// Asks whether `receipt`'s installation has a newer build, and records it.
    async fn newer_build(&self, receipt: &Receipt<S>) -> Option<bool> {
        let available = self.ask_update(receipt).await?;
        self.update(|inner| inner.updates.learned(receipt.id(), available));
        Some(available)
    }

    /// Runs the Transfer `begin_in` announced, whose turn came in the queue:
    /// the storefront begins it, its runtimes come, then the game's files.
    async fn perform(self: &Arc<Self>, transfer: &Transfer<S>) -> Result<Receipt<S>, Failure> {
        let name = transfer.progress_name();
        let cancel = self.inner.lock().unwrap().transfer_cancel.clone();
        if cancel.is_cancelled() {
            self.update(|inner| {
                if let Some(progress) = &mut inner.state.transfer {
                    progress.state = TransferState::Cancelled;
                }
                inner.running = None;
            });
            return Err(Failure::Cancelled);
        }
        // How the Transfer stopped while it got a runtime.
        let mut stopped = None;
        let result = async {
            if !S::serves(&transfer.version) {
                return Err(Failure::Failed(
                    obelisk_core::version::VERSION_UNAVAILABLE.into(),
                ));
            }
            let platform = match self.content.begin(transfer).await {
                // The Mac build its player chose, which the pick refused:
                // nothing is installed in its place, nor left to resume.
                Err(Failure::Failed(key)) if key == MAC_REFUSED => {
                    self.update(|inner| inner.state.last_download = None);
                    stopped = Some(TransferProgress {
                        state: TransferState::Failed,
                        message: key.clone(),
                        ..TransferProgress::new(&name)
                    });
                    return Err(Failure::Failed(key));
                }
                begun => begun?,
            };
            let got = self
                .sessions
                .runtimes()
                .get::<S>(platform, &cancel, |progress| {
                    self.update(|inner| inner.state.transfer = Some(shown(&name, progress)));
                })
                .await;
            if let Err(failure) = &got {
                // No bytes: once the Transfer stops, they would read as the
                // game's own.
                let (state, message) = match failure {
                    Failure::Cancelled => (TransferState::Cancelled, String::new()),
                    Failure::Failed(key) => (TransferState::Failed, key.clone()),
                };
                stopped = Some(TransferProgress {
                    state,
                    message,
                    ..TransferProgress::new(&name)
                });
            }
            got?;
            // The build is settled: a choice no longer matters, and what
            // stops from here resumes this build.
            let transfer = Transfer {
                platform: Some(platform),
                chosen: None,
                ..transfer.clone()
            };
            self.update(|inner| {
                inner.state.last_download = Some(transfer.clone());
                self.record_incomplete(inner, &transfer);
            });
            let polling = {
                let (shared, name) = (self.clone(), name.clone());
                runtime().spawn(async move {
                    loop {
                        if let Some(progress) = shared.content.progress()
                            && progress.game == name
                            && active(progress.state)
                        {
                            shared.update(|inner| {
                                if inner.state.transfer.as_ref() != Some(&progress) {
                                    inner.state.transfer = Some(progress);
                                }
                            });
                        }
                        tokio::time::sleep(PROGRESS).await;
                    }
                })
            };
            let downloaded = self.content.download(&transfer).await;
            polling.abort();
            downloaded
        }
        .await;
        let outcome = match result {
            // A receipt that arrives after its cancellation is refused.
            Ok(_) if cancel.is_cancelled() => Err(Failure::Cancelled),
            Ok(receipt) => Ok(receipt),
            Err(failure) => {
                let cancelled = failure == Failure::Cancelled || cancel.is_cancelled();
                Err(if cancelled {
                    Failure::Cancelled
                } else {
                    failure
                })
            }
        };
        let settled = match &outcome {
            Ok(_) => TransferState::Complete,
            Err(Failure::Cancelled) => TransferState::Cancelled,
            Err(_) => TransferState::Failed,
        };
        let last = stopped
            .or_else(|| self.content.progress())
            .filter(|progress| progress.game == name && progress.state == settled);
        self.update(|inner| {
            if let Ok(receipt) = &outcome {
                inner.book.installed(receipt.clone());
                inner.updates.installed(&receipt.id());
                inner.state.last_download = None;
                inner.told.push(Told::Installed(receipt.clone()));
            }
            match last {
                Some(progress) => inner.state.transfer = Some(progress),
                None => {
                    if let Some(progress) = &mut inner.state.transfer {
                        progress.message.clear();
                    }
                }
            }
            if let Some(progress) = &mut inner.state.transfer {
                progress.state = settled;
            }
            inner.running = None;
        });
        outcome
    }
}

/// Blocking work off the async runtime; `failed` names a lost join.
pub(crate) async fn blocking<T: Send + 'static>(
    failed: impl Into<String>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Failure> {
    let failed = failed.into();
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Failure::Failed(failed))
}

/// The credentials every account call renews and saves first, for a
/// storefront whose session rotates them, as Epic's and GOG's do.
pub(crate) struct Credentials {
    /// Waits until the credentials an account call rotated are saved. It
    /// blocks.
    pub(crate) saved: Arc<dyn Fn() + Send + Sync>,
    /// What a save lost with its thread reports.
    failed: &'static str,
    /// A Transfer was cancelled while its credentials were being renewed.
    cancelled: AtomicBool,
}

impl Credentials {
    pub(crate) fn new(saved: Arc<dyn Fn() + Send + Sync>, failed: &'static str) -> Self {
        Self {
            saved,
            failed,
            cancelled: AtomicBool::new(false),
        }
    }

    /// Renewed by `renew`, then saved, before an account call. A
    /// cancellation meanwhile stops the call before it starts.
    pub(crate) async fn prepare(
        &self,
        renew: impl Future<Output = Result<(), Failure>>,
    ) -> Result<(), Failure> {
        self.cancelled.store(false, Ordering::Release);
        renew.await?;
        self.save().await?;
        match self.cancelled.load(Ordering::Acquire) {
            true => Err(Failure::Cancelled),
            false => Ok(()),
        }
    }

    /// Waits until the credentials an account call rotated are saved.
    pub(crate) async fn save(&self) -> Result<(), Failure> {
        let saved = self.saved.clone();
        blocking(self.failed, move || saved()).await
    }

    /// Saves them once the caller moved on: a completed Transfer's receipt
    /// never waits for Keychain.
    pub(crate) fn save_later(&self) {
        let saved = self.saved.clone();
        tokio::task::spawn_blocking(move || saved());
    }

    /// Stops the account call whose credentials `prepare` renews.
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

fn active(state: TransferState) -> bool {
    matches!(
        state,
        TransferState::Preparing | TransferState::Verifying | TransferState::Downloading
    )
}

/// The account's Cloud sync now: its maintenance's, else its Game session's
/// before the game starts or after it exited. A revoked account, or another
/// account's session, asks nothing.
fn cloud_sync<S: Storefront>(
    inner: &Inner<S>,
    sessions: &sessions::State<S>,
    account: &S::Account,
) -> Option<CloudSync<S::Game>> {
    let asks = |source: String, status: &cloud::Status, kind: QuestionKind| {
        (!status.allowed_choices.is_empty()
            && inner.answered.as_ref() != Some(&(source, status.decision_id)))
        .then(|| Question {
            decision_id: status.decision_id,
            kind,
            error: status.error.clone(),
            choices: status.allowed_choices.clone(),
        })
    };
    if let (Some(maintenance), Some((number, _))) = (&inner.state.maintenance, &inner.maintenance) {
        let status = &maintenance.cloud;
        let conflict = status.phase == cloud::Phase::Conflict;
        return Some(CloudSync {
            game: maintenance.game.clone(),
            kind: SyncKind::Maintenance,
            decision_id: status.decision_id,
            working: !conflict,
            reconnecting: false,
            cancellable: false,
            question: conflict
                .then(|| asks(maintenance_source(*number), status, QuestionKind::Conflict))
                .flatten(),
        });
    }
    let active = sessions
        .active
        .as_ref()
        .filter(|active| active.observed && &active.account == account)?;
    let kind = match active.phase {
        crate::supervisor::Phase::Preparing => SyncKind::Launch,
        crate::supervisor::Phase::Finalizing => SyncKind::Exit,
        _ => return None,
    };
    let status = &active.cloud;
    let working = matches!(status.phase, cloud::Phase::Checking | cloud::Phase::Syncing);
    let question = match status.phase {
        _ if sessions.revoked.contains(account) => None,
        cloud::Phase::Conflict => asks(active.id.clone(), status, QuestionKind::Conflict),
        cloud::Phase::Failed => asks(active.id.clone(), status, QuestionKind::Failed),
        _ => None,
    };
    Some(CloudSync {
        game: active.game.clone(),
        kind,
        decision_id: status.decision_id,
        working,
        reconnecting: active.reconnecting,
        cancellable: kind == SyncKind::Launch && working && !active.reconnecting,
        question,
    })
}

/// What tells a maintenance's questions from a later maintenance's.
fn maintenance_source(number: u64) -> String {
    format!("maintenance {number}")
}

impl<S: Storefront> Inner<S> {
    /// The Transfer of `game` that stopped before its receipt.
    fn resumable(&self, game: &S::Game) -> Option<Transfer<S>> {
        self.state
            .last_download
            .clone()
            .filter(|last| &last.game() == game)
    }

    /// Forgets the Transfer that stopped over the installation `receipt`
    /// names: nothing of it is left to resume.
    fn forget_stopped(&mut self, receipt: &Receipt<S>) {
        if self
            .state
            .last_download
            .as_ref()
            .is_some_and(|last| last.lands_on(receipt))
        {
            self.state.last_download = None;
        }
    }

    /// Forgets the Transfers over the installation `receipt` names, once its
    /// files went.
    fn forget_transfers(&mut self, receipt: &Receipt<S>) {
        self.forget_stopped(receipt);
        if self.state.transfer_game.as_ref() == Some(&receipt.game()) {
            self.state.transfer = None;
            self.state.transfer_game = None;
        }
    }

    /// A disk came or left: the book shows what is there. The Transfer under
    /// way keeps its incomplete record, whose folder may not be there yet.
    fn refresh_receipts(&mut self) {
        let running = self.running.and(self.state.transfer_game.clone());
        self.book.refresh(running.as_ref());
    }

    /// Takes what a neighbour tells of an installation, with the Receipt
    /// book's own changes. It is the account's too when its receipt names
    /// the same folder: one in another folder is another installation. An
    /// account without a receipt takes one of an installation that is there,
    /// when its library lists the game. A signed-out account takes nothing.
    fn take(&mut self, told: &Told<S>) {
        if self.signed_out {
            return;
        }
        // Whether the account's receipt of `theirs` names its folder, and
        // asks for verification; none when it has no receipt of it.
        let held = |book: &ReceiptBook<S>, theirs: &Receipt<S>| {
            book.kept(&theirs.id())
                .map(|mine| (mine.directory == theirs.directory, mine.needs_verification))
        };
        match told {
            Told::Started { receipt, automatic } => {
                if matches!(held(&self.book, receipt), Some((true, _))) {
                    self.book.unverified(&receipt.transfer());
                    if *automatic {
                        // The storefront's one try until the next check.
                        self.updates.started(&Job::Transfer {
                            automatic: Some(receipt.id()),
                        });
                    }
                }
            }
            Told::Installed(receipt) => {
                let taken = match held(&self.book, receipt) {
                    Some((shared, _)) => shared,
                    None => self.listed.contains(&receipt.game()),
                };
                if taken {
                    self.book.installed(receipt.clone());
                    self.updates.installed(&receipt.id());
                    self.forget_stopped(receipt);
                }
            }
            Told::Moved { from, receipt } => {
                let follows = self
                    .book
                    .kept(&receipt.id())
                    .is_some_and(|mine| mine.directory == *from);
                if follows {
                    self.book.moved(receipt);
                }
            }
            Told::Held(theirs) => {
                let mut taken = Vec::new();
                for receipt in theirs {
                    match held(&self.book, receipt) {
                        // Neither account saw the other's Transfers: one
                        // that has not succeeded on either side asks both
                        // for verification.
                        Some((true, false)) if receipt.needs_verification => {
                            self.book.unverified(&receipt.transfer());
                        }
                        Some(_) => {}
                        None if self.listed.contains(&receipt.game())
                            && Path::new(&receipt.directory).is_dir() =>
                        {
                            self.forget_stopped(receipt);
                            taken.push(receipt.clone());
                        }
                        None => {}
                    }
                }
                self.book.installed_all(taken);
            }
        }
    }

    /// A neighbour removed the installation `receipt` names, which the
    /// account held too.
    fn removed(&mut self, receipt: &Receipt<S>) {
        if self.book.forget(&receipt.id()).is_err() {
            Shared::warn(self, S::RECEIPTS_NOT_SAVED);
        }
        self.forget_transfers(receipt);
    }
}

/// What an account tells its neighbours of installations they may hold too,
/// where it changes them; an uninstall reaches them through `Shared::remove`.
enum Told<S: Storefront> {
    /// Its Transfer started over the installation, which asks for
    /// verification until a Transfer succeeds. `automatic` when Obelisk
    /// started it on its own, to install a newer build.
    Started {
        receipt: Receipt<S>,
        automatic: bool,
    },
    /// Its Transfer succeeded: the installation is as the receipt says.
    Installed(Receipt<S>),
    /// It moved the installation from the folder `from` to the receipt's.
    Moved { from: String, receipt: Receipt<S> },
    /// It holds these installations, as two accounts meet.
    Held(Vec<Receipt<S>>),
}

/// One account's installations of one storefront. A clone is the same
/// installations.
pub struct Installations<S: Storefront> {
    shared: Arc<Shared<S>>,
}

impl<S: Storefront> Clone for Installations<S> {
    fn clone(&self) -> Self {
        Self {
            shared: self.shared.clone(),
        }
    }
}

impl<S: Storefront> Installations<S> {
    /// Loads the account's receipts from `receipts_file`. New installations
    /// go in `folder`. Obelisk's library directory, which holds the games
    /// folder by default, and `home` are never removed.
    pub fn new(
        content: Arc<dyn Content<S>>,
        sessions: Arc<Sessions<S>>,
        account: S::Account,
        receipts_file: PathBuf,
        home: PathBuf,
        folder: Arc<GamesFolder>,
        queueing: Queueing<S>,
    ) -> Self {
        let library = folder.library().to_owned();
        let mut inner = Inner {
            book: ReceiptBook::open(receipts_file, folder.clone()),
            state: State {
                revision: 1,
                receipts: Vec::new(),
                transfer: None,
                transfer_game: None,
                downloading: false,
                launching: false,
                verifying_before_launch: false,
                launch_game: None,
                uninstall_game: None,
                last_download: None,
                incomplete: Vec::new(),
                report: None,
                warning: None,
                maintenance: None,
                gate: Gate {
                    modify: Opening::Closed,
                    uninstall: Opening::Closed,
                    launch: Opening::Closed,
                    maintain: Opening::Closed,
                },
                cloud_sync: None,
                updates: Vec::new(),
                queued: Vec::new(),
            },
            signed_out: false,
            diagnostic: false,
            transfer_cancel: CancelToken::new(),
            launch_cancelled: false,
            launch: None,
            warnings: 0,
            maintenance: None,
            maintenances: 0,
            answered: None,
            updates: UpdateWatch::default(),
            queued: Vec::new(),
            running: None,
            listed: Vec::new(),
            told: Vec::new(),
        };
        Shared::<S>::show_book(&mut inner);
        // The watcher follows the sessions from the state this gate shows.
        let seen = sessions.state();
        let neighbours: Arc<Neighbours<S>> = sessions.commons();
        let own = Claims::of(&inner);
        inner.state.gate =
            Reservation::of(&inner, &seen, &own, &neighbours.claims(&account)).gate();
        inner.state.cloud_sync = cloud_sync(&inner, &seen, &account);
        let (published, _) = watch::channel(inner.state.clone());
        let (recover, recovery) = watch::channel(());
        let shared = Arc::new_cyclic(|installations| Shared {
            inner: Mutex::new(inner),
            published,
            content,
            sessions: sessions.clone(),
            seat: neighbours.join(&account, installations.clone(), own),
            neighbours,
            account,
            protected: vec![library, home],
            folder,
            queueing,
            recover,
            watchers: Mutex::new(Vec::new()),
        });
        let resident: Arc<dyn Resident> = shared.clone();
        shared.folder.register(Arc::downgrade(&resident));
        // A game of the storefront running holds every storefront's
        // automatic updates.
        shared.queueing.queue.hold(&shared.owner(), seen.busy());
        let weak = Arc::downgrade(&shared);
        let sessions_watcher = runtime().spawn(async move {
            let mut after = seen.revision;
            loop {
                let state = sessions.changed(after).await;
                after = state.revision;
                let Some(shared) = weak.upgrade() else { return };
                shared.update(|_| {});
                shared.queueing.queue.hold(&shared.owner(), state.busy());
            }
        });
        // Whatever ends, a Transfer, a launch, an uninstall, a game or an
        // update check, may let a queued Transfer start or an update queue.
        // A running Transfer's progress alone changes neither.
        let weak = Arc::downgrade(&shared);
        let mut published = shared.published.subscribe();
        let updater = runtime().spawn(async move {
            let mut seen = None;
            while published.changed().await.is_ok() {
                let mut state = published.borrow_and_update().clone();
                (state.revision, state.transfer) = (0, None);
                if seen.as_ref() == Some(&state) {
                    continue;
                }
                seen = Some(state);
                let Some(shared) = weak.upgrade() else { return };
                shared.update_automatically();
                shared.queueing.queue.advance();
            }
        });
        // A session that connected again is asked for newer builds at once,
        // as a new sign-in would be.
        let weak = Arc::downgrade(&shared);
        let content = shared.content.clone();
        let reconnections = runtime().spawn(async move {
            let mut connection = 0;
            loop {
                connection = content.reconnected(connection).await;
                let Some(shared) = weak.upgrade() else { return };
                shared.check_updates(Asked::Reconnected);
            }
        });
        // What a neighbour's actions hold, or no longer hold, shows in the
        // gate at once.
        let weak = Arc::downgrade(&shared);
        let mut claims = shared.neighbours.changes();
        let neighbours_watcher = runtime().spawn(async move {
            while claims.changed().await.is_ok() {
                let Some(shared) = weak.upgrade() else { return };
                shared.update(|_| {});
            }
        });
        shared.watchers.lock().unwrap().extend([
            runtime().spawn(recovery::watch(Arc::downgrade(&shared), recovery)),
            sessions_watcher,
            updater,
            reconnections,
            neighbours_watcher,
        ]);
        shared.meet();
        Self { shared }
    }

    /// The games the account's library lists now. The account holds the
    /// installations of them its neighbours hold, from here on: a game two
    /// accounts of the storefront own is installed once, for both.
    pub fn lists(&self, games: Vec<S::Game>) {
        let changed = self.shared.update(|inner| {
            let changed = inner.listed != games;
            inner.listed = games;
            changed
        });
        if changed {
            self.shared.catch_up();
            self.shared.recover.send_replace(());
        }
    }

    pub fn state(&self) -> State<S> {
        self.shared.published.borrow().clone()
    }

    /// Waits for a revision newer than `after`, or returns at once.
    pub async fn changed(&self, after: u64) -> State<S> {
        let mut receiver = self.shared.published.subscribe();
        let _ = receiver.wait_for(|state| state.revision > after).await;
        receiver.borrow().clone()
    }

    /// A DEBUG diagnostic holds the storefront while it runs.
    pub fn set_diagnostic(&self, running: bool) {
        self.shared.update(|inner| inner.diagnostic = running);
    }

    /// Installs what `offer` names under Obelisk's library, or updates the
    /// game's installation in place. A Transfer of the game that stopped
    /// before its receipt resumes instead.
    pub fn install(&self, offer: Offer<S>) {
        self.install_asking(offer, None);
    }

    /// As `install`, of the build its player `chosen` on the page of a game
    /// whose storefront offers both: the game's other build stays as it is,
    /// installed beside it. The Windows build is taken without reading the
    /// Mac build, whose publisher may have left it behind; the Mac build
    /// still goes through the storefront's pick, and its Transfer fails
    /// where the pick refuses it, rather than install the Windows build.
    pub fn install_build(&self, offer: Offer<S>, chosen: Platform) {
        self.install_asking(offer, Some(chosen));
    }

    /// Installs `offer`, of the build `chosen` when its player chose one. A
    /// Transfer of the game that stopped resumes only when it is of the
    /// offer's version and may be of that build, and an installed build
    /// updates in place only when it is that one, of that version.
    fn install_asking(&self, offer: Offer<S>, chosen: Option<Platform>) {
        let fresh = Transfer {
            chosen,
            ..offer.transfer(self.shared.folder.path().join(S::GAMES_DIRECTORY))
        };
        let transfer = {
            let inner = self.shared.inner.lock().unwrap();
            inner
                .resumable(&fresh.game())
                .filter(|stopped| {
                    stopped.version == fresh.version
                        && chosen.is_none_or(|chosen| {
                            stopped.build().is_none_or(|build| build == chosen)
                        })
                })
                .map(|stopped| Transfer {
                    chosen: stopped.chosen.or(chosen),
                    ..stopped
                })
                // An installed build first, else the folder a stopped
                // download left.
                .or_else(|| {
                    inner
                        .book
                        .landing_or_incomplete(&fresh)
                        .map(Receipt::transfer)
                })
                .unwrap_or(fresh)
        };
        self.download(transfer);
    }

    /// Verifies the files of the installation `receipt` names, and repairs or
    /// updates them in place with the build it records. The player asked:
    /// every file is hashed again, whatever the last Transfer recorded. A
    /// Transfer of the game that stopped before its receipt resumes instead.
    pub fn update(&self, receipt: &str) {
        let found = {
            let inner = self.shared.inner.lock().unwrap();
            inner.book.receipt(receipt).map(|receipt| {
                // Not the game's other build, whose download may have stopped.
                let transfer = inner
                    .resumable(&receipt.game())
                    .filter(|stopped| stopped.lands_on(receipt))
                    .unwrap_or_else(|| receipt.transfer());
                (PathBuf::from(&receipt.directory), transfer)
            })
        };
        if let Some((directory, transfer)) = found {
            let _ = obelisk_core::verification::forget_verified(&directory);
            self.download(transfer);
        }
    }

    fn download(&self, transfer: Transfer<S>) {
        self.shared.download(transfer, None);
    }

    /// Whether Obelisk queues each newer build as soon as it is known,
    /// rather than installing it at the game's next launch. Turned off, the
    /// automatic updates leave the queue; one under way keeps what it
    /// verified for the next time.
    pub fn set_automatic_updates(&self, enabled: bool) {
        let withdrawn: Vec<u64> = self.shared.update(|inner| {
            let Inner {
                updates, queued, ..
            } = inner;
            updates.set_automatic(
                enabled,
                queued.iter().map(|queued| (queued.id, &queued.job)),
            )
        });
        for id in withdrawn {
            self.shared.queueing.queue.remove(id);
        }
        self.shared.update_automatically();
    }

    /// Takes `game`'s Transfer out of the queue, waiting or under way, or
    /// stops its launch still preparing with the Transfer that launch runs.
    /// A neighbour's Transfer of the game, which shows as queued here, goes
    /// too. Another game's operation goes on, and a running game keeps its
    /// Game session.
    pub fn cancel(&self, game: &S::Game) {
        let (queued, launch) = self.shared.update(|inner| {
            let launch = inner.state.launching && inner.state.launch_game.as_ref() == Some(game);
            inner.launch_cancelled |= launch;
            let queued: Vec<u64> = inner
                .queued
                .iter()
                .filter(|queued| &queued.transfer.game() == game)
                .map(|queued| queued.id)
                .collect();
            // A launch's own Transfer ends it once taken out.
            let launch = (launch && queued.is_empty())
                .then(|| inner.launch.clone())
                .flatten();
            (queued, launch)
        });
        for id in queued {
            self.shared.queueing.queue.remove(id);
        }
        if let Some(launch) = launch {
            launch.cancel();
        }
        for neighbour in self.shared.neighbours.of(&self.shared.account) {
            neighbour.withdraw(game);
        }
    }

    /// The launch settings of the Windows installation `receipt` names, with
    /// the game's diagnostics in `home`; `None` for a Mac build or an
    /// installation the account no longer has.
    pub fn launch_settings(&self, receipt: &str, home: &Path) -> Option<launch_settings::View> {
        let receipt = self.windows_receipt(receipt)?;
        Some(receipt.launch_settings(self.shared.folder.library(), home))
    }

    /// Keeps `choices` as the player's launch settings of the Windows
    /// installation `receipt` names, without those its game's profile already
    /// gives, and returns its launch settings from its next launch on. The
    /// last run's finding, in `home`'s diagnostics, goes: its fix was for the
    /// settings the run had.
    pub fn set_launch_settings(
        &self,
        receipt: &str,
        home: &Path,
        choices: launch_settings::Choices,
    ) -> std::io::Result<Option<launch_settings::View>> {
        let Some(receipt) = self.windows_receipt(receipt) else {
            return Ok(None);
        };
        let view = receipt.choose_launch_settings(self.shared.folder.library(), choices)?;
        explain::forget(&receipt.wine_log(home), Path::new(&receipt.directory));
        Ok(Some(view))
    }

    /// What the last run of the Windows installation `receipt` names went
    /// wrong on, until its game launches again, by its log in `home`'s
    /// diagnostics; `None` when the log told nothing plain, for a Mac build
    /// or an installation the account no longer has.
    pub fn run_finding(&self, receipt: &str, home: &Path) -> Option<explain::Finding> {
        let receipt = self.windows_receipt(receipt)?;
        explain::read(&receipt.wine_log(home), Path::new(&receipt.directory))
    }

    /// Applies the fix that finding names, from the game's next launch, and
    /// forgets the finding. A launch setting changes alone, the player's
    /// other choices kept. Returns whether there was a fix to apply. It
    /// reads the installation's folders for Easy Anti-Cheat, so it blocks on
    /// a slow disk.
    pub fn fix_run(&self, receipt: &str, locations: &crate::Locations) -> std::io::Result<bool> {
        let Some(receipt) = self.windows_receipt(receipt) else {
            return Ok(false);
        };
        let log = receipt.wine_log(&locations.home);
        let install = Path::new(&receipt.directory);
        let Some(fix) = explain::read(&log, install).and_then(|finding| finding.fix) else {
            return Ok(false);
        };
        let library = self.shared.folder.library();
        let choose = |change: &dyn Fn(&mut launch_settings::Choices)| {
            let mut choices = receipt.launch_settings(library, &locations.home).choices;
            change(&mut choices);
            receipt.choose_launch_settings(library, choices).map(drop)
        };
        match fix {
            explain::Fix::Prerequisites => {
                crate::wine::forget_prerequisites(locations, receipt.install(), |_| true)?
            }
            // Compatibility mode would keep rendering through wined3d.
            explain::Fix::Graphics { graphics } => choose(&|choices| {
                choices.graphics = Some(graphics);
                choices.compatibility = false;
            })?,
            // The other engine renders with its own default backend.
            explain::Fix::Engine { engine } => choose(&|choices| {
                choices.engine = Some(engine);
                choices.graphics = None;
            })?,
            explain::Fix::RenderPercent { percent } => {
                choose(&|choices| choices.render_percent = Some(percent))?
            }
        }
        explain::forget(&log, install);
        Ok(true)
    }

    /// The Windows installation `receipt` names; `None` for a Mac build or an
    /// installation the account no longer has.
    fn windows_receipt(&self, receipt: &str) -> Option<Receipt<S>> {
        let receipt = self
            .shared
            .inner
            .lock()
            .unwrap()
            .book
            .receipt(receipt)?
            .clone();
        (receipt.platform == Platform::Windows).then_some(receipt)
    }

    /// Asks the storefront whether each installation has a newer build, at
    /// most once every ten minutes; the state then names those that do. An
    /// installation it cannot tell about keeps what was known.
    pub fn check_updates(&self) {
        self.shared.check_updates(Asked::Routine);
    }

    /// Launches the installation `receipt` names. A Transfer runs first,
    /// ahead of the queue, when one over it has not succeeded since it
    /// started, or when the storefront offers a newer build; a storefront
    /// that cannot tell in time leaves the installed build to start.
    pub fn launch(&self, receipt: &str) {
        self.start(receipt, None);
    }

    /// Launches the installation `receipt` names as `launch` does, its game
    /// joining `join`, such as the lobby a friend invited the account into.
    pub fn join(&self, receipt: &str, join: S::Join) {
        self.start(receipt, Some(join));
    }

    fn start(&self, receipt: &str, join: Option<S::Join>) {
        let shared = &self.shared;
        let admission = shared.update(|inner| {
            let receipt = inner.book.receipt(receipt)?.clone();
            let game = receipt.game();
            if !shared.gate(inner).launch.allows(&game) {
                return None;
            }
            let admission = shared.sessions.admit_installation(
                game.clone(),
                shared.account.clone(),
                Some(receipt.id()),
            )?;
            let verify = receipt.needs_verification;
            inner.state.launching = true;
            inner.state.verifying_before_launch = verify;
            inner.state.launch_game = Some(game.clone());
            inner.state.report = None;
            inner.launch_cancelled = false;
            inner.launch = Some(admission.canceller());
            Some((admission, verify, receipt, game))
        });
        let Some((admission, verify, receipt, game)) = admission else {
            return;
        };
        let verification = receipt.transfer();
        let canceller = admission.canceller();
        let shared = shared.clone();
        runtime().spawn(async move {
            // The game running ends the launch, whatever follows.
            let running = {
                let (shared, game) = (shared.clone(), game.clone());
                runtime().spawn(async move {
                    let mut after = 0;
                    loop {
                        let state = shared.sessions.changed(after).await;
                        after = state.revision;
                        if state.active.is_some_and(|active| {
                            active.game == game
                                && active.observed
                                && active.phase == crate::supervisor::Phase::Running
                        }) {
                            shared.update(|inner| inner.state.launching = false);
                            return true;
                        }
                    }
                })
            };
            let result = async {
                let mut ready = receipt;
                if shared.inner.lock().unwrap().launch_cancelled {
                    return Err(Failure::Cancelled);
                }
                // Voile's feed and the game profiles, which decide how a
                // Windows game runs and in which release, are read anew
                // while its storefront is asked for a newer build.
                let refresh = async {
                    if ready.platform == Platform::Windows {
                        shared.sessions.runtimes().refresh_before_launch().await;
                    }
                };
                let (update, ()) = tokio::join!(
                    async { !verify && shared.newer_build(&ready).await == Some(true) },
                    refresh,
                );
                if update {
                    shared.update(|inner| inner.state.verifying_before_launch = true);
                }
                if verify || update {
                    let kind = if verify {
                        queue::Kind::Repair
                    } else {
                        queue::Kind::Update
                    };
                    ready = shared.launch_transfer(&verification, kind).await?;
                }
                if shared.inner.lock().unwrap().launch_cancelled {
                    return Err(Failure::Cancelled);
                }
                shared.update(|inner| inner.state.verifying_before_launch = false);
                shared
                    .content
                    .launch(&ready, admission, join.as_ref())
                    .await
            }
            .await;
            let was_running = running.is_finished();
            running.abort();
            // A launch cancelled through its Game session, such as a declined
            // Rosetta requirement, ends silently too.
            let cancelled = canceller.cancelled();
            shared.update(|inner| {
                inner.state.launching = false;
                inner.state.verifying_before_launch = false;
                inner.state.launch_game = None;
                inner.launch = None;
                if let Err(Failure::Failed(key)) = result
                    && !inner.signed_out
                    && (was_running || !(inner.launch_cancelled || cancelled))
                {
                    inner.state.report = Some(Report::Storefront(key));
                }
            });
        });
    }

    /// Removes the installation `receipt` names. The Cloud archive takes the
    /// saves first; the removal is recorded for Cloud sync even if the account
    /// signs out meanwhile, and a Windows installation's prefix goes last.
    pub fn uninstall(&self, receipt: &str) {
        let shared = &self.shared;
        let started = shared.update(|inner| {
            let receipt = inner.book.receipt(receipt)?.clone();
            shared
                .begin_removal(inner, receipt.game())
                .then_some(receipt)
        });
        let Some(receipt) = started else {
            return;
        };
        let shared = shared.clone();
        runtime().spawn(async move {
            let outcome = shared.remove(&receipt).await;
            shared.update(|inner| {
                inner.state.uninstall_game = None;
                match outcome {
                    Ok(true) => inner.forget_transfers(&receipt),
                    Ok(false) | Err(Failure::Cancelled) => {}
                    Err(Failure::Failed(reason)) => {
                        // The files may be gone though a later step failed: what
                        // is no longer there stops showing, as a disk change
                        // would.
                        inner.book.refresh_installed();
                        if !inner.signed_out {
                            inner.state.report = Some(Report::Uninstall(reason));
                        }
                    }
                }
            });
        });
    }

    /// Deletes the files of the incomplete installation `receipt` names,
    /// and forgets it. Nothing ran from them: there are no Cloud saves to
    /// archive and no prefix to delete.
    pub fn discard(&self, receipt: &str) {
        let shared = &self.shared;
        let started = shared.update(|inner| {
            let receipt = inner
                .book
                .incomplete()
                .iter()
                .find(|kept| kept.id() == receipt)
                .cloned()?;
            shared
                .begin_removal(inner, receipt.game())
                .then_some(receipt)
        });
        let Some(receipt) = started else {
            return;
        };
        let directory = PathBuf::from(&receipt.directory);
        let expected = shared.content.directory_name(&receipt);
        let protected = shared.protected.clone();
        let shared = shared.clone();
        runtime().spawn(async move {
            let removal = blocking("model.game.installationBusy", move || {
                let protected: Vec<&Path> = protected.iter().map(PathBuf::as_path).collect();
                obelisk_core::installation::remove_unfinished(&directory, &expected, &protected)
                    .map_err(removal_reason)
            })
            .await
            .and_then(|removal| removal);
            shared.update(|inner| {
                inner.state.uninstall_game = None;
                match removal {
                    Ok(_) => {
                        inner.book.discard(&receipt);
                        inner.forget_transfers(&receipt);
                    }
                    Err(Failure::Failed(reason)) if !inner.signed_out => {
                        inner.state.report = Some(Report::Uninstall(reason));
                    }
                    Err(_) => {}
                }
            });
        });
    }

    /// Takes the account's Transfers out of the queue, and stops its Cloud
    /// maintenance and launch still preparing. A running game keeps its Game
    /// session; an uninstall already removing files finishes.
    pub fn signed_out(&self) {
        let (launch, maintenance) = self.shared.update(|inner| {
            inner.signed_out = true;
            inner.transfer_cancel.cancel();
            inner.launch_cancelled = true;
            let maintenance = inner
                .maintenance
                .as_ref()
                .map(|(_, control)| control.clone());
            (inner.launch.take(), maintenance)
        });
        self.shared.queueing.queue.withdraw(&self.shared.owner());
        self.shared.content.cancel();
        if let Some(launch) = launch {
            launch.cancel();
        }
        if let Some(maintenance) = maintenance {
            maintenance.cancel();
        }
    }

    /// Syncs `game`'s Cloud saves: those of the installation `installed`
    /// names, or, uninstalled, those its saved Cloud context names. Its idle
    /// guard keeps every launch of the storefront out, so it holds the
    /// Reservation of every game until it ends. A failure shows only in the
    /// game's Cloud indicator: Sync now is the retry.
    pub fn maintain_cloud(&self, game: S::Game, installed: Option<&str>) {
        let shared = &self.shared;
        let started = shared.update(|inner| {
            let installed = match installed {
                None => None,
                Some(id) => Some(
                    inner
                        .book
                        .receipt(id)
                        .filter(|receipt| receipt.game() == game)?
                        .clone(),
                ),
            };
            if !shared.gate(inner).maintain.allows(&game) {
                return None;
            }
            inner.maintenances += 1;
            let number = inner.maintenances;
            let weak = Arc::downgrade(shared);
            let control = Arc::new(cloud::Control::new(move |status| {
                if let Some(shared) = weak.upgrade() {
                    shared.show_maintenance(number, status);
                }
            }));
            inner.maintenance = Some((number, control.clone()));
            inner.state.maintenance = Some(Maintenance {
                game: game.clone(),
                cloud: cloud::Status {
                    phase: cloud::Phase::Checking,
                    ..Default::default()
                },
            });
            Some((number, control, installed))
        });
        let Some((number, control, installed)) = started else {
            return;
        };
        let shared = shared.clone();
        runtime().spawn(async move {
            if let Some(cloud) = shared.content.cloud() {
                let _ = cloud.maintain(&game, installed.as_ref(), control).await;
            }
            shared.update(|inner| {
                if inner
                    .maintenance
                    .as_ref()
                    .is_some_and(|(running, _)| *running == number)
                {
                    inner.maintenance = None;
                    inner.state.maintenance = None;
                }
            });
        });
    }

    /// Answers the Cloud question `game` shows with `decision_id`: its
    /// maintenance's, else its Game session's. Cancel stops either sync. An
    /// answered question no longer shows.
    pub fn answer_cloud(
        &self,
        game: &S::Game,
        decision_id: u64,
        choice: cloud::Choice,
    ) -> Result<(), Failure> {
        let refused = || Failure::Failed(S::INVALID_SESSION.to_owned());
        let (maintenance, asked) = {
            let inner = self.shared.inner.lock().unwrap();
            if inner.signed_out {
                return Err(refused());
            }
            // Only a question the account shows closes with its answer.
            let asked = inner.state.cloud_sync.as_ref().is_some_and(|sync| {
                &sync.game == game
                    && sync
                        .question
                        .as_ref()
                        .is_some_and(|question| question.decision_id == decision_id)
            });
            let maintenance = match (&inner.state.maintenance, &inner.maintenance) {
                (Some(maintenance), Some((number, control))) if &maintenance.game == game => {
                    Some((*number, control.clone()))
                }
                _ => None,
            };
            (maintenance, asked)
        };
        let source = match maintenance {
            Some((number, control)) => {
                control.answer(decision_id, choice).map_err(|_| refused())?;
                maintenance_source(number)
            }
            None => {
                let active = self
                    .shared
                    .sessions
                    .state()
                    .active
                    .filter(|active| &active.game == game && active.account == self.shared.account)
                    .ok_or_else(refused)?;
                self.shared
                    .sessions
                    .choose(&active.id, decision_id, choice)?;
                active.id
            }
        };
        if asked {
            self.shared
                .update(|inner| inner.answered = Some((source, decision_id)));
        }
        Ok(())
    }

    /// The Cloud indicators of `games`, and of every other game of the
    /// account with pending work, such as an uninstalled one. Nothing here
    /// takes a lock: a game or maintenance may be writing meanwhile. It
    /// blocks on file reads.
    pub fn cloud_indicators(
        &self,
        games: &[S::Game],
    ) -> Result<Vec<(S::Game, cloud_status::Indicator)>, Failure> {
        match self.shared.content.cloud() {
            Some(cloud) => cloud.indicators(games),
            None => Ok(Vec::new()),
        }
    }
}

impl<S: Storefront> Shared<S> {
    /// Removes the installation, then forgets its receipt; `Ok(false)` when
    /// sign-out came first. The neighbours that hold the installation lose
    /// it with the account: each one's Cloud archive takes its saves before
    /// the files go, and each records the removal for its Cloud sync.
    async fn remove(self: &Arc<Self>, receipt: &Receipt<S>) -> Result<bool, Failure> {
        let signed_out = || self.inner.lock().unwrap().signed_out;
        if signed_out() {
            return Ok(false);
        }
        let sharing = self.sharing(receipt);
        let holders: Vec<&Arc<Self>> = std::iter::once(self).chain(&sharing).collect();
        for holder in &holders {
            if let Some(cloud) = holder.content.cloud() {
                cloud.archive(receipt).await?;
            }
        }
        if signed_out() {
            return Ok(false);
        }
        let directory = PathBuf::from(&receipt.directory);
        let expected = self.content.directory_name(receipt);
        let protected: Vec<_> = self.protected.clone();
        let (shared, id) = (self.clone(), receipt.id());
        let removal = tokio::task::spawn_blocking(move || {
            let protected: Vec<&Path> = protected.iter().map(PathBuf::as_path).collect();
            obelisk_core::installation::remove(&directory, &expected, &protected)
                .map_err(removal_reason)?;
            // The captured account's receipts are updated even if it signs
            // out while the files go.
            shared
                .update(|inner| inner.book.forget(&id))
                .map_err(sessions::failed)
        })
        .await
        .unwrap_or_else(|_| Err(Failure::Failed("model.game.installationBusy".into())));
        // The files went, even if the receipts could not be saved after it:
        // every neighbour that holds the installation now loses it, one that
        // took its receipt meanwhile too, and each Cloud fence records the
        // removal, which is never a Cloud delete.
        if !Path::new(&receipt.directory).exists() {
            for neighbour in self.sharing(receipt) {
                neighbour.update(|inner| inner.removed(receipt));
            }
            Self::record_removal(&holders, receipt).await?;
        }
        removal?;
        // As Steam deletes a Proton prefix, the prefix goes with its game,
        // after the Cloud archive took its saves.
        let (content, receipt) = (self.content.clone(), receipt.clone());
        let prefix = tokio::task::spawn_blocking(move || content.remove_prefix(&receipt)).await;
        if !matches!(prefix, Ok(None | Some(Ok(())))) {
            self.update(|inner| Self::warn(inner, "model.installations.prefixNotRemoved"));
        }
        Ok(!signed_out())
    }

    /// Records the removal of the installation `receipt` named for the Cloud
    /// sync of each of its `holders`: every one, whatever another's answers.
    async fn record_removal(holders: &[&Arc<Self>], receipt: &Receipt<S>) -> Result<(), Failure> {
        let mut recorded = Ok(());
        for holder in holders {
            if let Some(cloud) = holder.content.cloud() {
                recorded = recorded.and(cloud.removed(receipt).await);
            }
        }
        recorded
    }

    /// The neighbours that hold the installation `receipt` names, signed in.
    fn sharing(&self, receipt: &Receipt<S>) -> Vec<Arc<Self>> {
        let id = receipt.id();
        let mut neighbours = self.neighbours.of(&self.account);
        neighbours.retain(|neighbour| {
            let inner = neighbour.inner.lock().unwrap();
            !inner.signed_out
                && inner
                    .book
                    .receipt(&id)
                    .is_some_and(|theirs| theirs.directory == receipt.directory)
        });
        neighbours
    }

    /// The installations the account holds, as it tells them to a neighbour
    /// it meets.
    fn held(&self) -> Told<S> {
        Told::Held(self.inner.lock().unwrap().book.shown().to_vec())
    }

    /// Takes the installations the neighbours hold, as the account's library
    /// lists other games, and returns the neighbours.
    fn catch_up(&self) -> Vec<Arc<Self>> {
        let neighbours = self.neighbours.of(&self.account);
        for neighbour in &neighbours {
            let theirs = neighbour.held();
            self.update(|inner| inner.take(&theirs));
        }
        neighbours
    }

    /// The account's installations and its neighbours' meet: each takes what
    /// the other holds, as they start and as a disk comes or leaves.
    fn meet(&self) {
        let neighbours = self.catch_up();
        if neighbours.is_empty() {
            return;
        }
        let mine = self.held();
        for neighbour in &neighbours {
            neighbour.update(|inner| inner.take(&mine));
        }
    }

    /// Takes the account's Transfers of `game` out of the queue, waiting or
    /// under way: a neighbour's page, which shows them as queued, stops them.
    fn withdraw(&self, game: &S::Game) {
        let queued: Vec<u64> = {
            let inner = self.inner.lock().unwrap();
            inner
                .queued
                .iter()
                .filter(|queued| {
                    matches!(queued.job, Job::Transfer { .. }) && queued.transfer.game() == *game
                })
                .map(|queued| queued.id)
                .collect()
        };
        for id in queued {
            self.queueing.queue.remove(id);
        }
    }
}

/// What the games folder asks of an account's installations.
impl<S: Storefront> Resident for Shared<S> {
    fn installations(&self) -> Vec<(PathBuf, u64)> {
        let inner = self.inner.lock().unwrap();
        inner
            .book
            .shown()
            .iter()
            .map(|receipt| (PathBuf::from(&receipt.directory), receipt.total_bytes))
            .collect()
    }

    /// Queues one move per installation outside `folder`, behind the
    /// Transfers waiting: a Transfer of its game queued first runs where the
    /// game is. The new installations still waiting go there instead, as do
    /// the moves, which go to the games folder of their turn.
    fn gather(self: Arc<Self>, folder: &Path) {
        self.recover.send_replace(());
        let destination = folder.join(S::GAMES_DIRECTORY);
        let queued = self.update(|inner| {
            let moves = self.reservation(inner).moves();
            if matches!(moves, Opening::Closed) {
                return false;
            }
            let fresh: Vec<u64> = inner
                .queued
                .iter()
                .filter(|waiting| {
                    Some(waiting.id) != inner.running
                        && matches!(waiting.job, Job::Transfer { .. })
                        && inner.state.last_download.as_ref() != Some(&waiting.transfer)
                        && inner
                            .book
                            .landing_or_incomplete(&waiting.transfer)
                            .is_none()
                })
                .map(|waiting| waiting.id)
                .collect();
            for waiting in &mut inner.queued {
                if fresh.contains(&waiting.id) {
                    waiting.transfer.directory = destination.clone();
                }
            }
            let outside: Vec<Receipt<S>> = inner
                .book
                .shown()
                .iter()
                .filter(|receipt| {
                    let game = receipt.game();
                    !Path::new(&receipt.directory).starts_with(folder)
                        && moves.allows(&game)
                        && !inner.queued.iter().any(|waiting| {
                            waiting.job == Job::Move && waiting.transfer.lands_on(receipt)
                        })
                })
                .cloned()
                .collect();
            for receipt in &outside {
                let transfer = receipt.transfer();
                // The queue calls no owner while it adds.
                let id = self.queueing.queue.push(
                    &self.owner(),
                    self.queue_request(&transfer, queue::Kind::Move, false),
                );
                inner.queued.push(Queued {
                    id,
                    transfer,
                    job: Job::Move,
                });
            }
            !outside.is_empty()
        });
        if queued {
            self.queueing.queue.advance();
        }
    }

    /// Shows the installations whose disk is connected, the receipts whose
    /// folder moved into the games folder naming it, and saves them. The
    /// neighbours never met over the installations of a disk that was away.
    fn refresh(&self) {
        self.update(Inner::refresh_receipts);
        self.meet();
        self.recover.send_replace(());
    }
}

impl<S: Storefront> Shared<S> {
    /// Moves the installation `transfer` lands on into the games folder
    /// `folder`, as the queue's job `id`, and ends it in the queue. Its game
    /// shows the move as its Transfer, which a cancellation stops: a copy to
    /// another disk then goes, and the installation stays where it was.
    async fn relocate(self: &Arc<Self>, id: u64, transfer: &Transfer<S>, folder: &Path) {
        let game = transfer.game();
        let begun = self.update(|inner| {
            let receipt = inner.book.landing(transfer).cloned()?;
            inner.running = Some(id);
            inner.transfer_cancel = CancelToken::new();
            // The last Transfer's progress shows again once the move ends.
            let parked = (
                inner.state.transfer.take(),
                inner.state.transfer_game.take(),
            );
            inner.state.transfer_game = Some(game.clone());
            inner.state.transfer = Some(TransferProgress {
                state: TransferState::Moving,
                message: String::new(),
                ..TransferProgress::new(transfer.progress_name())
            });
            inner.state.report = None;
            Some((receipt, inner.transfer_cancel.clone(), parked))
        });
        if let Some((receipt, cancel, parked)) = begun {
            let outcome = self.relocation(&receipt, folder, cancel).await;
            self.update(|inner| {
                if inner.running == Some(id) {
                    inner.running = None;
                    (inner.state.transfer, inner.state.transfer_game) = parked;
                }
                match outcome {
                    Ok(Some(moved)) => {
                        inner.book.moved(&moved);
                        inner.told.push(Told::Moved {
                            from: receipt.directory.clone(),
                            receipt: moved,
                        });
                    }
                    Ok(None) => {}
                    Err(reason) => {
                        if !inner.signed_out {
                            inner.state.report = Some(Report::Move(reason));
                        }
                    }
                }
            });
        }
        self.finish(id);
    }

    /// Moves the installation `receipt` names into the games folder
    /// `folder`, and returns its receipt there; `Ok(None)` when it already
    /// was there or the move was stopped. A failure is a localization key,
    /// or the system's own message.
    async fn relocation(
        self: &Arc<Self>,
        receipt: &Receipt<S>,
        folder: &Path,
        cancel: CancelToken,
    ) -> Result<Option<Receipt<S>>, String> {
        use obelisk_core::installation::RelocationFailure;
        let source = PathBuf::from(&receipt.directory);
        if source.starts_with(folder) {
            return Ok(None);
        }
        let parent = folder.join(S::GAMES_DIRECTORY);
        let expected = self.content.directory_name(receipt);
        let protected = self.protected.clone();
        let shared = self.clone();
        let moved = blocking("model.game.installationBusy", move || {
            let source = source.canonicalize().unwrap_or(source);
            std::fs::create_dir_all(&parent)?;
            let protected: Vec<&Path> = protected.iter().map(PathBuf::as_path).collect();
            let mut shown: Option<Instant> = None;
            obelisk_core::installation::relocate(
                &source,
                &parent,
                &expected,
                &protected,
                &cancel,
                |copied, total| {
                    if copied == total || shown.is_none_or(|shown| shown.elapsed() >= PROGRESS) {
                        shown = Some(Instant::now());
                        shared.update(|inner| {
                            if let Some(progress) = &mut inner.state.transfer {
                                progress.completed_bytes = copied;
                                progress.total_bytes = total;
                                // The copy's pace reads as a download's.
                                progress.network_bytes = copied;
                            }
                        });
                    }
                },
            )
        })
        .await
        .map_err(|failure| match failure {
            Failure::Failed(reason) => reason,
            Failure::Cancelled => "model.game.installationBusy".into(),
        })?;
        let relocation = match moved {
            Ok(relocation) => relocation,
            Err(RelocationFailure::Cancelled) => return Ok(None),
            Err(RelocationFailure::Unsafe(_)) => return Err("model.game.unsafeInstallation".into()),
            Err(RelocationFailure::Busy) => return Err("model.game.installationBusy".into()),
            Err(RelocationFailure::Occupied(_)) => {
                return Err("model.installations.moveOccupied".into());
            }
            Err(RelocationFailure::Io(error))
                if error.kind() == std::io::ErrorKind::StorageFull =>
            {
                return Err("model.installations.moveNoSpace".into());
            }
            Err(RelocationFailure::Io(error)) => return Err(error.to_string()),
        };
        let moved = Receipt {
            directory: relocation.directory.to_string_lossy().into_owned(),
            ..receipt.clone()
        };
        let (content, games, followed) = (self.content.clone(), self.folder.clone(), moved.clone());
        let from = relocation.origin.clone();
        let records = blocking("model.game.installationBusy", move || {
            // The Cloud archive names saves by their canonical path.
            let records = content.relocated(&followed, &from);
            if let Some(storefront) = from.parent() {
                games.tidy(storefront);
            }
            records
        })
        .await;
        self.update(|inner| {
            if !matches!(records, Ok(Ok(()))) {
                Self::warn(inner, "model.installations.moveRecordsNotUpdated");
            } else if !relocation.original_removed {
                Self::warn(inner, "model.installations.originalNotRemoved");
            }
        });
        Ok(Some(moved))
    }
}

fn removal_reason(failure: obelisk_core::installation::RemovalFailure) -> Failure {
    use obelisk_core::installation::RemovalFailure;
    Failure::Failed(match failure {
        RemovalFailure::Unsafe(_) => "model.game.unsafeInstallation".into(),
        RemovalFailure::Busy => "model.game.installationBusy".into(),
        RemovalFailure::Io(error) => error.to_string(),
    })
}

/// A runtime's download as its Transfer's progress: the bytes received, and
/// the runtime the game page names.
fn shown(game: &str, progress: runtimes::Progress) -> TransferProgress {
    TransferProgress {
        state: TransferState::Downloading,
        completed_bytes: progress.received,
        total_bytes: progress.total,
        network_bytes: progress.received,
        message: match progress.runtime {
            Runtime::Voile => "model.game.installingVoile",
            Runtime::SteamComponents => "model.game.installingSteamComponents",
            Runtime::EosOverlay => "model.game.installingEosOverlay",
        }
        .into(),
        ..TransferProgress::new(game)
    }
}

#[cfg(test)]
pub(crate) mod tests;
