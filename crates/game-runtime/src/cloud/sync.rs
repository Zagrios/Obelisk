//! One Cloud sync, whatever the storefront: before a launch, after the game
//! exits, or as Cloud maintenance. This module owns the order of the steps,
//! the retries and Cloud questions, the choice between local and Cloud saves
//! and the work left pending in the game's Cloud record. A storefront plugs in
//! as a `Storefront`: the record it holds, its Cloud rules and its Cloud's
//! protocol, `view::Remote`.
use super::record::{self, Configuration as _, Record as _};
use super::{Choice, Control, Phase, Question, Stop, view};
use crate::cloud_status::{self, ProblemKind, UnavailableReason};
use crate::supervisor::client::SessionAlive;
use cloud_vault::{Bindings, Decision, Manifest, RemoteView, Retry, RetryBudget, Vault};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Instant};

#[cfg(test)]
pub(crate) mod tests;

/// How a failed step affects a Cloud sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Another attempt may succeed: the network, a changing remote, an upload
    /// whose outcome is unknown.
    Transient,
    /// Local and Cloud saves both changed since the last sync.
    Conflict,
    /// The storefront's Cloud cannot sync this game for now. Playing without
    /// it leaves local saves safe.
    Unavailable,
    /// Nothing may go on without a sync: storage, ownership, recovery.
    Blocking,
    /// The account's session was refused or revoked.
    Denied,
    Cancelled,
}
impl Kind {
    fn retryable(self) -> bool {
        matches!(self, Self::Transient | Self::Conflict)
    }
    fn launch_anyway(self) -> bool {
        matches!(self, Self::Transient | Self::Unavailable)
    }
}

/// A storefront's failures, as the sync classifies and reports them.
pub(crate) trait Failure:
    From<Stop> + From<cloud_vault::Error> + std::fmt::Debug + Send + 'static
{
    fn kind(&self) -> Kind;
    /// Localization key of the failure.
    fn key(&self) -> String;
    /// An attempt ran out of time.
    fn timed_out() -> Self;
    fn conflict() -> Self;
    /// The installation or durable state a sync needs is missing.
    fn recovery() -> Self;
    /// The storefront has no Cloud rules Obelisk can follow for a game whose
    /// saves Obelisk already holds.
    fn unsupported() -> Self;
    /// The Cloud changed while a view was read, or a commit's listing names a
    /// save it did not send.
    fn changed() -> Self;
}

/// The work a Cloud sync leaves durable for a later sync.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", deny_unknown_fields)]
pub(crate) enum Pending {
    /// A game was admitted; its exit save is not captured yet.
    Capture,
    /// An exit save, or local saves the player kept, wait to be sent.
    Upload { desired: Manifest },
    /// A chosen Cloud version is being applied.
    Applying {
        desired: Manifest,
        remote: RemoteView,
        /// Whether the remote set is written into the installation.
        project: bool,
    },
}
impl Pending {
    pub(crate) fn files(&self) -> Option<&Manifest> {
        match self {
            Self::Capture => None,
            Self::Upload { desired } | Self::Applying { desired, .. } => Some(desired),
        }
    }
    /// Every manifest this work references: staged bytes that garbage
    /// collection must keep.
    pub(crate) fn manifests(&self) -> Vec<&Manifest> {
        match self {
            Self::Capture => Vec::new(),
            Self::Upload { desired } => vec![desired],
            Self::Applying {
                desired, remote, ..
            } => vec![desired, &remote.files],
        }
    }
}

/// A storefront's durable Cloud facts about one game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    pub pending: Option<Pending>,
    /// An uninstall may have removed part of the saves. This records removal
    /// intent, not proof that the installation is absent.
    pub installation_removed: bool,
}

/// Whether the storefront's Cloud can sync this game now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Availability {
    Available,
    Unavailable(UnavailableReason),
}

