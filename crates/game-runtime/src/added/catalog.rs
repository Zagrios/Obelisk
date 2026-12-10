//! The catalog of the Added programs: one file in Obelisk's library, beside
//! each program's folder of artwork.
use super::Error;
use serde::{Deserialize, Serialize};
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    str::FromStr,
};

/// The catalog's file, in the Added programs' folder.
const FILE: &str = "programs.json";
/// The catalog's format: it changes only when an older Obelisk would read it
/// wrong.
const FORMAT: u32 = 1;

/// One Added program's id: a UUID, which names its Wine prefix, its Launch
/// settings and its folder of artwork.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Id(String);

impl Id {
    /// A new id, for a program being added.
    pub(super) fn new() -> Self {
        Self(uuid::Uuid::new_v4().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name its Wine prefix and its Launch settings go by: apart from
    /// any storefront's installation, whose names start with its
    /// storefront's.
    pub(super) fn install_name(&self) -> String {
        format!("added-{}", self.0)
    }
}

impl FromStr for Id {
    type Err = Error;

    /// The id `text` spells, which must be a UUID: it names folders.
    fn from_str(text: &str) -> Result<Self, Error> {
        uuid::Uuid::parse_str(text)
            .map(|id| Self(id.to_string()))
            .map_err(|_| Error::Missing)
    }
}

impl TryFrom<String> for Id {
    type Error = Error;

    fn try_from(text: String) -> Result<Self, Error> {
        text.parse()
    }
}

impl From<Id> for String {
    fn from(id: Id) -> Self {
        id.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// One Added program, as the catalog keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub id: Id,
    /// Its name, as the player gave it.
    pub title: String,
    pub start: Start,
    /// When it was added, in seconds since the Unix epoch.
    pub added_at: u64,
    /// When its game last started from Obelisk, in seconds since the Unix
    /// epoch.
    #[serde(default)]
    pub last_played: Option<u64>,
    /// How long it ran from Obelisk, in seconds.
    #[serde(default)]
    pub playtime: u64,
    /// The files of its folder that show it: the icon its program holds, and
    /// the cover and the wide artwork its player chose.
    #[serde(default)]
    pub artwork: Artwork,
}

/// What starts an Added program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Start {
    /// A Mac application, which runs natively.
    Mac { bundle: PathBuf },
    /// A Windows program on the Mac's disk, which runs in its own Wine
    /// prefix, on the engine its Launch settings name.
    Windows { program: PathBuf },
    /// A Windows program its installer put in its Rosetta prefix, at
    /// `program` inside that prefix, started with the arguments its shortcut
    /// gives. It runs in Rosetta's Wine, where its prefix is.
    Installed {
        program: PathBuf,
        #[serde(default)]
        arguments: Vec<String>,
    },
    /// An installer the player picked, which has yet to install the program,
    /// in Rosetta's Wine. Each run of it ends with the programs its shortcuts
    /// start in `found`, which the player picks the program among.
    Installer {
        installer: PathBuf,
        #[serde(default)]
        found: Vec<Shortcut>,
    },
}

impl Start {
    /// The engine it runs on whatever its Launch settings say: Rosetta's
    /// Wine for an installer and the program it installed, which live in
    /// that engine's prefix. None for a Mac application, which runs in no
    /// Wine, and for a program the engine its Launch settings name runs.
    pub fn engine(&self) -> Option<crate::wine::Engine> {
        match self {
            Self::Installed { .. } | Self::Installer { .. } => Some(crate::wine::Engine::Rosetta),
            Self::Mac { .. } | Self::Windows { .. } => None,
        }
    }

    /// Whether it runs in Wine.
    pub fn runs_in_wine(&self) -> bool {
        !matches!(self, Self::Mac { .. })
    }
}

/// A program a shortcut an installer left starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcut {
    /// The shortcut's name, as the Start menu shows it.
    pub name: String,
    /// The program, inside the prefix.
    pub program: PathBuf,
    #[serde(default)]
    pub arguments: Vec<String>,
}

/// The files of a program's folder that show it, by their names there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Artwork {
    /// The icon a Windows program holds, as an icon file.
    pub icon: Option<String>,
    /// The cover the player chose, as tall as a box.
    pub cover: Option<String>,
    /// The wide artwork the player chose, which its page and the library's
    /// hero show.
    pub hero: Option<String>,
}

