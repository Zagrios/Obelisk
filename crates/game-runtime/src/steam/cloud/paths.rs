use super::{
    Failure,
    store::{Context, directory},
};
use std::path::PathBuf;
use steam_kit::cloud::{
    AutoCloudPaths, CloudError, CloudFile, CloudMetadata, LocalCloudFile, SdkCloudPaths,
};

/// Rules under which Steam keeps no save of the game: no Auto-Cloud
/// `savefiles`, and no SDK storage a file fits in. Steam gives them for a game
/// whose Cloud is off, as The Sims 2 Legacy Collection's quota 0 and
/// maxnumfiles 0. Rules with a name given twice are not these: Obelisk cannot
/// tell what they keep.
pub(super) fn keeps_no_saves(metadata: &CloudMetadata) -> bool {
    unambiguous(metadata) && metadata.field("savefiles").is_none() && !sdk_quota(metadata)
}

/// Every name of the rules is given once, whatever its case.
fn unambiguous(metadata: &CloudMetadata) -> bool {
    let Some(entries) = metadata.entries() else {
        return false;
    };
    let mut keys = std::collections::BTreeSet::new();
    entries
        .iter()
        .all(|(key, _)| keys.insert(key.to_ascii_lowercase()))
}

/// SDK storage holds at least one file: its byte quota and file count are
/// both above zero.
fn sdk_quota(metadata: &CloudMetadata) -> bool {
    ["quota", "maxnumfiles"].into_iter().all(|key| {
        metadata
            .field(key)
            .and_then(CloudMetadata::text)
            .and_then(|value| value.parse::<u64>().ok())
            .is_some_and(|limit| limit > 0)
    })
}

/// Auto-Cloud can still apply when Steam explicitly gives the SDK no
/// storage. A malformed or ambiguous quota must not hide SDK saves.
pub(super) fn auto_only(metadata: &CloudMetadata) -> bool {
    metadata.field("savefiles").is_some()
        && unambiguous(metadata)
        && (metadata.field("quota").is_none()
            || ["quota", "maxnumfiles"]
                .into_iter()
                .any(|key| metadata.field(key).and_then(CloudMetadata::text) == Some("0")))
}

