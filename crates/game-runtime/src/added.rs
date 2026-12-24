//! Added programs: the Windows and Mac programs the player adds to Obelisk by
//! hand, from no storefront, such as osu! or any application, which the
//! sidebar's Other section lists. Each one starts what the player picked: a
//! Mac application, a Windows program on the Mac's disk, or the program an
//! installer the player picked put in the program's own Wine prefix. A
//! Windows program for arm64 is refused as it is picked: no engine runs one
//! yet.
//!
//! A Windows one runs in Wine as a storefront's Windows build does, in its
//! own Wine prefix with its own Launch settings, both named after its id; an
//! installer, and the program it installed, run in Rosetta's Wine, whose
//! prefix holds that program. An installer's run ends with the programs its
//! shortcuts start, which the player picks the program among, or which is the
//! program when there is one. The Added programs' Game sessions are their
//! own, one at a time, for no account, and keep no Cloud saves; the catalog
//! keeps when each one last started from Obelisk and how long it ran.
//! Removing one forgets it, with its Wine prefixes, its Launch settings and
//! its artwork: a program its installer put in its prefix goes with that
//! prefix, while one picked on the Mac's disk stays where it is.
mod catalog;
mod launch;
mod pick;
mod shortcuts;
#[cfg(test)]
mod tests;

pub use catalog::{Artwork, Chosen, Id, Program, Shortcut, Start};
pub use launch::{Added, Configuration, PLAYER, Snapshot, Store, serve};
pub use pick::{Form, Pick, pick};

use crate::{
    Locations,
    installations::{blocking, runtime},
    launch_settings, launch_shell,
    sessions::{Admission, Canceller, Failure, Sessions, Storefront as _, failed},
    supervisor::Phase,
    wine::{self, Install},
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};
use tokio::sync::watch;

/// Why an Added program could not be added, changed or started, as a
/// localization key.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file is no Mac application nor Windows program Obelisk runs.
    #[error("backend.added.notAProgram")]
    NotAProgram,
    /// A Windows program for arm64, which no engine runs yet.
    #[error("backend.added.arm")]
    Arm,
    /// A Mac application for Intel Macs alone.
    #[error("backend.added.intel")]
    Intel,
    /// An artwork the player chose that is no image Obelisk shows, or is too
    /// large.
    #[error("backend.added.notAnImage")]
    NotAnImage,
    /// The catalog, or a file of the program's, could not be read or saved.
    #[error("backend.added.storage")]
    Storage,
    /// No Added program has that id.
    #[error("backend.added.missing")]
    Missing,
    /// A Game session holds the program, or it is being launched or removed.
    #[error("backend.added.busy")]
    Busy,
    #[error("backend.added.session")]
    Session,
    #[error("backend.added.cancelled")]
    Cancelled,
    /// What it starts is no program Obelisk runs.
    #[error("backend.added.unsupported")]
    Unsupported,
    /// What it starts is no longer where it was added: moved, deleted, or on
    /// a disk no longer connected.
    #[error("backend.added.moved")]
    Moved,
    /// What readying or starting the program failed with, shown as every
    /// storefront shows it.
    #[error("{0}")]
    Launch(crate::launch::Error),
    #[error("backend.runtime.rosettaUnavailable")]
    RosettaUnavailable,
}
launch_shell::session_error_conversions!(Error);

impl From<std::io::Error> for Error {
    #[track_caller]
    fn from(error: std::io::Error) -> Self {
        crate::diagnostics::storage_failed(&error);
        Self::Storage
    }
}

/// What the player adds a Windows program as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The program itself, which runs where it is.
    Program,
    /// The installer that installs the program in its prefix, which its
    /// first launch runs.
    Installer,
}

/// A failure a launch of one program ended with, shown until its next
/// launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub program: Id,
    /// A localization key.
    pub error: String,
    /// Greater for each failure than for the last, so two alike tell apart.
    pub number: u64,
}

