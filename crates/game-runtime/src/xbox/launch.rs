//! An Xbox launch: the installed build's program, in its Wine prefix, once
//! the Store granted its licence. The launch opens the build's sealed
//! programs into a folder of its own, which the game's Wine reads in their
//! place and which goes when the game exits, and answers the game's runtime
//! there for as long as the game runs.
use super::*;
use crate::launch_shell::{Launchable as _, Request, Shared};
use crate::supervisor::{
    Error as Core, Target,
    architecture::Architecture,
    session::{self as lifecycle, LaunchCloud, Opening, Prepared, Session},
};
use std::{
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::Arc,
};
use xbox_kit::play::Player;

/// The installation whose sealed programs voile-wine reads elsewhere.
const SEALED: &str = "WINE_OBELISK_SEALED";
/// The folder that holds those programs' plain bytes, each at its path in
/// the installation.
const UNSEALED: &str = "WINE_OBELISK_UNSEALED";
/// Where the game's runtime asks its host the player's tickets.
const SOCKET: &str = "WINE_OBELISK_XBOX_SOCKET";
/// How a launch's folder is named, in the Mac's temporary folder.
const FOLDER: &str = "obelisk-xbox-";
/// How long a launch's folder is left alone once made: far longer than a
/// launch takes to bind its host there.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(60);
/// Inside the launch's folder.
const PROGRAMS: &str = "unsealed";
const HOST: &str = "xbox.sock";
/// The Xbox runtime every game built with Microsoft's GDK loads, which
/// Voile's Wine has built in from the release that runs Xbox games on: that
/// release reads sealed programs too.
const RUNTIME: &str = "xgameruntime.dll";

/// The Xbox services a launch uses. Tests replace them.
#[allow(async_fn_in_trait)]
pub(crate) trait Services: Sized + Send + Sync + 'static {
    /// What answers the game's runtime, until it is dropped.
    type Host: Send + Sync + 'static;
    /// The player whose Microsoft tokens `record` holds: the launch's own,
    /// apart from the session Obelisk shows the library with.
    fn sign_in(record: &str) -> Result<Self>;
    /// Opens the sealed programs of the installation in `install` into
    /// `folder`, with the licence the Store grants now; it fails when the
    /// Store grants none.
    async fn unseal(&self, install: &Path, folder: &Path) -> Result<()>;
    /// Answers the game's runtime at `socket`.
    fn host(&self, socket: &Path) -> Result<Self::Host>;
    fn rosetta(helper: &Path) -> std::result::Result<bool, Core>;
}

impl Services for Player {
    type Host = xbox_kit::play::Host;

    fn sign_in(record: &str) -> Result<Self> {
        Ok(Player::of(record)?)
    }
    async fn unseal(&self, install: &Path, folder: &Path) -> Result<()> {
        Player::unseal(self, install, folder).await?;
        Ok(())
    }
    fn host(&self, socket: &Path) -> Result<Self::Host> {
        Ok(Player::host(self, socket)?)
    }
    fn rosetta(helper: &Path) -> std::result::Result<bool, Core> {
        crate::supervisor::architecture::rosetta_available(helper)
    }
}

pub(crate) struct Launch<S: Services = Player> {
    request: Request<Xbox>,
    player: Option<S>,
    /// What the launch shares with its game's Wine, from its target on.
    shared: Option<Host<S>>,
}

/// What a launch keeps until its game exits: the runtime's host, then the
/// folder that holds its socket and the opened programs. The host answers
/// from the moment the folder exists, which tells a folder in use from one
/// a killed launch left.
pub(crate) struct Host<S: Services> {
    _host: S::Host,
    folder: tempfile::TempDir,
}

impl<S: Services> Launch<S> {
    /// Fails on a Voile release that predates Xbox games, before any
    /// licence is asked: its Wine could not start one.
    fn check_runtime(&self) -> Result<()> {
        match &self.request.wine {
            Some(wine) if !wine.has_library(RUNTIME) => Err(Error::VoileOutdated),
            _ => Ok(()),
        }
    }
}

impl<S: Services> lifecycle::Launch for Launch<S> {
    type P = Xbox;
    type Host = Host<S>;
    type Cloud = Box<dyn LaunchCloud<Error>>;

    fn wine(&self) -> Option<crate::wine::Config> {
        self.request.wine.clone()
    }