pub(super) enum Paths {
    Auto(AutoCloudPaths),
    Sdk(SdkCloudPaths),
    Mixed(AutoCloudPaths, SdkCloudPaths),
}
impl Paths {
    pub fn existing_file(&self, file: &CloudFile) -> Result<Option<PathBuf>, CloudError> {
        Ok(match self {
            Self::Auto(p) => p.existing_file(file)?,
            Self::Sdk(p) => p.existing_file(file)?,
            Self::Mixed(auto, sdk) => {
                if file.name.starts_with('%') {
                    auto.existing_file(file)?
                } else {
                    sdk.existing_file(file)?
                }
            }
        })
    }
    pub fn destination(&self, name: &str, platforms: u32) -> Result<Option<PathBuf>, CloudError> {
        Ok(match self {
            Self::Auto(p) => p.destination(name, platforms)?,
            Self::Sdk(p) => p.destination(name, platforms)?,
            Self::Mixed(auto, sdk) => {
                if name.starts_with('%') {
                    auto.destination(name, platforms)?
                } else {
                    sdk.destination(name, platforms)?
                }
            }
        })
    }
    pub fn local_files(&self, files: &[CloudFile]) -> Result<Vec<LocalCloudFile>, CloudError> {
        Ok(match self {
            Self::Auto(p) => p.local_files(files)?,
            Self::Sdk(p) => p.local_files(files)?,
            Self::Mixed(auto, sdk) => {
                let (autofiles, sdkfiles): (Vec<_>, Vec<_>) =
                    files.iter().cloned().partition(|f| f.name.starts_with('%'));
                let mut files = auto.local_files(&autofiles)?;
                files.extend(sdk.local_files(&sdkfiles)?);
                files
            }
        })
    }
}
impl Context {
    pub fn sdk_home(&self) -> Result<PathBuf, Failure> {
        directory(&self.config, self.account_id)?;
        let name = self
            .config
            .root
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(Failure::Storage)?;
        let home = self
            .config
            .root
            .with_file_name(format!("{name}-sdk"))
            .join(self.account_id.to_string())
            .join(self.config.app_id.to_string());
        crate::files::safe_storage_path(&home)?;
        Ok(home)
    }
    pub(super) fn has_sdk_storage(&self) -> bool {
        unambiguous(&self.metadata) && sdk_quota(&self.metadata)
    }
    pub fn sdk_paths(&self) -> Result<SdkCloudPaths, Failure> {
        if !self.has_sdk_storage() {
            return Err(Failure::Unsupported);
        }
        Ok(SdkCloudPaths::new(
            self.sdk_home()?.join(format!(
                "Library/Application Support/Steam/userdata/{}/{}",
                self.account_id as u32, self.config.app_id
            )),
            self.config.app_id,
            self.config.platform().mask(),
        )?)
    }
    pub fn prepare_sdk(&self) -> Result<Option<crate::steam::host::NativeStorage>, Failure> {
        // Auto-Cloud alone, or rules that keep no save at all, give the native
        // host no SDK storage to serve.
        if auto_only(&self.metadata) || keeps_no_saves(&self.metadata) {
            return Ok(None);
        }
        let paths = self.sdk_paths()?;
        // Reconciliation has finished and no native generation exists yet.
        // Bindings are authoritative here, including newly downloaded files.
        let files = self
            .bindings
            .iter()
            .filter(|(name, _)| !name.starts_with('%'))
            .map(|(name, file)| LocalCloudFile {
                name: name.clone(),
                path: file.path.clone(),
                platforms: file.platforms,
            })
            .collect::<Vec<_>>();
        paths.prepare_index(&files)?;
        Ok(Some(crate::steam::host::NativeStorage {
            home: self.sdk_home()?,
            account_id: self.account_id,
            app_id: self.config.app_id,
            platforms: self.config.platform().mask(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steam_kit::cloud::CloudMetadata;
    fn metadata() -> CloudMetadata {
        CloudMetadata::Object(vec![
            ("quota".into(), CloudMetadata::Value("1000000".into())),
            ("maxnumfiles".into(), CloudMetadata::Value("1000".into())),
        ])
    }
    #[test]
    fn sdk_storage_is_separate_for_each_account_and_app_and_outside_archives() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let mut config = super::super::Config {
            root: base.join("cloud"),
            home: base.join("home"),
            install: base.join("game"),
            app_id: 42,
            prefix: None,
        };
        let first = Context::new(&config, 0x011000010000002a, metadata());
        let paths = first.sdk_paths().unwrap();
        let path = paths.destination("slot.dat", 7).unwrap().unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"first account").unwrap();
        paths
            .prepare_index(&[LocalCloudFile {
                name: "slot.dat".into(),
                path: path.clone(),
                platforms: 7,
            }])
            .unwrap();
        assert_eq!(paths.local_files(&[]).unwrap().len(), 1);
        assert!(!path.starts_with(&config.root));
        let second = Context::new(&config, 0x011000010000002b, metadata());
        assert!(
            second
                .sdk_paths()
                .unwrap()
                .local_files(&[])
                .unwrap()
                .is_empty()
        );
        config.app_id = 43;
        let other_app = Context::new(&config, 0x011000010000002a, metadata());
        assert!(
            other_app
                .sdk_paths()
                .unwrap()
                .local_files(&[])
                .unwrap()
                .is_empty()
        );
        assert_eq!(std::fs::read(path).unwrap(), b"first account");
    }
    #[test]
    fn invalid_or_ambiguous_ufs_cannot_enable_sdk_storage() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let config = super::super::Config {
            root: base.join("cloud"),
            home: base.join("home"),
            install: base.join("game"),
            app_id: 42,
            prefix: None,
        };
        for metadata in [
            CloudMetadata::Object(vec![]),
            CloudMetadata::Value("invalid".into()),
            CloudMetadata::Object(vec![
                ("quota".into(), CloudMetadata::Value("1000".into())),
                ("quota".into(), CloudMetadata::Value("1000".into())),
            ]),
        ] {
            assert!(
                Context::new(&config, 0x011000010000002a, metadata)
                    .sdk_paths()
                    .is_err()
            );
        }
    }

    /// Steam's rules, each value as text, under a fresh archive.
    fn context(fields: &[(&str, &str)], temp: &tempfile::TempDir) -> Context {
        let base = temp.path().canonicalize().unwrap();
        let config = super::super::Config {
            root: base.join("cloud"),
            home: base.join("home"),
            install: base.join("game"),
            app_id: 42,
            prefix: None,
        };
        let metadata = CloudMetadata::Object(
            fields
                .iter()
                .map(|(key, value)| ((*key).into(), CloudMetadata::Value((*value).into())))
                .collect(),
        );
        Context::new(&config, 0x011000010000002a, metadata)
    }

    /// `context`'s rules with an Auto-Cloud rule added.
    fn with_savefiles(mut context: Context) -> Context {
        let rule = CloudMetadata::Object(
            [("root", "GameInstall"), ("path", ""), ("pattern", "*.sav")]
                .into_iter()
                .map(|(key, value)| (key.into(), CloudMetadata::Value(value.into())))
                .collect(),
        );
        if let CloudMetadata::Object(fields) = &mut context.metadata {
            fields.push((
                "savefiles".into(),
                CloudMetadata::Object(vec![("0".into(), rule)]),
            ));
        }
        context
    }

    #[test]
    fn rules_without_savefiles_or_a_quota_a_file_fits_in_keep_no_saves() {
        let temp = tempfile::tempdir().unwrap();
        for fields in [
            // The Sims 2 Legacy Collection and GTA V Legacy.
            &[("quota", "0"), ("maxnumfiles", "0")][..],
            &[("quota", "1000000"), ("maxnumfiles", "0")],
            &[("quota", "1000000")],
            &[("maxnumfiles", "1000")],
            &[("quota", "unlimited"), ("maxnumfiles", "1000")],
            &[],
        ] {
            let context = context(fields, &temp);
            assert!(keeps_no_saves(&context.metadata), "{fields:?}");
            assert!(context.prepare_sdk().unwrap().is_none(), "{fields:?}");
        }
    }

    #[test]
    fn rules_with_savefiles_sdk_storage_or_an_ambiguous_name_are_not_cloud_turned_off() {
        let temp = tempfile::tempdir().unwrap();
        let sdk = context(&[("quota", "1000000"), ("maxnumfiles", "1000")], &temp);
        assert!(!keeps_no_saves(&sdk.metadata));
        assert!(sdk.prepare_sdk().unwrap().is_some());
        // Auto-Cloud rules stay followed whatever the SDK quota says.
        for fields in [&[("quota", "0"), ("maxnumfiles", "0")][..], &[]] {
            assert!(!keeps_no_saves(
                &with_savefiles(context(fields, &temp)).metadata
            ));
        }
        let ambiguous = context(&[("quota", "0"), ("QUOTA", "0")], &temp);
        assert!(!keeps_no_saves(&ambiguous.metadata));
        assert!(ambiguous.prepare_sdk().is_err());
        assert!(!keeps_no_saves(&CloudMetadata::Value("invalid".into())));
    }
}
