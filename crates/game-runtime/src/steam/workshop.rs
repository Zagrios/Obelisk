//! The account's downloaded Steam Workshop items: the book that records what
//! each game's items hold, each item's content folder, and what a game's
//! Steam client is shown of them at launch.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

/// The JSON book that records the downloaded items of every game.
pub const BOOK_FILE: &str = "workshop.json";

/// What the book knows of every downloaded Workshop item.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkshopBook {
    /// App ID, then item ID, to the installed item.
    #[serde(default)]
    pub games: BTreeMap<String, BTreeMap<String, InstalledItem>>,
}

/// What one downloaded Workshop item holds.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InstalledItem {
    /// The manifest of the content Obelisk installed.
    pub manifest_id: u64,
    /// When Steam last updated the item, in seconds since the Unix epoch.
    pub time_updated: u32,
    /// The installed content's bytes.
    pub size: u64,
    pub title: String,
}

/// Where an item's installed content lives under `root`.
pub fn item_directory(root: &Path, app_id: u32, item_id: u64) -> PathBuf {
    root.join(app_id.to_string()).join(item_id.to_string())
}

/// Where an item's content downloads before it replaces the installed one.
pub fn staging_directory(root: &Path, app_id: u32, item_id: u64) -> PathBuf {
    root.join(app_id.to_string())
        .join(format!(".{item_id}.partial"))
}

/// The book's items of `app_id`, newest state on disk.
pub fn read_book(root: &Path) -> WorkshopBook {
    let path = root.join(BOOK_FILE);
    let Ok(bytes) = fs::read(&path) else {
        return WorkshopBook::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|error| {
        eprintln!(
            "steam workshop: the book {} is unreadable: {error}",
            path.display()
        );
        WorkshopBook::default()
    })
}

/// One lock per book folder, so two downloads of the same library never
/// overwrite each other's entry.
fn lock_for(root: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    Arc::clone(locks.entry(root.to_owned()).or_default())
}

fn with_book_lock<T>(root: &Path, work: impl FnOnce() -> T) -> T {
    let lock = lock_for(root);
    let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    work()
}

fn write_book(root: &Path, book: &WorkshopBook) -> io::Result<()> {
    fs::create_dir_all(root)?;
    let temporary = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer_pretty(temporary.as_file(), book)
        .map_err(|error| io::Error::other(error.to_string()))?;
    temporary
        .persist(root.join(BOOK_FILE))
        .map_err(|error| error.error)?;
    Ok(())
}

/// Records the content `item` installed for the game's Workshop item.
pub fn record_item(root: &Path, app_id: u32, item_id: u64, item: InstalledItem) -> io::Result<()> {
    with_book_lock(root, || {
        let mut book = read_book(root);
        book.games
            .entry(app_id.to_string())
            .or_default()
            .insert(item_id.to_string(), item);
        write_book(root, &book)
    })
}

