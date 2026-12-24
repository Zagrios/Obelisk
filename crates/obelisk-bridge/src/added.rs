//! The Added programs, which the app's Other section lists: what each one
//! starts, its artwork as files, and the actions on it.
use crate::{
    LaunchChoices, LaunchSettings, ObeliskLocations,
    game_session::{self, GameSessionError, StorefrontSessions, Storefronts},
};
use game_runtime::{
    Locations, added,
    sessions::{Failure, Storefront},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// What an Added program starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AddedProgramKind {
    /// A Mac application, which runs natively.
    Mac,
    /// A Windows program on the Mac's disk, on the engine its Launch
    /// settings name.
    Windows,
    /// A Windows program its installer put in its prefix, which runs in
    /// Rosetta's Wine.
    Installed,
    /// An installer that has yet to install the program, in Rosetta's Wine.
    Installer,
}

/// A program a shortcut its installer left starts, which the player may
/// pick as the program.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AddedShortcut {
    pub name: String,
    /// Where the program is on the Mac's disk.
    pub program: String,
    pub arguments: Vec<String>,
}

/// One Added program. Its artwork is the files the app shows as they are.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AddedProgram {
    pub id: String,
    pub title: String,
    pub kind: AddedProgramKind,
    /// Where what it starts is on the Mac's disk.
    pub path: String,
    /// The programs its installer's last run left shortcuts to.
    pub found: Vec<AddedShortcut>,
    /// In seconds since the Unix epoch.
    pub added_at: u64,
    pub last_played: Option<u64>,
    /// How long it ran from Obelisk, in seconds.
    pub playtime: u64,
    /// The icon its Windows program holds, as an icon file.
    pub icon: Option<String>,
    pub cover: Option<String>,
    pub hero: Option<String>,
}

/// A launch's failure, shown on its program until its next launch.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AddedReport {
    pub program_id: String,
    /// A localization key.
    pub error: String,
    /// Greater for each failure than for the last, so two alike tell apart.
    pub number: u64,
}

/// Everything the Added programs present. `revision` grows with every
/// change.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AddedProgramsState {
    pub revision: u64,
    pub programs: Vec<AddedProgram>,
    /// The program whose launch prepares, until its game runs.
    pub launching: Option<String>,
    pub report: Option<AddedReport>,
    /// The catalog could not be read, and nothing changes until it can.
    pub unreadable: bool,
}

/// What a file the player picked is, before it is added.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AddedPick {
    /// Its name as its file tells it.
    pub title: String,
    pub form: AddedForm,
}

/// What kind of file the player picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AddedForm {
    /// A Mac application.
    Application,
    /// A Windows program, the game itself or its installer: `installer`
    /// when its name calls it a setup or an installer.
    Program { installer: bool },
    /// A Windows Installer package, an .msi file, which only installs.
    Package,
}

impl From<added::Form> for AddedForm {
    fn from(form: added::Form) -> Self {
        match form {
            added::Form::Application => Self::Application,
            added::Form::Program { installer } => Self::Program { installer },
            added::Form::Package => Self::Package,
        }
    }
}

/// What the player adds a Windows program as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AddedRole {
    Program,
    Installer,
}

impl From<AddedRole> for added::Role {
    fn from(role: AddedRole) -> Self {
        match role {
            AddedRole::Program => Self::Program,
            AddedRole::Installer => Self::Installer,
        }
    }
}

/// The artwork a player chooses for a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AddedArtwork {
    /// As tall as a box.
    Cover,
    /// Wide, behind its page's title.
    Hero,
}

impl From<AddedArtwork> for added::Chosen {
    fn from(artwork: AddedArtwork) -> Self {
        match artwork {
            AddedArtwork::Cover => Self::Cover,
            AddedArtwork::Hero => Self::Hero,
        }
    }
}

/// The Added programs, for the whole life of Obelisk.
#[derive(uniffi::Object)]
pub struct AddedPrograms {
    programs: added::Programs,
}

#[uniffi::export(async_runtime = "tokio")]
impl AddedPrograms {
    /// The Added programs whose catalog `locations` names, whose Game
    /// sessions `sessions`, the Added programs' own, hold.
    ///
    /// # Errors
    ///
    /// `sessions` are another storefront's.
    #[uniffi::constructor]
    pub fn new(
        sessions: Arc<StorefrontSessions>,
        locations: ObeliskLocations,
    ) -> Result<Arc<Self>, GameSessionError> {
        let Storefronts::Added(sessions) = &*sessions.sessions else {
            return Err(GameSessionError::new(added::Error::Session));
        };
        let locations = Locations::from(&locations);
        Ok(Arc::new(Self {
            programs: added::Programs::open(&locations, sessions.clone()),
        }))
    }

    pub fn state(&self) -> AddedProgramsState {
        self.presented(self.programs.state())
    }

    /// Waits for a revision newer than `after`, or returns at once.
    pub async fn changed(&self, after: u64) -> AddedProgramsState {
        let state = self.programs.changed(after).await;
        self.presented(state)
    }

    /// What the file at `path` is, as Obelisk would add it.
    pub async fn pick(&self, path: String) -> Result<AddedPick, GameSessionError> {
        let pick = blocking(move || added::pick(Path::new(&path))).await?;
        Ok(AddedPick {
            title: pick.title,
            form: pick.form.into(),
        })
    }