/// Everything the Added programs present. `revision` grows with every
/// change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub revision: u64,
    /// Every Added program, in the order they were added.
    pub programs: Vec<Program>,
    /// The program whose launch prepares, until its game runs or the launch
    /// ends.
    pub launching: Option<Id>,
    pub report: Option<Report>,
    /// The catalog could not be read: nothing is added or changed until it
    /// can be, so it is never written over.
    pub unreadable: bool,
}

impl State {
    /// Program `id`.
    fn program(&self, id: &Id) -> Result<&Program, Error> {
        self.programs
            .iter()
            .find(|program| &program.id == id)
            .ok_or(Error::Missing)
    }
}

/// The Added programs and the actions on them. Clones share them.
#[derive(Clone)]
pub struct Programs {
    shared: Arc<Shared>,
}

struct Shared {
    locations: Locations,
    sessions: Arc<Sessions<Added>>,
    inner: Mutex<Inner>,
    published: watch::Sender<State>,
}

struct Inner {
    state: State,
    /// What cancels the launch under way.
    launch: Option<Canceller<Added>>,
    /// The programs whose files are being removed, which nothing launches.
    removing: Vec<Id>,
    /// The launch failures reported since Obelisk started.
    failures: u64,
}

impl Programs {
    /// The Added programs whose catalog `locations` keeps, whose Game
    /// sessions `sessions` holds. Each session that ends records its
    /// program's playtime, or the programs its installer left shortcuts to.
    pub fn open(locations: &Locations, sessions: Arc<Sessions<Added>>) -> Self {
        let (programs, unreadable) = match catalog::load(&locations.added) {
            Ok(programs) => (programs, false),
            Err(error) => {
                crate::diagnostics::storage_failed(&error);
                (Vec::new(), true)
            }
        };
        let state = State {
            revision: 1,
            programs,
            launching: None,
            report: None,
            unreadable,
        };
        let (published, _) = watch::channel(state.clone());
        let shared = Arc::new(Shared {
            locations: locations.clone(),
            sessions,
            inner: Mutex::new(Inner {
                state,
                launch: None,
                removing: Vec::new(),
                failures: 0,
            }),
            published,
        });
        Shared::follow_sessions(Arc::downgrade(&shared), shared.sessions.clone());
        Self { shared }
    }

    pub fn state(&self) -> State {
        self.shared.published.borrow().clone()
    }

    /// The folder of the Added programs' catalog and artwork, where
    /// `Program::artwork_path` finds each one's files.
    pub fn folder(&self) -> &Path {
        &self.shared.locations.added
    }

    /// Waits for a revision newer than `after`, or returns at once.
    pub async fn changed(&self, after: u64) -> State {
        let mut receiver = self.shared.published.subscribe();
        let _ = receiver.wait_for(|state| state.revision > after).await;
        receiver.borrow().clone()
    }

    /// Adds what the player picked at `path`, named `title`, else as its
    /// file names it: a Mac application, a Windows program as `role` says,
    /// or a Windows Installer package, which is an installer whatever the
    /// role. A Windows program's icon shows it from then on. Returns its id.
    /// It reads `path`, so it blocks on a slow disk.
    ///
    /// # Errors
    ///
    /// What `pick` refuses `path` with; `Storage` when the catalog cannot be
    /// read or saved.
    pub fn add(&self, path: &Path, title: &str, role: Role) -> Result<Id, Error> {
        let pick = pick(path)?;
        let id = Id::new();
        let added = &self.shared.locations.added;
        let (start, icon) = match (pick.form, role) {
            (Form::Application, _) => (
                Start::Mac {
                    bundle: path.to_owned(),
                },
                None,
            ),
            (Form::Program { .. }, Role::Program) => (
                Start::Windows {
                    program: path.to_owned(),
                },
                icon(added, &id, path),
            ),
            (Form::Program { .. }, Role::Installer) | (Form::Package, _) => (
                Start::Installer {
                    installer: path.to_owned(),
                    found: Vec::new(),
                },
                icon(added, &id, path),
            ),
        };
        let program = Program {
            id: id.clone(),
            title: title_or(title, &pick.title),
            start,
            added_at: crate::unix_now(),
            last_played: None,
            playtime: 0,
            artwork: Artwork {
                icon,
                ..Artwork::default()
            },
        };
        let added = self.shared.change(|programs| {
            programs.push(program);
            Ok(())
        });
        if added.is_err() {
            let _ = catalog::remove_folder(&self.shared.locations.added, &id);
        }
        added.map(|()| id)
    }

