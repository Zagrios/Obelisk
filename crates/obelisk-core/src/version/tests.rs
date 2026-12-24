use super::*;

fn pinned(id: &str, name: &str) -> Version {
    Version {
        branch: None,
        build: Some(PastBuild {
            id: id.into(),
            name: name.into(),
        }),
    }
}

#[test]
fn the_current_version_keeps_the_folders_and_ids_installations_had() {
    let current = Version::current();
    assert!(current.is_current());
    assert_eq!(current.key(), None);
    assert_eq!(current.folder_suffix(), "");
    assert_eq!(current.label(), None);
}

#[test]
fn a_branch_is_named_by_itself_and_follows_its_builds() {
    let beta = Version::branch("previousversionrollback");
    assert!(!beta.is_current() && !beta.is_pinned());
    assert_eq!(beta.key().as_deref(), Some("previousversionrollback"));
    assert_eq!(beta.folder_suffix(), "-previousversionrollback");
    assert_eq!(beta.label(), Some("previousversionrollback"));
}

#[test]
fn a_past_build_is_named_by_its_id_and_read_by_its_name() {
    let build = pinned("58989493373906337", "2.31a");
    assert!(build.is_pinned());
    assert_eq!(build.key().as_deref(), Some("build-58989493373906337"));
    assert_eq!(build.label(), Some("2.31a"));
    assert_eq!(pinned("3161", "").label(), Some("3161"));
}

#[test]
fn a_past_build_of_a_branch_is_named_by_its_build() {
    let build = Version {
        branch: Some("Next-gen".into()),
        build: Some(PastBuild {
            id: "57606063263997132".into(),
            name: "4.04b".into(),
        }),
    };
    assert_eq!(build.key().as_deref(), Some("build-57606063263997132"));
}

#[test]
fn a_name_no_folder_may_hold_is_kept_apart_by_its_hash() {
    let spaced = Version::branch("next gen/test").key().unwrap();
    let underscored = Version::branch("next_gen_test").key().unwrap();
    assert!(spaced.starts_with("next_gen_test-"), "{spaced}");
    assert_ne!(spaced, underscored);
    assert!(
        spaced
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    );
    let hidden = Version::branch(".hidden").key().unwrap();
    assert!(!hidden.starts_with('.'), "{hidden}");
    let long = Version::branch("x".repeat(200)).key().unwrap();
    assert!(long.len() <= MAX_KEY, "{long}");
    assert_eq!(long, Version::branch("x".repeat(200)).key().unwrap());
}

#[test]
fn a_record_without_a_version_reads_as_the_current_one() {
    #[derive(Deserialize, Serialize)]
    struct Record {
        #[serde(default, skip_serializing_if = "Version::is_current")]
        version: Version,
    }
    let read: Record = serde_json::from_str("{}").unwrap();
    assert!(read.version.is_current());
    assert_eq!(serde_json::to_string(&read).unwrap(), "{}");
    let beta = Record {
        version: Version::branch("beta"),
    };
    assert_eq!(
        serde_json::to_string(&beta).unwrap(),
        r#"{"version":{"branch":"beta"}}"#
    );
}
