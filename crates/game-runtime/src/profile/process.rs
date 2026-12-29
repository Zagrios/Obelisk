//! Optional Wine process rules for one storefront launch.
//! Each child matches its own image independently of its parent's renderer.
use super::{Known, inside};
use crate::wine::Engine;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Bound the work on each Wine process startup, including launcher children.
const MAX_RULES: usize = 16;
const MAX_SWITCHES: usize = 8;
/// The v1 Wine reader reserves a leading backslash and a terminating NUL.
const MAX_SUFFIX: usize = 260 - 2;
/// One byte in Wine's 128-character switch buffer is reserved for NUL.
const MAX_SWITCH: usize = 128 - 1;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Processes {
    #[serde(default)]
    rules: Vec<Rule>,
    pub(crate) epic_parent: Option<PathBuf>,
    epic_updater: Option<String>,
    pub(crate) agility_sdk: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    path_suffix: String,
    graphics: Option<Backend>,
    #[serde(default)]
    arguments: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) enum Backend {
    WineD3D,
    Dxmt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rendering {
    PerProcess,
    Compatibility,
}

fn executable(path: &str) -> bool {
    path.len() <= MAX_SUFFIX
        && Path::new(path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        && path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/ .-_()".contains(&c))
        && inside(path)
}

fn installed_path(path: &Path) -> bool {
    path.to_str().is_some_and(executable)
}

fn suffix(path: &str) -> String {
    format!("\\{}", path.replace('/', "\\"))
}

impl Rule {
    fn allowed(&self) -> bool {
        executable(&self.path_suffix)
            && (self.graphics.is_some() || !self.arguments.is_empty())
            && self.arguments.len() <= MAX_SWITCHES
            && self.arguments.iter().all(|flag| {
                flag.starts_with('-')
                    && flag.len() <= MAX_SWITCH
                    && flag
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.=".contains(&c))
            })
    }

    fn row(&self, rendering: Rendering) -> String {
        let backend = match rendering {
            Rendering::PerProcess => self.graphics,
            Rendering::Compatibility => None,
        };
        Processes::row(&self.path_suffix, backend, &self.arguments.join(" "))
    }
}

impl Processes {
    /// Encode one rule for an image relative to its Windows drive or install folder.
    pub(crate) fn row(image: &str, backend: Option<Backend>, arguments: &str) -> String {
        let backend = match backend {
            Some(Backend::WineD3D) => "wined3d",
            Some(Backend::Dxmt) => "dxmt",
            None => "",
        };
        format!("{}\t{backend}\t{arguments}", suffix(image))
    }

    /// Resolve the rules once, before the launch settings go to the supervisor.
    /// Mach9 runs the Epic parent but lacks Wine's per-image overrides and
    /// Agility SDK loader. A profile requiring that loader stays disabled.
    pub(crate) fn for_engine(&self, engine: Engine) -> Option<Self> {
        match engine {
            Engine::Rosetta => Some(self.clone()),
            Engine::Arm64 if self.agility_sdk.is_none() => Some(Self {
                epic_parent: Some(self.epic_parent.clone()?),
                epic_updater: self.epic_updater.clone(),
                rules: Vec::new(),
                agility_sdk: None,
            }),
            Engine::Arm64 | Engine::Linux => None,
        }
    }

    /// An older runtime may ignore simple switches and renderer preferences.
    /// The Epic parent and the Agility SDK loader must both be supported if requested.
    pub(crate) fn requires_support(&self) -> bool {
        self.epic_parent.is_some() || self.agility_sdk.is_some()
    }

    pub(super) fn allowed_for(&self, game: &Known) -> bool {
        if game.path.is_some()
            || game.engine.unwrap_or_default() != Engine::Rosetta
            || self.rules.len() > MAX_RULES
            || self.rules.is_empty() && !self.requires_support()
        {
            return false;
        }
        if let Some(parent) = &self.epic_parent {
            if game.epic.is_none()
                || game.steam.is_some()
                || game.gog.is_some()
                || game.xbox.is_some()
                || !installed_path(parent)
            {
                return false;
            }
        } else if self.epic_updater.is_some() {
            return false;
        }
        let mut paths = HashSet::new();
        self.epic_updater
            .as_deref()
            .is_none_or(|path| path.contains('/') && executable(path))
            && self.agility_sdk.as_deref().is_none_or(installed_path)
            && self
                .rules
                .iter()
                .all(|rule| rule.allowed() && paths.insert(rule.path_suffix.to_ascii_lowercase()))
    }

    /// The path and arguments have already been checked for v1 separators.
    /// Wine uses the first matching row, including in compatibility mode.
    pub(crate) fn table(&self, rendering: Rendering) -> Option<String> {
        if self.rules.is_empty() {
            return None;
        }
        Some(
            self.rules
                .iter()
                .map(|rule| rule.row(rendering))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }

    pub(crate) fn epic_updater(&self) -> Option<String> {
        self.epic_updater.as_deref().map(suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatibility_keeps_the_switches_and_empties_only_the_backend_column() {
        let processes: Processes = serde_json::from_str(
            r#"{"rules":[
                {"path_suffix":"Vendor/Launcher.exe","graphics":"WineD3D"},
                {"path_suffix":"Game.exe","graphics":"Dxmt","arguments":["-a","-b"]},
                {"path_suffix":"Helper.exe","arguments":["--silent"]}
            ]}"#,
        )
        .expect("valid process rules");
        assert_eq!(
            processes.table(Rendering::PerProcess).as_deref(),
            Some(concat!(
                "\\Vendor\\Launcher.exe\twined3d\t\n",
                "\\Game.exe\tdxmt\t-a -b\n",
                "\\Helper.exe\t\t--silent"
            ))
        );
        assert_eq!(
            processes.table(Rendering::Compatibility).as_deref(),
            Some(concat!(
                "\\Vendor\\Launcher.exe\t\t\n",
                "\\Game.exe\t\t-a -b\n",
                "\\Helper.exe\t\t--silent"
            ))
        );
    }
}