    /// Names program `id` `title`; a blank title keeps its name.
    ///
    /// # Errors
    ///
    /// `Missing` for an id no program has; `Storage` when the catalog cannot
    /// be saved.
    pub fn rename(&self, id: &Id, title: &str) -> Result<(), Error> {
        self.shared.change_program(id, |program| {
            program.title = title_or(title, &program.title);
            Ok(())
        })
    }

    /// Shows program `id` with a copy of `image` as its `chosen` artwork, or
    /// without one when None. It copies the image, so it blocks on a slow
    /// disk.
    ///
    /// # Errors
    ///
    /// `NotAnImage` for a file that is no image or is too large; `Missing`
    /// and `Storage` as `rename`.
    pub fn set_artwork(&self, id: &Id, chosen: Chosen, image: Option<&Path>) -> Result<(), Error> {
        let added = &self.shared.locations.added;
        self.shared.program(id)?;
        let kept = image
            .map(|image| catalog::keep_artwork(added, id, chosen, image))
            .transpose()?;
        let mut replaced = None;
        let changed = self.shared.change_program(id, |program| {
            let slot = match chosen {
                Chosen::Cover => &mut program.artwork.cover,
                Chosen::Hero => &mut program.artwork.hero,
            };
            replaced = std::mem::replace(slot, kept.clone());
            Ok(())
        });
        forget_unnamed(added, id, &changed, kept, replaced);
        changed
    }

    /// Makes the Windows program at `path` what program `id` starts, with
    /// `arguments`: one its installer left a shortcut to, or one the player
    /// picked anywhere. A program inside the program's Rosetta prefix runs
    /// there, in Rosetta's Wine; one elsewhere runs where it is. Its icon
    /// shows it from then on. It reads `path`, so it blocks on a slow disk.
    ///
    /// # Errors
    ///
    /// What `pick` refuses a Windows program with, and `NotAProgram` for a
    /// Mac application or a package; `Busy` while it is launched or a Game
    /// session holds it; `Missing` and `Storage` as `rename`.
    pub fn choose(&self, id: &Id, path: &Path, arguments: Vec<String>) -> Result<(), Error> {
        let shared = &self.shared;
        if !matches!(pick(path)?.form, Form::Program { .. }) {
            return Err(Error::NotAProgram);
        }
        let path = path.canonicalize()?;
        let inside = rosetta_prefix(&shared.locations, id)?
            .canonicalize()
            .ok()
            .and_then(|prefix| path.strip_prefix(prefix).ok().map(Path::to_owned));
        let start = match inside {
            Some(program) => Start::Installed { program, arguments },
            None => Start::Windows {
                program: path.clone(),
            },
        };
        let added = &shared.locations.added;
        let icon = icon(added, id, &path);
        let mut replaced = None;
        let changed = shared.update(|inner| {
            shared.refuse_held(inner, id)?;
            shared.save(inner, |programs| {
                let program = find(programs, id)?;
                program.start = start;
                replaced = replace_icon(program, icon.clone());
                Ok(())
            })
        });
        forget_unnamed(added, id, &changed, icon, replaced);
        changed
    }

    /// The C: drive of program `id`'s Rosetta prefix, where an installer it
    /// ran put its programs: the player looks there for the one to start.
    ///
    /// # Errors
    ///
    /// `Missing` for an id no program has.
    pub fn drive(&self, id: &Id) -> Result<PathBuf, Error> {
        self.shared.program(id)?;
        Ok(self.prefix(id)?.join("drive_c"))
    }

    /// Program `id`'s Rosetta prefix on the Mac's disk, which the paths
    /// inside it, such as the program a `Shortcut` starts, are relative to.
    ///
    /// # Errors
    ///
    /// What naming the prefix failed with, which an id's name never does.
    pub fn prefix(&self, id: &Id) -> Result<PathBuf, Error> {
        rosetta_prefix(&self.shared.locations, id)
    }

