//! An Added program's Game session: the program its configuration names,
//! natively or in its Wine prefix, for no account. Its supervisor is the
//! bundled host's `added-supervise`.
use super::{Error, Id};
use crate::{
    launch_shell::{self, Build, Installed, Launchable, NoCredential, Request},
    runtimes::Runtime,
    supervisor::{
        self, Record, Target,
        architecture::Architecture,
        session::{self as lifecycle, LaunchCloud, Opening, Prepared, Session},
    },
};
use obelisk_core::{Platform, launch::LaunchTarget};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

/// The one account an Added program's Game sessions are for: the Mac's
/// player, as no storefront signs them in.
pub const PLAYER: &str = "player";

/// The Added programs, as Game sessions and the launch shell know them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Added;

/// The program a session runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    pub program: String,
}

/// What an Added program's Game session starts.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    pub home: PathBuf,
    /// The folder that holds what it starts.
    pub install: PathBuf,
    pub session_directory: PathBuf,
    pub helper: PathBuf,
    /// Its id.
    pub program: String,
    /// Its name, which the Linux engine shows in the menu bar, the Dock and
    /// Cmd-Tab.
    pub title: String,
    /// Set for a Windows program, which runs in Wine.
    pub prefix: Option<PathBuf>,
    /// What it starts, inside `install`, which it starts in: a Mac
    /// application's bundle, or a Windows program.
    pub executable: PathBuf,
    pub arguments: Vec<String>,
}

pub type Snapshot = Record<Added>;

impl supervisor::Provider for Added {
    type Account = String;
    type Store = Store;
    type Control = supervisor::NoControl;
    type Error = Error;
    const SUPERVISE: &'static str = "added-supervise";
    const CANCELLED: &'static [&'static str] = &["backend.added.cancelled"];

    fn valid(record: &Record<Self>) -> bool {
        record.account_id == PLAYER
            && record.store.program.parse::<Id>().is_ok()
            && record.socket.is_absolute()
    }

    fn cancelled(error: &Error) -> bool {
        matches!(error, Error::Cancelled)
    }

    fn same_game(a: &Store, b: &Store) -> bool {
        a == b
    }

    /// A supervisor that is gone left a program that may still run.
    fn orphaned(record: &mut Record<Self>, owned: bool) {
        if owned {
            record.reconnecting = true;
        }
        record.cloud.allowed_choices.clear();
    }
}

impl crate::sessions::Storefront for Added {
    /// Its id.
    type Game = String;
    const BEGINS: bool = false;
    const INVALID_SESSION: &'static str = "backend.added.invalidSession";
    const SESSION_FAILED: &'static str = "backend.added.session";
    /// An Added program needs no runtime but Voile, which a Windows one gets
    /// as any Windows build does.
    const RUNTIMES: &'static [Runtime] = &[];
    fn game(store: &Store) -> String {
        store.program.clone()
    }
}

impl Launchable for Added {
    type Configuration = Configuration;
    type Credential = NoCredential;

    fn build(configuration: &Configuration) -> Build<'_> {
        Build {
            home: &configuration.home,
            install: &configuration.install,
            session_directory: &configuration.session_directory,
            helper: &configuration.helper,
            platform: match configuration.prefix {
                Some(_) => Platform::Windows,
                None => Platform::Mac,
            },
            title: &configuration.title,
            prefix: configuration.prefix.as_deref(),
            game: crate::profile::Game::Added {
                id: &configuration.program,
            },
        }
    }

    fn store(configuration: &Configuration) -> Store {
        Store {
            program: configuration.program.clone(),
        }
    }

    /// The program is the player's, its paths plain and absolute, and what
    /// it starts inside the folder that holds it.
    fn check(configuration: &Configuration, account: &str) -> Result<(), Error> {
        let inside = |path: &Path| {
            supervisor::plain_absolute(path) && path.starts_with(&configuration.install)
        };
        if account != PLAYER
            || configuration.program.parse::<Id>().is_err()
            || !inside(&configuration.executable)
        {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    /// What its configuration says it starts, which needs nothing first.
    fn installed(configuration: &Configuration) -> Result<Installed, Error> {
        let text = |path: &Path| path.to_str().map(str::to_owned).ok_or(Error::Unsupported);
        Ok(Installed {
            target: LaunchTarget {
                executable: text(&configuration.executable)?,
                arguments: configuration.arguments.clone(),
                working_directory: text(&configuration.install)?,
                is_application_bundle: configuration.prefix.is_none(),
            },
            prerequisites: Vec::new(),
        })
    }
}

/// Signs an Added program's launch in for the player: it needs no
/// credential.
pub(super) struct Signing;

impl launch_shell::SignIn<Added> for Signing {
    fn credential(
        &self,
    ) -> crate::sessions::BoxFuture<'_, Result<(String, NoCredential), crate::sessions::Failure>>
    {
        Box::pin(async { Ok((PLAYER.to_owned(), NoCredential {})) })
    }
}

pub(crate) struct Launch {
    request: Request<Added>,
}

impl lifecycle::Launch for Launch {
    type P = Added;
    type Host = ();
    type Cloud = Box<dyn LaunchCloud<Error>>;

    fn wine(&self) -> Option<crate::wine::Config> {
        self.request.wine.clone()
    }

    fn open(input: &mut dyn Read) -> Result<(Opening<Added>, Self), Error> {
        let (opening, request) = Request::<Added>::open(input)?;
        Ok((opening, Self { request }))
    }

    async fn cloud(&mut self, _: &Arc<Session<Added>>) -> Result<Option<Self::Cloud>, Error> {
        Ok(None)
    }

    async fn target(
        &mut self,
        _: &Arc<Session<Added>>,
    ) -> Result<(Target, Option<Architecture>), Error> {
        let installed = Added::installed(&self.request.config)?;
        let started = self.request.target(&installed.target, None, None)?;
        Ok((started.target, Some(started.architecture)))
    }

    async fn prepare_host(
        &mut self,
        _: &Arc<Session<Added>>,
        target: &Target,
        _: Option<&Self::Cloud>,
    ) -> Result<Prepared<()>, Error> {
        Ok(self.request.prepared((), target))
    }

    fn running(&self, _: &Arc<()>, _: u32) -> supervisor::session::Publish {
        Box::new(|_| {})
    }

    fn stopped(&self, _: &(), _: Option<i32>) {}

    /// No storefront keeps an Added program's saves.
    fn terminal(record: &mut Snapshot) {
        record.cloud.allowed_choices.clear();
        record.cloud.phase = crate::cloud::Phase::Unsupported;
    }
}

/// The `obelisk-steam-host added-supervise` entry point.
///
/// # Errors
///
/// What the session failed with, as a localization key.
pub fn serve(
    input: impl Read,
    output: impl Write,
    inspect: lifecycle::Inspect,
) -> Result<(), Error> {
    lifecycle::serve::<Launch>(input, output, inspect)
}