/// Forgets a downloaded Workshop item and deletes its content.
pub fn remove_item(root: &Path, app_id: u32, item_id: u64) -> io::Result<()> {
    with_book_lock(root, || -> io::Result<()> {
        let mut book = read_book(root);
        let mut changed = false;
        if let Some(game) = book.games.get_mut(&app_id.to_string()) {
            changed = game.remove(&item_id.to_string()).is_some();
            if game.is_empty() {
                book.games.remove(&app_id.to_string());
            }
        }
        if changed {
            write_book(root, &book)?;
        }
        Ok(())
    })?;
    for directory in [
        item_directory(root, app_id, item_id),
        staging_directory(root, app_id, item_id),
    ] {
        match fs::remove_dir_all(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn remove_entry(path: &Path) -> io::Result<()> {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn absolute(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_owned())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// The `appworkshop_<appid>.acf` Valve KeyValues text a Steam client reads
/// to know the game's installed Workshop items and when it last touched them.
fn appworkshop_acf(
    app_id: u32,
    items: &BTreeMap<u64, &InstalledItem>,
    subscriber: u64,
    touched: u64,
) -> String {
    let size_on_disk: u64 = items.values().map(|item| item.size).sum();
    // Valve records the subscriber by account ID: the low 32 bits of the
    // SteamID64, as `userdata/<account id>` names it.
    let subscriber = (subscriber & 0xffff_ffff) as u32;
    let mut text = format!(
        "\"AppWorkshop\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"SizeOnDisk\"\t\t\"{size_on_disk}\"\n\t\"NeedsUpdate\"\t\t\"0\"\n\t\"NeedsDownload\"\t\t\"0\"\n\t\"TimeLastUpdated\"\t\t\"{touched}\"\n\t\"TimeLastFullCheck\"\t\t\"{touched}\"\n\t\"TimeLastAppRan\"\t\t\"{touched}\"\n\t\"LastBuildID\"\t\t\"0\"\n\t\"WorkshopItemsInstalled\"\n\t{{\n"
    );
    for (id, item) in items {
        text.push_str(&format!(
            "\t\t\"{id}\"\n\t\t{{\n\t\t\t\"size\"\t\t\"{}\"\n\t\t\t\"timeupdated\"\t\t\"{}\"\n\t\t\t\"manifest\"\t\t\"{}\"\n\t\t}}\n",
            item.size, item.time_updated, item.manifest_id
        ));
    }
    text.push_str("\t}\n\t\"WorkshopItemDetails\"\n\t{\n");
    for (id, item) in items {
        text.push_str(&format!(
            "\t\t\"{id}\"\n\t\t{{\n\t\t\t\"manifest\"\t\t\"{}\"\n\t\t\t\"timeupdated\"\t\t\"{}\"\n\t\t\t\"timetouched\"\t\t\"{touched}\"\n\t\t\t\"subscribedby\"\t\t\"{subscriber}\"\n\t\t\t\"latest_timeupdated\"\t\t\"{}\"\n\t\t\t\"latest_manifest\"\t\t\"{}\"\n\t\t}}\n",
            item.manifest_id, item.time_updated, item.time_updated, item.manifest_id
        ));
    }
    text.push_str("\t}\n}\n");
    text
}

fn write_acf(
    path: &Path,
    app_id: u32,
    items: &BTreeMap<u64, &InstalledItem>,
    subscriber: u64,
) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| io::Error::other("no parent"))?;
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(appworkshop_acf(app_id, items, subscriber, now()).as_bytes())?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Shows the game's downloaded Workshop items to the Steam client kept in
/// `steam_directory`: each item's folder is linked under
/// `steamapps/workshop/content/<appid>/<item>`, and the game's
/// `appworkshop_<appid>.acf` records them. Returns whether any item was shown.
pub fn seed_host(
    workshop_root: &Path,
    steam_directory: &Path,
    app_id: u32,
    subscriber: u64,
) -> io::Result<bool> {
    let book = read_book(workshop_root);
    let mut items: BTreeMap<u64, &InstalledItem> = BTreeMap::new();
    for (id, item) in book.games.get(&app_id.to_string()).into_iter().flatten() {
        let Ok(id) = id.parse::<u64>() else {
            continue;
        };
        if item_directory(workshop_root, app_id, id).is_dir() {
            items.insert(id, item);
        }
    }
    let workshop_directory = steam_directory.join("steamapps/workshop");
    let content = workshop_directory.join("content").join(app_id.to_string());
    let acf = workshop_directory.join(format!("appworkshop_{app_id}.acf"));
    if items.is_empty() {
        if let Ok(entries) = fs::read_dir(&content) {
            for entry in entries.flatten() {
                let _ = remove_entry(&entry.path());
            }
        }
        let _ = fs::remove_dir(&content);
        match fs::remove_file(&acf) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        return Ok(false);
    }
    fs::create_dir_all(&content)?;
    let kept: HashSet<String> = items.keys().map(u64::to_string).collect();
    for entry in fs::read_dir(&content)? {
        let entry = entry?;
        if !kept.contains(entry.file_name().to_string_lossy().as_ref()) {
            remove_entry(&entry.path())?;
        }
    }
    for id in items.keys() {
        let target = absolute(&item_directory(workshop_root, app_id, *id))?;
        let link = content.join(id.to_string());
        if fs::symlink_metadata(&link).is_ok() {
            remove_entry(&link)?;
        }
        std::os::unix::fs::symlink(&target, &link)?;
    }
    write_acf(&acf, app_id, &items, subscriber)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: u32 = 4000;
    const OTHER: u32 = 730;

    fn item(manifest: u64, size: u64) -> InstalledItem {
        InstalledItem {
            manifest_id: manifest,
            time_updated: 1_700_000_000,
            size,
            title: "Addon".into(),
        }
    }

    #[test]
    fn records_and_forgets_downloaded_items_in_its_book() {
        let root = tempfile::tempdir().unwrap();
        let folder = item_directory(root.path(), APP, 101);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("addon.gma"), b"addon").unwrap();
        record_item(root.path(), APP, 101, item(555, 5)).unwrap();
        record_item(root.path(), OTHER, 201, item(999, 7)).unwrap();
        let book = read_book(root.path());
        assert_eq!(book.games[&APP.to_string()][&101.to_string()], item(555, 5));
        assert_eq!(book.games[&OTHER.to_string()].len(), 1);
        remove_item(root.path(), APP, 101).unwrap();
        let book = read_book(root.path());
        assert!(!book.games.contains_key(&APP.to_string()));
        assert!(book.games.contains_key(&OTHER.to_string()));
        assert!(!folder.exists());
    }

    #[test]
    fn the_acf_lists_the_games_installed_items_and_their_subscriber() {
        let item = item(555, 1200);
        let mut items = BTreeMap::new();
        items.insert(101, &item);
        assert_eq!(
            appworkshop_acf(APP, &items, 76_561_198_000_000_000, 1_700_000_009),
            "\"AppWorkshop\"\n{\n\t\"appid\"\t\t\"4000\"\n\t\"SizeOnDisk\"\t\t\"1200\"\n\t\"NeedsUpdate\"\t\t\"0\"\n\t\"NeedsDownload\"\t\t\"0\"\n\t\"TimeLastUpdated\"\t\t\"1700000009\"\n\t\"TimeLastFullCheck\"\t\t\"1700000009\"\n\t\"TimeLastAppRan\"\t\t\"1700000009\"\n\t\"LastBuildID\"\t\t\"0\"\n\t\"WorkshopItemsInstalled\"\n\t{\n\t\t\"101\"\n\t\t{\n\t\t\t\"size\"\t\t\"1200\"\n\t\t\t\"timeupdated\"\t\t\"1700000000\"\n\t\t\t\"manifest\"\t\t\"555\"\n\t\t}\n\t}\n\t\"WorkshopItemDetails\"\n\t{\n\t\t\"101\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"555\"\n\t\t\t\"timeupdated\"\t\t\"1700000000\"\n\t\t\t\"timetouched\"\t\t\"1700000009\"\n\t\t\t\"subscribedby\"\t\t\"39734272\"\n\t\t\t\"latest_timeupdated\"\t\t\"1700000000\"\n\t\t\t\"latest_manifest\"\t\t\"555\"\n\t\t}\n\t}\n}\n"
        );
    }

    #[test]
    fn seeds_the_hosts_steam_directory_with_the_games_items_only() {
        let root = tempfile::tempdir().unwrap();
        let steam = tempfile::tempdir().unwrap();
        let steam_dir = steam.path().join("Steam");
        for (app, id) in [(APP, 101), (APP, 102), (OTHER, 201)] {
            let folder = item_directory(root.path(), app, id);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("content.bin"), b"x").unwrap();
            record_item(root.path(), app, id, item(id as u64 * 10, 1)).unwrap();
        }
        // A book entry whose folder is gone is not shown.
        record_item(root.path(), APP, 103, item(1030, 1)).unwrap();
        assert!(seed_host(root.path(), &steam_dir, APP, 42).unwrap());
        let content = steam_dir.join("steamapps/workshop/content/4000");
        assert_eq!(fs::read(content.join("101/content.bin")).unwrap(), b"x");
        assert_eq!(
            fs::read_to_string(content.join("101").join("content.bin")).unwrap(),
            "x"
        );
        assert!(content.join("102").exists());
        assert!(!content.join("103").exists());
        assert!(!content.join("201").exists());
        assert!(
            !steam_dir
                .join("steamapps/workshop/appworkshop_730.acf")
                .exists()
        );
        let acf =
            fs::read_to_string(steam_dir.join("steamapps/workshop/appworkshop_4000.acf")).unwrap();
        assert!(acf.contains("\"manifest\"\t\t\"1010\""));
        assert!(acf.contains("\"manifest\"\t\t\"1020\""));
        assert!(!acf.contains("\"103\""));
        assert!(acf.contains("\"subscribedby\"\t\t\"42\""));

        // Removing an item takes its link off the next launch, and no items
        // removes the ACF and the content folder.
        remove_item(root.path(), APP, 101).unwrap();
        assert!(seed_host(root.path(), &steam_dir, APP, 42).unwrap());
        assert!(!content.join("101").exists());
        assert!(content.join("102").exists());
        remove_item(root.path(), APP, 102).unwrap();
        assert!(!seed_host(root.path(), &steam_dir, APP, 42).unwrap());
        assert!(!content.exists());
        assert!(
            !steam_dir
                .join("steamapps/workshop/appworkshop_4000.acf")
                .exists()
        );
    }
}