    /// Launches program `id`, or runs the installer that installs it: its
    /// Game session holds the Added programs until it ends. A failure shows
    /// as the state's report; nothing happens while another session or a
    /// removal holds them.
    pub fn launch(&self, id: &Id) {
        let shared = &self.shared;
        let admitted = shared.update(|inner| {
            if inner.removing.contains(id) {
                return None;
            }
            let program = inner.state.program(id).ok()?.clone();
            let admission = shared
                .sessions
                .admit(id.to_string(), launch::PLAYER.to_owned())?;
            inner.state.launching = Some(id.clone());
            inner.state.report = None;
            inner.launch = Some(admission.canceller());
            Some((admission, program))
        });
        let Some((admission, program)) = admitted else {
            return;
        };
        let canceller = admission.canceller();
        let shared = shared.clone();
        runtime().spawn(async move {
            let outcome = shared.run(admission, program.clone()).await;
            // A launch cancelled through its Game session, such as a
            // declined Rosetta requirement, ends silently too.
            let cancelled = canceller.cancelled();
            shared.update(|inner| {
                if inner.state.launching.as_ref() == Some(&program.id) {
                    inner.state.launching = None;
                }
                inner.launch = None;
                if let Err(Failure::Failed(error)) = outcome
                    && !cancelled
                {
                    inner.failures += 1;
                    inner.state.report = Some(Report {
                        program: program.id.clone(),
                        error,
                        number: inner.failures,
                    });
                }
            });
        });
    }

    /// Stops program `id`'s launch still preparing. A game that runs keeps
    /// running.
    pub fn cancel(&self, id: &Id) {
        let canceller = self.shared.update(|inner| {
            (inner.state.launching.as_ref() == Some(id))
                .then(|| inner.launch.clone())
                .flatten()
        });
        if let Some(canceller) = canceller {
            canceller.cancel();
        }
    }

    /// Forgets program `id`, with its Wine prefixes, its Launch settings and
    /// its artwork. A program its installer put in its prefix goes with it;
    /// one picked on the Mac's disk stays.
    ///
    /// # Errors
    ///
    /// `Busy` while it is launched or a Game session holds it; `Missing` for
    /// an id no program has; `Storage` when its files or the catalog cannot
    /// be removed, which leaves it added.
    pub async fn remove(&self, id: &Id) -> Result<(), Error> {
        let shared = self.shared.clone();
        let id = id.clone();
        let removed = blocking(Added::SESSION_FAILED, move || shared.remove(&id)).await;
        removed.map_err(|_| Error::Session)?
    }

    /// The Launch settings of program `id` when it runs in Wine, None for a
    /// Mac application or a program that is gone. It reads the folder of
    /// what it starts for Easy Anti-Cheat, so it blocks on a slow disk.
    ///
    /// # Errors
    ///
    /// `Missing` for an id no program has.
    pub fn launch_settings(&self, id: &Id) -> Result<Option<launch_settings::View>, Error> {
        let program = self.shared.program(id)?;
        Ok(Target::of(program, &self.shared.locations)
            .ok()
            .filter(|target| target.program.start.runs_in_wine())
            .map(|target| target.view(&self.shared.locations.library)))
    }

    /// Keeps `choices` as the player's Launch settings of program `id`, when
    /// it runs in Wine, and returns them as its next launch applies them. A
    /// program that runs on one engine keeps no choice of engine.
    ///
    /// # Errors
    ///
    /// `Missing` for an id no program has; `Storage` when they cannot be
    /// kept.
    pub fn choose_launch_settings(
        &self,
        id: &Id,
        choices: launch_settings::Choices,
    ) -> Result<Option<launch_settings::View>, Error> {
        let program = self.shared.program(id)?;
        let Some(target) = Target::of(program, &self.shared.locations)
            .ok()
            .filter(|target| target.program.start.runs_in_wine())
        else {
            return Ok(None);
        };
        Ok(Some(launch_settings::choose(
            &self.shared.locations.library,
            target.game(),
            target.install(),
            crate::native::player_locale().as_deref(),
            launch_settings::display_rate(),
            choices,
        )?))
    }
}