/// What a storefront adds to a Cloud sync. It holds the game's Cloud record,
/// which the sync reads and writes. Steps that talk to the storefront take
/// the attempt's `Link`, which the sync drops after each attempt; its Cloud's
/// protocol is a `view::Remote` over that link.
#[allow(async_fn_in_trait)]
pub(crate) trait Storefront {
    type Failure: Failure;
    type Record: record::Record<Failure = Self::Failure>;
    type Link;
    type Remote<'a>: view::Remote<Failure = Self::Failure>
    where
        Self: 'a;

    /// Where the game is installed and keeps its saves now.
    fn configuration(&self) -> &<Self::Record as record::Record>::Configuration;
    /// The account the sync runs for.
    fn account(&self) -> &<Self::Record as record::Record>::Account;
    /// `None` until the game's Cloud rules were known once.
    fn record(&self) -> Option<&Self::Record>;
    fn record_mut(&mut self) -> &mut Option<Self::Record>;
    /// A launch may go on without a sync: it knows where the saves live.
    fn offline(&self) -> bool;
    /// Add storefront-specific context to an attempt's error. Even when
    /// the outer deadline expires, the adapter knows which call was active.
    fn diagnose(&self, failure: Self::Failure) -> Self::Failure {
        failure
    }
    /// Before garbage collection: every manifest its durable and in-memory
    /// state references. Staged bytes it does not list may be deleted.
    /// `None` defers the collection, when that state cannot be read.
    fn retained(&mut self) -> Option<Vec<Manifest>>;

    async fn connect(&mut self, control: &Arc<Control>) -> Result<Self::Link, Self::Failure>;
    /// Reads the game's Cloud rules and whether Cloud is on. `adopt` accepts
    /// rules that changed: the local side is captured under the new ones.
    async fn rules(
        &mut self,
        link: &mut Self::Link,
        vault: &mut Vault,
        adopt: bool,
    ) -> Result<Availability, Self::Failure>;
    /// Settles an earlier upload whose outcome was unknown. True once that
    /// outcome is established; false leaves only a fresh comparison.
    async fn settle(&mut self, link: &mut Self::Link, vault: &Vault)
    -> Result<bool, Self::Failure>;
    /// The earlier upload is reconciled: forget what settling it needed.
    fn reconciled(&mut self) -> Result<(), Self::Failure>;
    /// The storefront's Cloud for this attempt, over its link, stopping
    /// with `control`.
    fn remote<'a>(
        &'a mut self,
        link: &'a mut Self::Link,
        control: &'a Control,
    ) -> Result<Self::Remote<'a>, Self::Failure>;
}

/// The game's record, which every step after its Cloud rules needs.
fn held<S: Storefront>(store: &mut S) -> Result<&mut S::Record, S::Failure> {
    store.record_mut().as_mut().ok_or_else(S::Failure::recovery)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Launch,
    Exit,
    /// `installed` compares today's saves; otherwise the archived ones.
    Maintenance {
        installed: bool,
    },
}
impl Purpose {
    /// Today's saves are captured under the rules just read.
    fn fresh(self) -> bool {
        matches!(self, Self::Launch | Self::Maintenance { installed: true })
    }
}

/// One game's Cloud sync for one account.
pub(crate) struct CloudSync<S: Storefront> {
    store: S,
    vault: Vault,
    views: view::Views,
    control: Arc<Control>,
    /// The Game session whose game guard this sync takes.
    session_id: String,
    shown: Option<(RemoteView, Manifest)>,
    /// How the current operation ended without a sync, for the status file.
    problem: Option<(ProblemKind, String)>,
}

type Outcome<S> = Result<(), <S as Storefront>::Failure>;

impl<S: Storefront> CloudSync<S> {
    pub(crate) fn open(
        mut store: S,
        control: Arc<Control>,
        session_id: String,
    ) -> Result<Self, S::Failure> {
        let (vault, record) = record::locked(store.configuration(), store.account())?;
        *store.record_mut() = record;
        Ok(Self {
            store,
            vault,
            views: view::Views::default(),
            control,
            session_id,
            shown: None,
            problem: None,
        })
    }

