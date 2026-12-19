//! Legacy Workshop URL, hash and filename validation.
use super::*;

#[test]
fn legacy_url_is_upgraded_validated_and_names_the_handle_and_sha1() {
    let bytes = b"legacy bytes";
    let details = legacy_details(FILE, APP, bytes);
    let legacy = LegacyFile::parse(&details, FILE).unwrap();
    assert_eq!(legacy.url.scheme(), "https");
    assert_eq!(legacy.url.host_str(), Some("cdn.steamusercontent.com"));
    assert_eq!(legacy.handle, LEGACY_HANDLE);
    assert_eq!(legacy.file_size, bytes.len() as u64);
    assert_eq!(legacy.name, "cool map.vpk");
    let expected = Sha1::digest(bytes);
    assert_eq!(legacy.sha1, expected.as_slice());
    let content = ItemContent::of(&details, FILE);
    assert_eq!(content, ItemContent::Legacy(legacy.clone()));
    assert_eq!(
        content.revision(&details),
        format!(
            "legacy:{LEGACY_HANDLE}:{}",
            obelisk_core::install::hex(&expected)
        )
    );
    let item = item_from_details(&details, APP, FILE, true).unwrap();
    assert_eq!(item.revision, content.revision(&details));
    assert_eq!(item.title, "Legacy Mod");
    assert_eq!(item.description, "Legacy short");
    assert_eq!(item.size, bytes.len() as u64);
    assert!(item.subscribed);

    // A plain Steam HTTP URL is fetched over HTTPS, never plaintext.
    let mut http = details.clone();
    http.file_url = Some(http.file_url.unwrap().replace("https://", "http://"));
    let legacy = LegacyFile::parse(&http, FILE).unwrap();
    assert_eq!(legacy.url.scheme(), "https");

    // Another Steam user-content host and no trailing slash are accepted.
    let mut other = details.clone();
    other.file_url = Some(format!(
        "https://images.steamusercontent.com/ugc/{LEGACY_HANDLE}/{}",
        legacy_sha(bytes)
    ));
    assert!(LegacyFile::parse(&other, FILE).is_ok());
    let old = details.clone();
    let mut old_host = old;
    old_host.file_url = Some(format!(
        "https://steamusercontent-a.akamaihd.net/ugc/{LEGACY_HANDLE}/{}/",
        legacy_sha(bytes)
    ));
    assert!(LegacyFile::parse(&old_host, FILE).is_ok());
}

#[test]
fn legacy_url_rejects_wrong_hosts_ports_queries_hashes_sizes_and_handle_mismatches() {
    let bytes = b"legacy bytes";
    let details = legacy_details(FILE, APP, bytes);
    let sha = legacy_sha(bytes);
    for url in [
        format!("http://example.com/ugc/{LEGACY_HANDLE}/{sha}/"),
        format!("ftp://cdn.steamusercontent.com/ugc/{LEGACY_HANDLE}/{sha}/"),
        format!("https://evilsteamusercontent.com/ugc/{LEGACY_HANDLE}/{sha}/"),
        format!("https://cdn.steamusercontent.com:8443/ugc/{LEGACY_HANDLE}/{sha}/"),
        format!("https://user@cdn.steamusercontent.com/ugc/{LEGACY_HANDLE}/{sha}/"),
        format!("https://cdn.steamusercontent.com/ugc/{LEGACY_HANDLE}/{sha}/?x=1"),
        format!("https://cdn.steamusercontent.com/ugc/{LEGACY_HANDLE}/{sha}/#x"),
        format!("https://cdn.steamusercontent.com/ugc/{LEGACY_HANDLE}/notahash/"),
        format!("https://cdn.steamusercontent.com/ugc/x/{sha}/"),
        format!("https://cdn.steamusercontent.com/other/{LEGACY_HANDLE}/{sha}/"),
        format!("https://cdn.steamusercontent.com/ugc/{LEGACY_HANDLE}/{sha}/extra/"),
        format!(
            "https://cdn.steamusercontent.com/ugc/{LEGACY_HANDLE}/{sha}/{}",
            "a".repeat(2048)
        ),
    ] {
        let mut bad = details.clone();
        bad.file_url = Some(url.clone());
        assert!(LegacyFile::parse(&bad, FILE).is_err(), "{url}");
        assert!(matches!(
            ItemContent::of(&bad, FILE),
            ItemContent::InvalidLegacy
        ));
    }
    let mut mismatch = details.clone();
    mismatch.hcontent_file = Some(LEGACY_HANDLE + 1);
    assert!(LegacyFile::parse(&mismatch, FILE).is_err());
    let mut zero = details.clone();
    zero.file_size = Some(0);
    assert!(LegacyFile::parse(&zero, FILE).is_err());
    let mut no_size = details.clone();
    no_size.file_size = None;
    assert!(LegacyFile::parse(&no_size, FILE).is_err());
    let mut no_url = details.clone();
    no_url.file_url = None;
    assert_eq!(
        item_from_details(&no_url, APP, FILE, false)
            .unwrap()
            .revision,
        format!("ugc:{LEGACY_HANDLE}"),
        "without a file_url, hcontent_file is a UGC manifest"
    );
    let mut missing = details;
    missing.file_url = Some(String::new());
    missing.hcontent_file = None;
    assert_eq!(ItemContent::of(&missing, FILE), ItemContent::Missing);
    assert!(
        item_from_details(&missing, APP, FILE, false)
            .unwrap()
            .revision
            .starts_with("item:")
    );
}