impl Shared {
    /// Applies `change` to the state and publishes what it leaves, when that
    /// differs.
    fn update<T>(&self, change: impl FnOnce(&mut Inner) -> T) -> T {
        let mut inner = self.inner.lock().expect("lock poisoned");
        let before = inner.state.clone();
        let result = change(&mut inner);
        if inner.state != before {
            inner.state.revision += 1;
            self.published.send_replace(inner.state.clone());
        }
        result
    }

    /// Saves the catalog `change` leaves of `inner`'s, then keeps it. An
    /// unreadable catalog is never written over.
    fn save(
        &self,
        inner: &mut Inner,
        change: impl FnOnce(&mut Vec<Program>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if inner.state.unreadable {
            return Err(Error::Storage);
        }
        let mut programs = inner.state.programs.clone();
        change(&mut programs)?;
        catalog::save(&self.locations.added, &programs)?;
        inner.state.programs = programs;
        Ok(())
    }

    fn change(
        &self,
        change: impl FnOnce(&mut Vec<Program>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.update(|inner| self.save(inner, change))
    }

    fn change_program(
        &self,
        id: &Id,
        change: impl FnOnce(&mut Program) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.change(|programs| change(find(programs, id)?))
    }

    fn program(&self, id: &Id) -> Result<Program, Error> {
        self.published.borrow().program(id).cloned()
    }

    /// `Busy` while program `id` is launched or removed, or a Game session
    /// holds it.
    fn refuse_held(&self, inner: &Inner, id: &Id) -> Result<(), Error> {
        let session = self.sessions.state();
        let held = inner.state.launching.as_ref() == Some(id)
            || inner.removing.contains(id)
            || session.recovering
            || session
                .active
                .is_some_and(|active| active.game == id.as_str());
        if held { Err(Error::Busy) } else { Ok(()) }
    }

    /// Readies what `program` starts, then hands it to a new supervisor and
    /// follows its Game session until it ends.
    async fn run(&self, admission: Admission<Added>, program: Program) -> Result<(), Failure> {
        let locations = self.locations.clone();
        let target = Target::of(program, &locations).map_err(failed)?;
        // Told apart from a launch that fails: the player moves it back or
        // chooses it again.
        if let Ok(false) = tokio::fs::try_exists(&target.executable).await {
            return Err(failed(Error::Moved));
        }
        let windows = match target.program.start.runs_in_wine() {
            false => None,
            true => {
                // Voile's feed and the game profiles, which decide how a
                // Windows program runs, are read anew.
                self.sessions.runtimes().refresh_before_launch().await;
                let (target, locations) = (target.clone(), locations.clone());
                let installation = blocking(Added::SESSION_FAILED, move || {
                    target.installation(&locations)
                })
                .await?;
                Some(installation.map_err(|error| failed(Error::from(error)))?)
            }
        };
        launch_shell::hand_off(
            admission,
            windows,
            &locations,
            |prefix| target.configuration(&locations, prefix),
            launch::Signing,
        )
        .await
    }

    fn remove(&self, id: &Id) -> Result<(), Error> {
        let program = self.update(|inner| {
            self.refuse_held(inner, id)?;
            let program = inner.state.program(id)?.clone();
            inner.removing.push(id.clone());
            Ok::<_, Error>(program)
        })?;
        let removed = self.remove_files(&program);
        self.update(|inner| {
            inner.removing.retain(|removing| removing != id);
            removed?;
            self.save(inner, |programs| {
                programs.retain(|program| &program.id != id);
                Ok(())
            })
        })
    }

    /// Deletes `program`'s Wine prefixes and Launch settings, then its
    /// artwork.
    fn remove_files(&self, program: &Program) -> Result<(), Error> {
        if program.start.runs_in_wine() {
            let name = program.id.install_name();
            let install = Install::named(&self.locations.added, &name);
            if let Some(removed) = wine::remove(&self.locations, install) {
                removed.map_err(|_| Error::Storage)?;
            }
        }
        catalog::remove_folder(&self.locations.added, &program.id)?;
        Ok(())
    }

    /// Follows the Added programs' Game sessions for as long as `shared`
    /// lives: a launch prepares no more once its game runs, and each session
    /// that ends is recorded once.
    fn follow_sessions(shared: Weak<Shared>, sessions: Arc<Sessions<Added>>) {
        runtime().spawn(async move {
            let (mut after, mut recorded) = (0, None);
            loop {
                let state = sessions.changed(after).await;
                after = state.revision;
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                if let Some(active) = &state.active
                    && active.observed
                    && active.phase == Phase::Running
                {
                    shared.update(|inner| {
                        if inner.state.launching.as_ref().map(Id::as_str) == Some(&active.game) {
                            inner.state.launching = None;
                        }
                    });
                }
                let ended = state
                    .last
                    .filter(|last| last.played.is_some() && recorded.as_ref() != Some(&last.id));
                if let Some(session) = ended {
                    recorded = Some(session.id.clone());
                    let ran = Ran {
                        seconds: session.played.map_or(0, |played| played.seconds),
                        started_at: session.started_at,
                    };
                    let _ = blocking(Added::SESSION_FAILED, move || {
                        shared.ended(&session.game, ran);
                    })
                    .await;
                }
            }
        });
    }

    /// Records that the Game session of the program `game` names ended
    /// after it `ran`: how long its program ran, or the programs the
    /// installer it ran left shortcuts to, which is the program when there is
    /// one. It reads the program's prefix, so it blocks.
    fn ended(&self, game: &str, ran: Ran) {
        let Ok(id) = game.parse::<Id>() else {
            return;
        };
        let Ok(program) = self.program(&id) else {
            return;
        };
        let prefix = match &program.start {
            Start::Installer { .. } => rosetta_prefix(&self.locations, &id).ok(),
            _ => None,
        };
        let installed = prefix.as_deref().map(shortcuts::found);
        let installed_icon = match (&prefix, installed.as_deref()) {
            (Some(prefix), Some([only])) => {
                icon(&self.locations.added, &id, &prefix.join(&only.program))
            }
            _ => None,
        };
        let started = ran.started_at.unwrap_or_else(crate::unix_now);
        let mut replaced = None;
        let recorded = self.change_program(&id, |program| {
            match (&mut program.start, installed) {
                (Start::Installer { .. }, Some(mut found)) if found.len() == 1 => {
                    let only = found.remove(0);
                    program.start = Start::Installed {
                        program: only.program,
                        arguments: only.arguments,
                    };
                    replaced = replace_icon(program, installed_icon.clone());
                }
                (Start::Installer { found: kept, .. }, Some(found)) => *kept = found,
                _ => {
                    program.playtime = program.playtime.saturating_add(ran.seconds);
                    program.last_played = Some(started);
                }
            }
            Ok(())
        });
        forget_unnamed(
            &self.locations.added,
            &id,
            &recorded,
            installed_icon,
            replaced,
        );
        if let Err(error) = recorded {
            crate::diagnostics::log(&format!(
                "An Added program's session went unrecorded: {error}"
            ));
        }
    }
}

/// What a Game session that ended did, as its program's record keeps it.
#[derive(Clone, Copy, Debug)]
struct Ran {
    seconds: u64,
    /// When it started, if this Obelisk saw it start.
    started_at: Option<u64>,
}

/// `title` as the player typed it, else `fallback`.
fn title_or(title: &str, fallback: &str) -> String {
    match title.trim() {
        "" => fallback.to_owned(),
        title => title.to_owned(),
    }
}

/// Shows `program` with `icon`, when there is one, and returns the icon's
/// file it replaced.
fn replace_icon(program: &mut Program, icon: Option<String>) -> Option<String> {
    icon.and_then(|icon| program.artwork.icon.replace(icon))
}

/// Deletes the artwork file of program `id` the catalog no longer names
/// after a `change`: the one `kept` replaced once it succeeded, else `kept`
/// itself. A file left behind only takes room.
fn forget_unnamed(
    added: &Path,
    id: &Id,
    change: &Result<(), Error>,
    kept: Option<String>,
    replaced: Option<String>,
) {
    let unnamed = match change {
        Ok(()) => replaced,
        Err(_) => kept,
    };
    if let Some(name) = unnamed {
        let _ = catalog::forget_artwork(added, id, &name)
            .inspect_err(crate::diagnostics::storage_failed);
    }
}

/// Program `id` among `programs`.
fn find<'a>(programs: &'a mut [Program], id: &Id) -> Result<&'a mut Program, Error> {
    programs
        .iter_mut()
        .find(|program| &program.id == id)
        .ok_or(Error::Missing)
}

