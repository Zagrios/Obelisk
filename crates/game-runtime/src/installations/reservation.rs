//! The Reservation rule: what holds an account's installations now, and so
//! what may start. The gate the state publishes and the download queue's
//! turns both come from here, so a button and the queue never disagree. The
//! storefront's accounts share its installations: what one's actions hold,
//! its claims, holds for the others too.
use super::{Inner, Job, Queued, QueuedTransfer, Storefront};
use crate::sessions;

/// What may start now, of one kind of action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening<G> {
    Closed,
    /// It may start, for any game but these.
    Open {
        except: Vec<G>,
    },
}

impl<G: PartialEq> Opening<G> {
    pub fn allows(&self, game: &G) -> bool {
        match self {
            Self::Closed => false,
            Self::Open { except } => !except.contains(game),
        }
    }
}

/// What the Reservation lets start now. A Game session holds its own game's
/// files, a Transfer its own game, and an uninstall or Cloud maintenance the
/// whole storefront's installations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate<G> {
    /// A Transfer, which waits in the download queue.
    pub modify: Opening<G>,
    /// An uninstall: no Transfer, launch or other uninstall of the
    /// storefront runs.
    pub uninstall: Opening<G>,
    /// A launch: no Game session runs. A Transfer holds only its own game.
    pub launch: Opening<G>,
    pub maintain: Opening<G>,
}

/// What one account's actions hold of its storefront's installations: its
/// part of the Reservation, which its neighbours read too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Claims<G> {
    /// Its Cloud maintenance runs.
    pub(super) maintaining: bool,
    /// The game of its launch still preparing.
    pub(super) launching: Option<G>,
    /// The game whose files it removes.
    pub(super) uninstalling: Option<G>,
    /// A Transfer or move of its own is under way.
    pub(super) downloading: bool,
    /// The game of that Transfer or move.
    pub(super) transferring: Option<G>,
    /// The game of each of its queued jobs, waiting or under way, in queue
    /// order.
    pub(super) queued: Vec<G>,
    /// Its Transfers in the download queue, waiting or under way, which a
    /// neighbour's page shows as queued and may stop: not a launch's own,
    /// nor a move.
    pub(super) transfers: Vec<QueuedTransfer<G>>,
}

impl<G: Clone + PartialEq> Claims<G> {
    /// What `inner`'s actions hold now.
    pub(super) fn of<S: Storefront<Game = G>>(inner: &Inner<S>) -> Self {
        let state = &inner.state;
        let downloading = inner.running.is_some();
        Claims {
            maintaining: state.maintenance.is_some(),
            launching: state.launch_game.clone().filter(|_| state.launching),
            uninstalling: state.uninstall_game.clone(),
            downloading,
            transferring: state.transfer_game.clone().filter(|_| downloading),
            queued: inner
                .queued
                .iter()
                .map(|queued| queued.transfer.game())
                .collect(),
            transfers: inner
                .queued
                .iter()
                .filter(|queued| matches!(queued.job, Job::Transfer { .. }))
                .map(Queued::shown)
                .collect(),
        }
    }
}

/// What holds an account's installations now: the account, its storefront's
/// Game sessions, and the actions of every account of the storefront, its
/// own and its neighbours'.
#[derive(Clone, Debug)]
pub(super) struct Reservation<G> {
    signed_out: bool,
    /// A DEBUG diagnostic fences the storefront like a Game session would.
    diagnostic: bool,
    /// Cloud maintenance runs: it holds every game of the storefront.
    maintaining: bool,
    /// A session a previous Obelisk left may still run.
    recovering: bool,
    /// The game of the storefront's Game session, whichever account's.
    session: Option<G>,
    /// The game of the launch still preparing.
    launching: Option<G>,
    /// The game whose files go.
    uninstalling: Option<G>,
    /// A Transfer or move is under way.
    downloading: bool,
    /// The game of that Transfer or move.
    transferring: Option<G>,
    /// The game of each queued job, waiting or under way: the account's in
    /// queue order, then its neighbours'.
    queued: Vec<G>,
    /// Those of them a neighbour queued.
    elsewhere: Vec<G>,
}