/// The artwork a player chooses for a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Cover,
    Hero,
}

impl Chosen {
    fn name(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Hero => "hero",
        }
    }
}

impl Program {
    /// The folder of its artwork, among the Added programs' `added`.
    pub fn folder(&self, added: &Path) -> PathBuf {
        folder(added, &self.id)
    }

    /// Where its `file` of artwork is, among the Added programs' `added`.
    pub fn artwork_path(&self, added: &Path, file: Option<&str>) -> Option<PathBuf> {
        file.map(|file| self.folder(added).join(file))
    }
}

/// The folder of the artwork of program `id`, among the Added programs'
/// `added`.
pub(super) fn folder(added: &Path, id: &Id) -> PathBuf {
    added.join(id.as_str())
}

/// What the catalog's file holds.
#[derive(Serialize, Deserialize)]
struct File {
    format: u32,
    programs: Vec<Program>,
}

/// The Added programs the catalog in `added` keeps, none when it has none
/// yet. A file that cannot be read, or of a newer format, is an error: it is
/// never written over.
pub(super) fn load(added: &Path) -> io::Result<Vec<Program>> {
    let bytes = match fs::read(added.join(FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read?,
    };
    let file: File = serde_json::from_slice(&bytes)?;
    if file.format != FORMAT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file.programs)
}

/// Keeps `programs` as the catalog in `added`.
pub(super) fn save(added: &Path, programs: &[Program]) -> io::Result<()> {
    fs::create_dir_all(added)?;
    let file = File {
        format: FORMAT,
        programs: programs.to_vec(),
    };
    obelisk_core::write_atomic(&added.join(FILE), &serde_json::to_vec_pretty(&file)?)
}

/// Keeps `bytes` as the icon of program `id`, among the Added programs'
/// `added`, and returns its new file's name. Each icon takes a new name, as
/// each chosen artwork does.
pub(super) fn keep_icon(added: &Path, id: &Id, bytes: &[u8]) -> io::Result<String> {
    let folder = folder(added, id);
    fs::create_dir_all(&folder)?;
    let name = format!("icon-{}.ico", uuid::Uuid::new_v4().simple());
    obelisk_core::write_atomic(&folder.join(&name), bytes)?;
    Ok(name)
}

/// The largest image a player may choose as artwork.
const ARTWORK_SIZE: u64 = 32 * 1024 * 1024;

/// Copies `image` into the folder of program `id`, among the Added programs'
/// `added`, as its `chosen` artwork, and returns its new file's name. Each
/// copy takes a new name, so what showed the last one shows the new one.
pub(super) fn keep_artwork(
    added: &Path,
    id: &Id,
    chosen: Chosen,
    image: &Path,
) -> Result<String, Error> {
    if fs::metadata(image)?.len() > ARTWORK_SIZE {
        return Err(Error::NotAnImage);
    }
    let extension = image
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| {
            ["png", "jpg", "jpeg", "heic", "webp", "gif", "tiff", "bmp"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
        .ok_or(Error::NotAnImage)?
        .to_ascii_lowercase();
    let folder = folder(added, id);
    fs::create_dir_all(&folder)?;
    let name = format!(
        "{}-{}.{extension}",
        chosen.name(),
        uuid::Uuid::new_v4().simple()
    );
    fs::copy(image, folder.join(&name))?;
    Ok(name)
}

/// Deletes the artwork file `name` of program `id`, if it is there.
pub(super) fn forget_artwork(added: &Path, id: &Id, name: &str) -> io::Result<()> {
    match fs::remove_file(folder(added, id).join(name)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes the folder of program `id`, among the Added programs' `added`. A
/// link in its place is never followed.
pub(super) fn remove_folder(added: &Path, id: &Id) -> io::Result<()> {
    let folder = folder(added, id);
    match fs::symlink_metadata(&folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(folder),
        Ok(_) => fs::remove_file(folder),
    }
}