/// Keeps the icon of the Windows program at `path` as program `id`'s, and
/// returns its file's name; None for a program without one.
fn icon(added: &Path, id: &Id, path: &Path) -> Option<String> {
    let bytes = crate::pe::Program::open(path)?.icon()?;
    catalog::keep_icon(added, id, &bytes)
        .inspect_err(crate::diagnostics::storage_failed)
        .ok()
}

/// The Rosetta prefix of program `id`, among those `locations` names: where
/// its installer runs, and puts the program it installs.
fn rosetta_prefix(locations: &Locations, id: &Id) -> Result<PathBuf, Error> {
    let name = id.install_name();
    Ok(wine::prefix(
        &locations.wine_prefixes,
        Install::named(&locations.added, &name),
    )?)
}

/// What one launch of an Added program starts, worked out from the catalog.
#[derive(Clone, Debug)]
struct Target {
    program: Program,
    /// The folder that holds what it starts.
    folder: PathBuf,
    /// The name its Wine prefix and its Launch settings go by.
    name: String,
    executable: PathBuf,
    arguments: Vec<String>,
}

impl Target {
    /// What `program` starts, among the places `locations` names.
    fn of(program: Program, locations: &Locations) -> Result<Self, Error> {
        let parent = |path: &Path| path.parent().map(Path::to_owned).ok_or(Error::Unsupported);
        let (folder, executable, arguments) = match &program.start {
            Start::Mac { bundle } => (bundle.clone(), bundle.clone(), Vec::new()),
            Start::Windows { program } => (parent(program)?, program.clone(), Vec::new()),
            Start::Installed {
                program: inside,
                arguments,
            } => {
                let executable = rosetta_prefix(locations, &program.id)?.join(inside);
                (parent(&executable)?, executable, arguments.clone())
            }
            Start::Installer { installer, .. } => {
                (parent(installer)?, installer.clone(), Vec::new())
            }
        };
        Ok(Self {
            name: program.id.install_name(),
            program,
            folder,
            executable,
            arguments,
        })
    }