    pub(crate) fn store(&self) -> &S {
        &self.store
    }

    /// The launch check. `alive` answers for a previous session whose game
    /// guard remains; the caller holds the storefront's owner lock.
    pub(crate) async fn prepare(&mut self, alive: &SessionAlive<'_>) -> Outcome<S> {
        self.operation(async |sync| {
            // The previous game's exit capture can still be pending after
            // "Launch anyway". Only a launch can ask again. Leave the capture
            // pending and keep blocking on storage or ownership failures.
            match sync.recover_dead_owner(alive) {
                Err(failure) if failure.kind() == Kind::Unavailable => {}
                recovered => recovered?,
            }
            sync.run(Purpose::Launch).await
        })
        .await
        .inspect_err(|failure| {
            if failure.kind() != Kind::Cancelled {
                self.control.show(Phase::Failed, Some(failure.key()));
            }
        })
    }

    /// Inside the admission lock: the game is about to run.
    pub(crate) fn started(&mut self) -> Outcome<S> {
        self.control.check()?;
        let Some(mut work) = self.work() else {
            return Ok(());
        };
        // A persisted marker schedules the exit capture even if the
        // supervisor disappears while the game runs.
        work.pending = Some(Pending::Capture);
        self.save(work)?;
        self.vault.game_started(&self.session_id)?;
        Ok(())
    }

    /// Settles the exit save. `confirmed` is false when exec was never
    /// confirmed: the save is then only captured and kept pending. Never
    /// fails: its result lives in the Cloud status.
    pub(crate) async fn finished(&mut self, confirmed: bool) {
        let syncs = self.vault.syncs();
        self.problem = None;
        if let Err(failure) = self.finish(confirmed).await {
            if failure.kind() != Kind::Cancelled {
                self.note(&failure);
                self.problem
                    .get_or_insert_with(|| (ProblemKind::Failed, failure.key()));
            }
            // An unanswered conflict still reports why the save waits.
            let reason = match &self.problem {
                Some((ProblemKind::Conflict, key)) => key.clone(),
                _ => failure.key(),
            };
            self.control.show(Phase::Pending, Some(reason));
        }
        self.record_outcome(syncs);
        self.collect_garbage();
    }

    /// A launch abandoned before spawn releases its Cloud work.
    pub(crate) fn aborted(&mut self) {
        if self.guard_held() {
            let _ = self.vault.game_exited(&self.session_id);
            if self.capture_exit().is_ok() {
                self.control.show(Phase::Pending, None);
            }
        }
        // Account revocation abandoned this launch: its authorization ends now.
        if self.control.revoked() {
            let _ = self.vault.revoke();
        }
    }

    /// Cloud maintenance: a two-way sync without a launch. The caller holds
    /// the idle guard, so no supervisor or game owns the saves.
    pub(crate) async fn maintain(&mut self, alive: &SessionAlive<'_>) -> Outcome<S> {
        self.operation(async |sync| {
            sync.recover_dead_owner(alive)?;
            let installed = !sync.installation_absent()?;
            sync.run(Purpose::Maintenance { installed }).await
        })
        .await
    }

    /// A launch check or Cloud maintenance, with its outcome recorded.
    async fn operation(&mut self, body: impl AsyncFnOnce(&mut Self) -> Outcome<S>) -> Outcome<S> {
        let syncs = self.vault.syncs();
        self.problem = None;
        self.collect_garbage();
        let result = body(self).await;
        if let Err(failure) = &result
            && self.problem.is_none()
        {
            self.problem = Some((ProblemKind::Failed, failure.key()));
        }
        if let Err(failure) = &result
            && failure.kind() != Kind::Cancelled
        {
            self.note(failure);
        }
        self.record_outcome(syncs);
        self.collect_garbage();
        result
    }

    fn note(&self, failure: &S::Failure) {
        crate::diagnostics::add_to_note(
            &self.store.configuration().note(),
            &format!(
                "Cloud sync failed at {}: {} ({failure:?})\n",
                crate::unix_now(),
                failure.key()
            ),
        );
    }