impl<G: Clone + PartialEq> Reservation<G> {
    /// What holds `inner`'s installations, beside the Game sessions
    /// `sessions` shows: what its actions claim, its `own`, and what its
    /// `neighbours` claim.
    pub(super) fn of<S: Storefront<Game = G>>(
        inner: &Inner<S>,
        sessions: &sessions::State<S>,
        own: &Claims<G>,
        neighbours: &[Claims<G>],
    ) -> Self {
        let all = || std::iter::once(own).chain(neighbours);
        Reservation {
            signed_out: inner.signed_out,
            diagnostic: inner.diagnostic,
            maintaining: all().any(|claims| claims.maintaining),
            recovering: sessions.recovering,
            session: sessions.active.as_ref().map(|active| active.game.clone()),
            launching: all().find_map(|claims| claims.launching.clone()),
            uninstalling: all().find_map(|claims| claims.uninstalling.clone()),
            downloading: all().any(|claims| claims.downloading),
            transferring: all().find_map(|claims| claims.transferring.clone()),
            queued: all()
                .flat_map(|claims| claims.queued.iter().cloned())
                .collect(),
            elsewhere: neighbours
                .iter()
                .flat_map(|claims| claims.queued.iter().cloned())
                .collect(),
        }
    }

    /// Nothing starts: the account signed out, a diagnostic or Cloud
    /// maintenance holds the storefront, or a recovery has not settled.
    fn held(&self) -> bool {
        self.signed_out || self.diagnostic || self.maintaining || self.recovering
    }

    /// Rediscovery only reads a completed installation. It may take place
    /// during session recovery, but never race a change to the same files.
    pub(super) fn can_recover(&self, game: &G) -> bool {
        !self.signed_out
            && self.uninstalling.as_ref() != Some(game)
            && self.transferring.as_ref() != Some(game)
            && !self.queued.contains(game)
    }

    /// What may start now, as the state shows it.
    pub(super) fn gate(&self) -> Gate<G> {
        let held = self.held();
        // The games a Game session holds, or whose Transfer is queued or under way.
        let busy: Vec<G> = self.session.iter().chain(&self.queued).cloned().collect();
        // A Transfer waits in the queue: one per game, never of a game a Game
        // session, a Transfer or an uninstall holds.
        let modify = opening(held, busy.iter().chain(&self.uninstalling));
        // An uninstall has the storefront's installations to itself.
        let uninstall = opening(
            held || self.downloading || self.launching.is_some() || self.uninstalling.is_some(),
            &busy,
        );
        // One Cloud operation at a time: a Game session, a launch or maintenance
        // keeps every game out, a Transfer or uninstall only its own.
        let maintain = opening(
            held || self.launching.is_some() || self.session.is_some(),
            self.transferring.iter().chain(&self.uninstalling),
        );
        // A launch waits for another launch and every Game session, and for an
        // uninstall or Cloud maintenance. A Transfer holds only its own game: a
        // launch that needs one goes first in the queue.
        let launch = opening(
            held || self.launching.is_some()
                || self.uninstalling.is_some()
                || self.session.is_some(),
            &self.transferring,
        );
        Gate {
            modify,
            uninstall,
            launch,
            maintain,
        }
    }

    /// Whether the queued `job` of `game` may start now: no Game session
    /// holds its game, and no Transfer, uninstall or Cloud maintenance holds
    /// the storefront. A move also waits for its game's launch, which goes
    /// before it. A launch's own Transfer never asks: it goes first, and
    /// would have a Transfer's answer.
    pub(super) fn starts(&self, game: &G, job: &Job) -> bool {
        !self.held()
            && !self.downloading
            && self.uninstalling.is_none()
            && self.session.as_ref() != Some(game)
            && !(*job == Job::Move && self.launching.as_ref() == Some(game))
    }

    /// Where the games folder's moves may queue now: anywhere but the game
    /// whose files go, unless the account signed out or a diagnostic runs,
    /// and but the games a neighbour's job queues, which that neighbour
    /// moves: an installation they share moves once. Whatever else holds the
    /// storefront only delays their turn. Closed, nothing of the account
    /// follows a new games folder either: no move queues and no new
    /// installation still waiting goes there.
    pub(super) fn moves(&self) -> Opening<G> {
        opening(
            self.signed_out || self.diagnostic,
            self.uninstalling.iter().chain(&self.elsewhere),
        )
    }
}

/// `Closed` when `closed`, else open for every game but `except`.
fn opening<'a, G: Clone + 'a>(closed: bool, except: impl IntoIterator<Item = &'a G>) -> Opening<G> {
    match closed {
        true => Opening::Closed,
        false => Opening::Open {
            except: except.into_iter().cloned().collect(),
        },
    }
}

#[cfg(test)]
mod tests;