#[test]
fn item_details_check_result_identity_app_and_descriptions() {
    let bytes = b"legacy bytes";
    let details = legacy_details(FILE, APP, bytes);
    let missing = wire::PublishedFileDetails {
        result: Some(9),
        publishedfileid: Some(FILE),
        ..Default::default()
    };
    assert!(matches!(
        item_from_details(&missing, APP, FILE, false),
        Err(WorkshopError::NotFound(id)) if id == FILE
    ));
    let unavailable = wire::PublishedFileDetails {
        result: Some(15),
        publishedfileid: Some(FILE),
        ..Default::default()
    };
    assert!(matches!(
        item_from_details(&unavailable, APP, FILE, false),
        Err(WorkshopError::Unavailable(id, 15)) if id == FILE
    ));
    let wrong_id = wire::PublishedFileDetails {
        publishedfileid: Some(FILE + 1),
        ..ugc_details(FILE + 1, APP, "Mod", MANIFEST)
    };
    assert!(matches!(
        item_from_details(&wrong_id, APP, FILE, false),
        Err(WorkshopError::InvalidResponse)
    ));
    let wrong_app = ugc_details(FILE, OTHER_APP, "Mod", MANIFEST);
    assert!(matches!(
        item_from_details(&wrong_app, APP, FILE, false),
        Err(WorkshopError::AppMismatch(id, app)) if id == FILE && app == APP
    ));
    assert!(matches!(
        listed_item(&wrong_app, APP),
        Err(WorkshopError::AppMismatch(_, _))
    ));
    assert!(listed_item(&missing, APP).unwrap().is_none());
    let no_id = wire::PublishedFileDetails {
        result: Some(1),
        consumer_appid: Some(APP),
        ..Default::default()
    };
    assert!(matches!(
        listed_item(&no_id, APP),
        Err(WorkshopError::InvalidResponse)
    ));

    // Short description is preferred when present, else the full description.
    let mut description = details.clone();
    description.short_description = Some(String::new());
    description.file_description = Some("Full description".into());
    let item = item_from_details(&description, APP, FILE, false).unwrap();
    assert_eq!(item.description, "Full description");
}

#[test]
fn legacy_file_names_never_escape_the_staging_folder() {
    for (raw, expected) in [
        ("addons/workshop/cool map.vpk", "cool map.vpk".to_owned()),
        ("addons\\workshop\\cool.vpk", "cool.vpk".to_owned()),
        ("../../evil.vpk", "evil.vpk".to_owned()),
        ("..", format!("{FILE}_legacy.bin")),
        (".", format!("{FILE}_legacy.bin")),
        ("dir/", format!("{FILE}_legacy.bin")),
        (".obelisk-content", format!("{FILE}_legacy.bin")),
        ("bad:name.vpk", format!("{FILE}_legacy.bin")),
        ("a\0b", format!("{FILE}_legacy.bin")),
        ("", format!("{FILE}_legacy.bin")),
    ] {
        let name = legacy_name(FILE, Some(raw));
        assert_eq!(name, expected, "{raw:?}");
        assert!(!name.contains(['/', '\\']), "{name}");
    }
}