    async fn finish(&mut self, confirmed: bool) -> Outcome<S> {
        if self.guard_held() {
            self.vault.game_exited(&self.session_id)?;
        }
        if self.work().is_none() {
            return Ok(());
        }
        self.capture_exit()?;
        if !confirmed {
            self.control.show(Phase::Pending, None);
            return Ok(());
        }
        if self.control.revoked() {
            self.vault.revoke()?;
            self.control.show(Phase::Pending, None);
            return Ok(());
        }
        self.collect_garbage();
        let result = self.run(Purpose::Exit).await;
        if result.is_err() && self.control.revoked() {
            let _ = self.vault.revoke();
        }
        result
    }

    fn guard_held(&self) -> bool {
        self.vault.game_session() == Some(self.session_id.as_str())
    }

    /// The work the game's record holds, `None` until its Cloud rules were
    /// known once.
    fn work(&self) -> Option<Work> {
        self.store.record().map(|record| record.work())
    }

    fn save(&mut self, work: Work) -> Outcome<S> {
        let record = held(&mut self.store)?;
        record.set_work(work);
        record.save()
    }

    fn installation_absent(&self) -> Result<bool, S::Failure> {
        Ok(record::absent(self.store.configuration().install())?)
    }

    /// Where each save lives: the local set, and `remote`'s names. `create`
    /// makes their directories inside an installation that exists. The
    /// record keeps what it bound.
    fn bindings(
        &mut self,
        remote: Option<&Manifest>,
        create: bool,
    ) -> Result<Bindings, S::Failure> {
        let record = held(&mut self.store)?;
        let bindings = record.bindings(&self.vault, remote, create)?;
        record.save()?;
        Ok(bindings)
    }

    fn mark(&self, change: impl FnOnce(&mut cloud_status::Record)) {
        // Display state only: a failed write must not fail the sync itself.
        let root = self.store.configuration().root();
        if let Err(error) = cloud_status::update(root, self.vault.scope(), change) {
            eprintln!("Cloud status not recorded: {error}");
        }
    }

    fn has_pending_work(&self) -> bool {
        self.work().is_some_and(|work| work.pending.is_some()) || self.vault.pending().is_some()
    }

    /// Keep a failure's cause even when the pending save takes precedence
    /// in the indicator. A successful sync clears it.
    fn record_outcome(&mut self, syncs: u64) {
        let problem = self.problem.take();
        if self.vault.syncs() != syncs || problem.is_some() {
            self.mark(cloud_status::outcome(
                problem,
                self.vault.confirmed_upload_at(),
            ));
        }
    }

    /// Only the matching session's actual exit may clear its game guard.
    fn recover_dead_owner(&mut self, alive: &SessionAlive<'_>) -> Outcome<S> {
        if let Some(old) = self.vault.game_session().map(str::to_owned) {
            if alive(&old).map_err(|_| S::Failure::recovery())? {
                return Err(cloud_vault::Error::Busy.into());
            }
            self.vault.game_exited(&old)?;
            self.vault.recover_local()?;
            if self.work().is_some() {
                self.capture_exit()?;
            }
            return Ok(());
        }
        self.vault.recover_local()?;
        self.recover_applying()?;
        if self
            .work()
            .is_some_and(|work| matches!(work.pending, Some(Pending::Capture)))
        {
            self.capture_exit()?;
        }
        Ok(())
    }

    /// An interrupted Cloud choice either completed or leaves its local
    /// version to send again.
    fn recover_applying(&mut self) -> Outcome<S> {
        let Some(mut work) = self.work() else {
            return Ok(());
        };
        if let Some(Pending::Applying {
            desired,
            remote,
            project,
        }) = work.pending.clone()
        {
            let completed = self.vault.baseline() == Some(&remote)
                && (!project || self.vault.local() == Some(&remote.files));
            work.pending = (!completed).then_some(Pending::Upload { desired });
            self.save(work)?;
        }
        Ok(())
    }