    /// Adds what the player picked at `path`, named `title`, else as its
    /// file names it. Returns its id.
    pub async fn add(
        &self,
        path: String,
        title: String,
        role: AddedRole,
    ) -> Result<String, GameSessionError> {
        let programs = self.programs.clone();
        let id = blocking(move || programs.add(Path::new(&path), &title, role.into())).await?;
        Ok(id.to_string())
    }

    pub async fn rename(&self, id: String, title: String) -> Result<(), GameSessionError> {
        let programs = self.programs.clone();
        blocking(move || programs.rename(&id.parse()?, &title)).await
    }

    /// Shows program `id` with a copy of the image at `image` as its
    /// `artwork`, or without one when None.
    pub async fn set_artwork(
        &self,
        id: String,
        artwork: AddedArtwork,
        image: Option<String>,
    ) -> Result<(), GameSessionError> {
        let programs = self.programs.clone();
        blocking(move || {
            let image = image.as_deref().map(Path::new);
            programs.set_artwork(&id.parse()?, artwork.into(), image)
        })
        .await
    }

    /// Makes the Windows program at `program` what program `id` starts,
    /// with `arguments`.
    pub async fn choose(
        &self,
        id: String,
        program: String,
        arguments: Vec<String>,
    ) -> Result<(), GameSessionError> {
        let programs = self.programs.clone();
        blocking(move || programs.choose(&id.parse()?, Path::new(&program), arguments)).await
    }

    /// The C: drive of program `id`'s Rosetta prefix, where its installer
    /// put its programs.
    pub fn drive(&self, id: String) -> Option<String> {
        let id = id.parse().ok()?;
        self.programs.drive(&id).ok().map(text)
    }

    /// Launches program `id`, or runs the installer that installs it.
    pub fn launch(&self, id: String) {
        if let Ok(id) = id.parse() {
            self.programs.launch(&id);
        }
    }

    /// Stops program `id`'s launch still preparing.
    pub fn cancel(&self, id: String) {
        if let Ok(id) = id.parse() {
            self.programs.cancel(&id);
        }
    }

    /// Forgets program `id`, with what Obelisk made for it.
    pub async fn remove(&self, id: String) -> Result<(), GameSessionError> {
        let id = id.parse().map_err(GameSessionError::new)?;
        self.programs
            .remove(&id)
            .await
            .map_err(GameSessionError::new)
    }

    /// The Launch settings of program `id`; None for a Mac application.
    pub async fn launch_settings(
        &self,
        id: String,
    ) -> Result<Option<LaunchSettings>, GameSessionError> {
        let programs = self.programs.clone();
        let view = blocking(move || programs.launch_settings(&id.parse()?)).await?;
        Ok(view.map(Into::into))
    }

    /// Keeps `choices` as the player's Launch settings of program `id`, and
    /// returns them as its next launch applies them.
    pub async fn set_launch_settings(
        &self,
        id: String,
        choices: LaunchChoices,
    ) -> Result<Option<LaunchSettings>, GameSessionError> {
        let programs = self.programs.clone();
        let view =
            blocking(move || programs.choose_launch_settings(&id.parse()?, choices.into())).await?;
        Ok(view.map(Into::into))
    }
}

impl AddedPrograms {
    fn presented(&self, state: added::State) -> AddedProgramsState {
        AddedProgramsState {
            revision: state.revision,
            programs: state
                .programs
                .into_iter()
                .map(|program| self.program(program))
                .collect(),
            launching: state.launching.map(String::from),
            report: state.report.map(|report| AddedReport {
                program_id: report.program.to_string(),
                error: report.error,
                number: report.number,
            }),
            unreadable: state.unreadable,
        }
    }

    fn program(&self, program: added::Program) -> AddedProgram {
        let prefix = self.programs.prefix(&program.id).ok();
        let in_prefix = |inside: &Path| prefix.as_ref().map(|prefix| prefix.join(inside));
        let (kind, path, found) = match &program.start {
            added::Start::Mac { bundle } => (AddedProgramKind::Mac, Some(bundle.clone()), &[][..]),
            added::Start::Windows { program } => {
                (AddedProgramKind::Windows, Some(program.clone()), &[][..])
            }
            added::Start::Installed { program, .. } => {
                (AddedProgramKind::Installed, in_prefix(program), &[][..])
            }
            added::Start::Installer { installer, found } => (
                AddedProgramKind::Installer,
                Some(installer.clone()),
                found.as_slice(),
            ),
        };
        let found = found
            .iter()
            .filter_map(|shortcut| {
                Some(AddedShortcut {
                    name: shortcut.name.clone(),
                    program: text(in_prefix(&shortcut.program)?),
                    arguments: shortcut.arguments.clone(),
                })
            })
            .collect();
        let folder = self.programs.folder();
        let artwork =
            |file: &Option<String>| program.artwork_path(folder, file.as_deref()).map(text);
        AddedProgram {
            id: program.id.to_string(),
            title: program.title.clone(),
            kind,
            path: path.map(text).unwrap_or_default(),
            found,
            added_at: program.added_at,
            last_played: program.last_played,
            playtime: program.playtime,
            icon: artwork(&program.artwork.icon),
            cover: artwork(&program.artwork.cover),
            hero: artwork(&program.artwork.hero),
        }
    }
}

fn text(path: PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

/// Runs `work` off the async runtime: it reads and writes files.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, added::Error> + Send + 'static,
) -> Result<T, GameSessionError> {
    let failed = <added::Added as Storefront>::SESSION_FAILED;
    game_session::blocking(failed, move || {
        work().map_err(|error| Failure::Failed(error.to_string()))
    })
    .await
}