    /// Its installation as its Wine prefix and Launch settings know it:
    /// named after its program's id, whatever folder holds it, on the engine
    /// its start needs if it needs one.
    fn install(&self) -> Install<'_> {
        Install::named(&self.folder, &self.name).pinned(self.program.start.engine())
    }

    fn game(&self) -> crate::profile::Game<'_> {
        crate::profile::Game::Added {
            id: self.program.id.as_str(),
        }
    }

    /// Its Launch settings, in Obelisk's `library`.
    fn view(&self, library: &Path) -> launch_settings::View {
        launch_settings::of(
            library,
            self.game(),
            self.install(),
            crate::native::player_locale().as_deref(),
            launch_settings::display_rate(),
        )
    }

    /// Its Wine prefix and how its program runs there, for one launch. It
    /// reads the folder of what it starts, so it blocks.
    fn installation(
        &self,
        locations: &Locations,
    ) -> Result<wine::Installation, crate::launch::Error> {
        let view = self.view(&locations.library);
        wine::Installation::new(locations, self.game(), self.install(), view)
    }

    /// The configuration its Game session starts, with the Wine `prefix` of
    /// a Windows program.
    fn configuration(&self, locations: &Locations, prefix: Option<PathBuf>) -> Configuration {
        Configuration {
            home: locations.home.clone(),
            install: self.folder.clone(),
            session_directory: locations.added_sessions.clone(),
            helper: locations.helper.clone(),
            program: self.program.id.to_string(),
            title: self.program.title.clone(),
            prefix,
            executable: self.executable.clone(),
            arguments: self.arguments.clone(),
        }
    }
}