    /// Captures the saves the game left as pending work. After an uninstall,
    /// files already removed keep their archived version and no directory is
    /// recreated.
    fn capture_exit(&mut self) -> Outcome<S> {
        let mut work = self.work().ok_or_else(S::Failure::recovery)?;
        let removed = work.installation_removed;
        let bindings = self.bindings(None, !removed)?;
        let desired = record::capture(&mut self.vault, bindings, removed)?;
        work.pending = Some(Pending::Upload { desired });
        self.save(work)
    }

    /// Launch anyway: ownership still applies offline, and the archive holds
    /// today's saves. Files an uninstall removed keep their archived version.
    fn capture_offline(&mut self) -> Outcome<S> {
        let Some(work) = self.work() else {
            return Ok(());
        };
        let bindings = self.bindings(None, true)?;
        self.vault.activate(&bindings)?;
        if !work.installation_removed {
            self.vault.capture(&bindings)?;
        }
        Ok(())
    }

    /// Compares until both sides agree, the player decides or the retries run
    /// out. Only a launch asks about failures; a conflict is asked always.
    async fn run(&mut self, purpose: Purpose) -> Outcome<S> {
        let mut budget = RetryBudget::new(Instant::now());
        let mut last = None;
        let mut choice = None;
        loop {
            self.control.check()?;
            let remaining = match budget.poll(Instant::now()) {
                Retry::Wait(wait) => {
                    self.control.wait(wait).await?;
                    continue;
                }
                Retry::Defer => {
                    let last = last.take().unwrap_or_else(S::Failure::timed_out);
                    if purpose != Purpose::Launch {
                        self.problem = Some((ProblemKind::Failed, last.key()));
                        return Err(last);
                    }
                    match self.ask_after_failure(&last).await? {
                        Choice::Retry => {
                            budget = RetryBudget::new(Instant::now());
                            continue;
                        }
                        _ => {
                            // Launch anyway: preserve today's saves for the next sync.
                            // Rules the Cloud cannot follow find no saves to preserve.
                            self.problem = Some((ProblemKind::Failed, last.key()));
                            match self.capture_offline() {
                                Err(failure) if failure.kind() == Kind::Unavailable => {}
                                captured => captured?,
                            }
                            self.control.show(Phase::Pending, Some(last.key()));
                            return Ok(());
                        }
                    }
                }
                Retry::Attempt { remaining } => remaining,
            };
            self.control.show(
                if purpose == Purpose::Launch {
                    Phase::Checking
                } else {
                    Phase::Syncing
                },
                None,
            );
            let control = self.control.clone();
            let attempt = self.attempt(purpose, choice.take());
            let result = match tokio::time::timeout(remaining, control.interruptible(attempt)).await
            {
                Ok(Ok(result)) => result,
                Ok(Err(stop)) => Err(stop.into()),
                Err(_) => Err(S::Failure::timed_out()),
            };
            let failure = match result {
                Ok(()) => return Ok(()),
                Err(failure) => self.store.diagnose(failure),
            };
            match failure.kind() {
                Kind::Conflict if self.shown.is_some() => {
                    let answer = self
                        .control
                        .ask(Question::Conflict, Some(failure.key()))
                        .await;
                    match answer {
                        Ok(answer @ (Choice::Local | Choice::Cloud)) => {
                            self.mark(cloud_status::answered);
                            choice = Some(answer);
                            budget = RetryBudget::new(Instant::now());
                        }
                        answer => {
                            self.problem = Some((ProblemKind::Conflict, failure.key()));
                            return Err(match answer {
                                Err(stop) => stop.into(),
                                Ok(_) => Stop::Cancelled.into(),
                            });
                        }
                    }
                }
                Kind::Denied | Kind::Cancelled => {
                    self.problem = Some((ProblemKind::Failed, failure.key()));
                    return Err(failure);
                }
                kind => {
                    budget.failed(Instant::now(), !kind.retryable());
                    last = Some(failure);
                }
            }
        }
    }