    fn open(input: &mut dyn Read) -> Result<(Opening<Xbox>, Self)> {
        let (opening, request) = Request::<Xbox>::open(input)?;
        let launch = Self {
            request,
            player: None,
            shared: None,
        };
        Ok((opening, launch))
    }

    async fn authenticate(&mut self, _: &Arc<Session<Xbox>>) -> Result<()> {
        self.player = Some(S::sign_in(&self.request.credential.record)?);
        Ok(())
    }

    async fn cloud(&mut self, _: &Arc<Session<Xbox>>) -> Result<Option<Self::Cloud>> {
        Ok(None)
    }

    /// Asks the game's licence and opens its sealed programs: called again
    /// once Rosetta was installed, it asks and opens anew.
    async fn target(&mut self, _: &Arc<Session<Xbox>>) -> Result<(Target, Option<Architecture>)> {
        self.check_runtime()?;
        let player = self.player.as_ref().ok_or(Error::Session)?;
        let installed = Xbox::installed(&self.request.config)?;
        // The folder of this launch's earlier target goes first.
        self.shared = None;
        let temporary = std::env::temp_dir();
        sweep(&temporary);
        let folder = tempfile::Builder::new()
            .prefix(FOLDER)
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(&temporary)?;
        let shared = Host {
            _host: player.host(&folder.path().join(HOST))?,
            folder,
        };
        let folder = shared.folder.path();
        let programs = folder.join(PROGRAMS);
        crate::files::private_directory(&programs)?;
        let install = self.request.config.install.canonicalize()?;
        player.unseal(&install, &programs).await?;
        // The game is a Windows program once opened, or as it stands when
        // its package does not seal it.
        let program = Path::new(&installed.target.executable);
        let opened = program
            .strip_prefix(&install)
            .map(|relative| programs.join(relative))
            .ok()
            .filter(|opened| opened.is_file());
        if crate::pe::Program::open(opened.as_deref().unwrap_or(program)).is_none() {
            return Err(Error::Unsupported);
        }
        let started = self.request.target(
            &installed.target,
            None,
            Some(&Shared {
                folder,
                paths: &[(UNSEALED, Path::new(PROGRAMS)), (SOCKET, Path::new(HOST))],
                installation: &[SEALED],
            }),
        )?;
        self.shared = Some(shared);
        Ok((started.target, Some(started.architecture)))
    }

    async fn prepare_host(
        &mut self,
        _: &Arc<Session<Xbox>>,
        target: &Target,
        _: Option<&Self::Cloud>,
    ) -> Result<Prepared<Host<S>>> {
        let host = self.shared.take().ok_or(Error::Session)?;
        Ok(self.request.prepared(host, target))
    }

    fn running(&self, _: &Arc<Host<S>>, _: u32) -> crate::supervisor::session::Publish {
        Box::new(|_| {})
    }

    fn stopped(&self, _: &Host<S>, _: Option<i32>) {}

    /// No Cloud sync settles an Xbox game's saves.
    fn terminal(record: &mut Snapshot) {
        record.cloud.allowed_choices.clear();
        record.cloud.phase = crate::cloud::Phase::Unsupported;
    }

    fn rosetta(helper: &Path) -> std::result::Result<bool, Core> {
        S::rosetta(helper)
    }
}

/// Removes the folders earlier launches left in `temporary`: a launch whose
/// supervisor was killed never removed its own, which holds a game's opened
/// programs. A folder whose host still answers is a running game's, such as
/// another build of Obelisk's, and stays; so does one made within the last
/// minute, whose launch may not have bound its host yet.
fn sweep(temporary: &Path) {
    let Ok(entries) = std::fs::read_dir(temporary) else {
        return;
    };
    for entry in entries.filter_map(std::result::Result::ok) {
        let named = entry.file_name().to_string_lossy().starts_with(FOLDER)
            && entry.file_type().is_ok_and(|kind| kind.is_dir());
        let settled = || {
            entry
                .metadata()
                .and_then(|folder| folder.modified())
                .is_ok_and(|made| made.elapsed().is_ok_and(|age| age >= SETTLED))
        };
        let in_use = || std::os::unix::net::UnixStream::connect(entry.path().join(HOST)).is_ok();
        if named && settled() && !in_use() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The `obelisk-steam-host xbox-supervise` entry point.
pub fn serve(input: impl Read, output: impl Write, inspect: lifecycle::Inspect) -> Result<()> {
    lifecycle::serve::<Launch>(input, output, inspect)
}

#[cfg(test)]
pub(crate) mod tests;