    /// Retry or Launch anyway, once a launch check's retries are spent.
    async fn ask_after_failure(&mut self, last: &S::Failure) -> Result<Choice, S::Failure> {
        self.note(last);
        let question = Question::Failed {
            launch_anyway: last.kind().launch_anyway() && self.store.offline(),
        };
        match self.control.ask(question, Some(last.key())).await {
            Ok(choice @ (Choice::Retry | Choice::LaunchAnyway)) => Ok(choice),
            answer => {
                self.problem = Some((ProblemKind::Failed, last.key()));
                Err(match answer {
                    Err(stop) => stop.into(),
                    Ok(_) => Stop::Cancelled.into(),
                })
            }
        }
    }

    async fn attempt(&mut self, purpose: Purpose, choice: Option<Choice>) -> Outcome<S> {
        self.control.check()?;
        self.vault.recover_local()?;
        self.recover_applying()?;
        let mut link = self.store.connect(&self.control).await?;
        match self
            .store
            .rules(&mut link, &mut self.vault, purpose.fresh())
            .await?
        {
            Availability::Available => self.mark(cloud_status::available),
            Availability::Unavailable(reason) => return self.unavailable(purpose, reason),
        }
        // Read before the vault retires an earlier upload below.
        let retrying = self.has_pending_work();
        let captured = if purpose.fresh() {
            None
        } else {
            Some(self.captured_local(purpose)?)
        };
        // A prior request may have committed. Never replay it: a fresh
        // verified complete view admits a new comparison.
        let previous = match self.vault.pending() {
            Some(_) => Some(self.store.settle(&mut link, &self.vault).await?),
            None => None,
        };
        let remote = self
            .views
            .read(
                &mut self.store.remote(&mut link, &self.control)?,
                &self.vault,
                &self.control,
            )
            .await?;
        if let Some(settled) = previous {
            self.reconcile_previous(&remote, settled)?;
        }
        match captured {
            None => {
                self.compare_fresh(&mut link, purpose, &remote, retrying, choice)
                    .await?
            }
            Some(local) => {
                self.compare_captured(&mut link, &remote, local, choice)
                    .await?
            }
        }
        self.control.show(
            if purpose == Purpose::Launch {
                Phase::Ready
            } else {
                Phase::Synced
            },
            None,
        );
        Ok(())
    }

    fn unavailable(&mut self, purpose: Purpose, reason: UnavailableReason) -> Outcome<S> {
        self.mark(cloud_status::unavailable(reason));
        if reason == UnavailableReason::Disabled {
            if purpose.fresh() {
                self.capture_offline()?;
            } else if let Some(mut work) = self.work() {
                // Cloud is off, so this save is never sent. It stays in the
                // archive as the local snapshot, but not as pending work.
                work.pending = None;
                self.save(work)?;
            }
            self.control.show(Phase::Disabled, None);
            return Ok(());
        }
        if reason == UnavailableReason::NoCloud {
            self.forget_empty_record()?;
        }
        // Pending work must not pass for a game without Cloud.
        if record::holds_saves(&self.vault, self.work().is_some()) {
            return Err(S::Failure::unsupported());
        }
        self.control.show(Phase::Unsupported, None);
        Ok(())
    }

    /// A game without Cloud keeps no record that holds nothing: no work, no
    /// upload to settle, and no save in the vault. Obelisk 0.6.4 saved one
    /// for Steam games whose Cloud is off: kept, it would pass for saves
    /// without Cloud and refuse every launch. A record that holds anything
    /// stays.
    fn forget_empty_record(&mut self) -> Outcome<S> {
        let Some(saved) = self.store.record() else {
            return Ok(());
        };
        if saved.work().pending.is_some()
            || saved.uncertain()
            || record::holds_saves(&self.vault, false)
        {
            return Ok(());
        }
        record::forget::<S::Record>(self.store.configuration(), self.store.account())?;
        *self.store.record_mut() = None;
        Ok(())
    }

    fn reconcile_previous(&mut self, current: &RemoteView, settled: bool) -> Outcome<S> {
        self.control.check()?;
        let account = S::Record::identity(self.store.account());
        self.vault.settle_pending(account, current, settled)?;
        self.store.reconciled()
    }

    /// Today's saves against the Cloud. A launch sends them only to finish
    /// earlier work; maintenance syncs both ways.
    async fn compare_fresh(
        &mut self,
        link: &mut S::Link,
        purpose: Purpose,
        remote: &RemoteView,
        retrying: bool,
        choice: Option<Choice>,
    ) -> Outcome<S> {
        let mut work = self.work().ok_or_else(S::Failure::recovery)?;
        if self.installation_absent()? {
            return Err(S::Failure::recovery());
        }
        let removed = work.installation_removed;
        let bindings = self.bindings(Some(&remote.files), true)?;
        self.vault.activate(&bindings)?;
        // After a reinstall, missing files keep their archived version: an
        // uninstall never deletes Cloud saves.
        let local = if removed {
            self.vault.capture_preserving_missing(&bindings)?
        } else {
            self.vault.capture(&bindings)?
        };
        let maintenance = purpose != Purpose::Launch;
        // Saves unchanged since the last sync are compared, not queued: a
        // failed check must not report them as waiting to be sent.
        let queued = retrying
            || maintenance && self.vault.baseline().map(|base| &base.files) != Some(&local);
        if queued {
            work.pending = Some(Pending::Upload {
                desired: local.clone(),
            });
            self.save(work.clone())?;
        }
        let decision = self.decide(&mut work, &local, remote, choice)?;
        self.control.check()?;
        match decision {
            Decision::Converged => {
                if removed {
                    self.vault.restore_local(&bindings)?;
                }
                self.vault.confirm_equal(&local, remote)?;
            }
            Decision::Download => {
                work.pending = Some(Pending::Applying {
                    desired: local.clone(),
                    remote: remote.clone(),
                    project: true,
                });
                self.save(work.clone())?;
                let chosen = choice == Some(Choice::Cloud) || removed;
                self.vault
                    .apply_download(&bindings, remote, remote, chosen)?;
            }
            Decision::KeepLocal => {
                if removed {
                    self.vault.restore_local(&bindings)?;
                }
                if queued {
                    self.send(link, &mut work, &local, remote).await?;
                }
            }
            Decision::Conflict => unreachable!("decide reports conflicts"),
        }
        self.shown = None;
        self.save(Work {
            pending: None,
            installation_removed: false,
        })
    }

    /// The captured saves an exit or an uninstalled game's maintenance sends.
    fn captured_local(&self, purpose: Purpose) -> Result<Manifest, S::Failure> {
        let work = self.work().ok_or_else(S::Failure::recovery)?;
        match work.pending.as_ref().and_then(Pending::files) {
            Some(local) => Ok(local.clone()),
            None if purpose == Purpose::Exit => Err(S::Failure::recovery()),
            // Without an exit save, an upload still in the vault supplies it,
            // or else the archive.
            None => self
                .vault
                .pending()
                .map(|pending| pending.desired.clone())
                .or_else(|| self.vault.local().cloned())
                .ok_or_else(S::Failure::recovery),
        }
    }

    /// Captured saves against the Cloud: an exit save, or an uninstalled
    /// game's archive, whose installation is never recreated.
    async fn compare_captured(
        &mut self,
        link: &mut S::Link,
        remote: &RemoteView,
        local: Manifest,
        choice: Option<Choice>,
    ) -> Outcome<S> {
        let mut work = self.work().ok_or_else(S::Failure::recovery)?;
        let absent = self.installation_absent()?;
        let removed = work.installation_removed;
        if absent && !removed {
            return Err(S::Failure::recovery());
        }
        let bindings = self.bindings(Some(&remote.files), !absent)?;
        let decision = self.decide(&mut work, &local, remote, choice)?;
        self.control.check()?;
        match decision {
            Decision::Converged => self.vault.confirm_equal(&local, remote)?,
            Decision::Download => {
                work.pending = Some(Pending::Applying {
                    desired: local.clone(),
                    remote: remote.clone(),
                    project: !absent,
                });
                self.save(work.clone())?;
                if absent {
                    // A Cloud choice resolves remote work only. The archived
                    // local version stays, and a reinstall asks again.
                    self.vault.confirm_equal(&remote.files, remote)?;
                } else {
                    // Never replace files edited since the captured version.
                    if self.vault.capture(&bindings)? != local {
                        return Err(S::Failure::conflict());
                    }
                    let chosen = choice == Some(Choice::Cloud) || removed;
                    self.vault
                        .apply_download(&bindings, remote, remote, chosen)?;
                }
            }
            Decision::KeepLocal => self.send(link, &mut work, &local, remote).await?,
            Decision::Conflict => unreachable!("decide reports conflicts"),
        }
        self.shown = None;
        self.save(Work {
            pending: None,
            installation_removed: removed && absent,
        })
    }

    /// A choice applies only to the question it answered. Without one, the
    /// removal fence and the vault decide.
    fn decide(
        &mut self,
        work: &mut Work,
        local: &Manifest,
        remote: &RemoteView,
        choice: Option<Choice>,
    ) -> Result<Decision, S::Failure> {
        if let Some(choice) = choice {
            if self
                .shown
                .as_ref()
                .is_none_or(|(shown, files)| shown != remote || files != local)
            {
                return self.conflict(work, local, remote);
            }
            self.shown = None;
            return match choice {
                Choice::Local => {
                    self.vault.choose_local(remote, remote)?;
                    Ok(Decision::KeepLocal)
                }
                Choice::Cloud => Ok(Decision::Download),
                _ => Err(Stop::Cancelled.into()),
            };
        }
        self.shown = None;
        // A reinstall can lack saves nobody deleted: never infer upload intent
        // from them, or replace unrelated saves with an entire archive.
        let decision = if work.installation_removed && local != &remote.files {
            Decision::Conflict
        } else {
            self.vault.decision(local, remote)?
        };
        if decision == Decision::Conflict {
            return self.conflict(work, local, remote);
        }
        Ok(decision)
    }

    /// An unanswered conflict is unsettled work, durable before it is shown.
    fn conflict(
        &mut self,
        work: &mut Work,
        local: &Manifest,
        remote: &RemoteView,
    ) -> Result<Decision, S::Failure> {
        self.shown = Some((remote.clone(), local.clone()));
        work.pending = Some(Pending::Upload {
            desired: local.clone(),
        });
        self.save(work.clone())?;
        Err(S::Failure::conflict())
    }

    async fn send(
        &mut self,
        link: &mut S::Link,
        work: &mut Work,
        local: &Manifest,
        remote: &RemoteView,
    ) -> Outcome<S> {
        if work.pending.as_ref().and_then(Pending::files) != Some(local) {
            work.pending = Some(Pending::Upload {
                desired: local.clone(),
            });
            self.save(work.clone())?;
        }
        self.control.check()?;
        let account = S::Record::identity(self.store.account());
        view::send(
            &mut self.store.remote(link, &self.control)?,
            &mut self.vault,
            account,
            local,
            remote,
            &self.control,
        )
        .await
    }

    /// Only between operations: staged bytes must first be referenced by the
    /// vault or the storefront's durable state.
    fn collect_garbage(&mut self) {
        self.views.forget();
        let Some(mut retained) = self.store.retained() else {
            return;
        };
        if let Some((remote, local)) = &self.shown {
            retained.extend([remote.files.clone(), local.clone()]);
        }
        let retained: Vec<&Manifest> = retained.iter().collect();
        if let Err(error) = self.vault.collect_garbage(&retained) {
            // Housekeeping failure must not turn an acknowledged sync into a
            // failed transfer. The next operation boundary tries again.
            eprintln!("Cloud cache cleanup deferred: {error}");
        }
    }
}
