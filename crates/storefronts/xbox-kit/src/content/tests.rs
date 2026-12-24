use std::sync::atomic::{AtomicUsize, Ordering};

use obelisk_core::testing::{Cdn, Reply, reaching};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt},
    sync::Notify,
};

use super::*;

const PAGE_BYTES: usize = PAGE as usize;
/// What a byte of a file is in its package: the stand-in's encryption.
const MASK: u8 = 0x5a;

/// A package of the tests: its files one after another, each from a page's
/// start, every byte masked.
struct Plain {
    files: Vec<PackageFile>,
    /// How many files it wrote.
    installs: AtomicUsize,
    /// A file whose writing waits to be released, then fails.
    held: Option<(&'static str, Arc<Notify>)>,
}

impl Format for Plain {
    fn files(&self) -> &[PackageFile] {
        &self.files
    }

    fn install<'a>(
        &'a self,
        reader: &'a mut FileReader,
        writer: &'a mut FileWriter,
        file: &'a PackageFile,
        written: &'a mut (dyn FnMut(u64) + Send),
    ) -> BoxFuture<'a, Result<(), XboxError>> {
        Box::pin(async move {
            if let Some((_, released)) = self.held.iter().find(|(path, _)| *path == file.path) {
                released.notified().await;
                return Err(XboxError::Integrity);
            }
            self.installs.fetch_add(1, Ordering::SeqCst);
            reader
                .seek(io::SeekFrom::Start(file.offset))
                .await
                .map_err(|_| XboxError::Protocol)?;
            let mut page = vec![0; PAGE_BYTES];
            let mut done = 0;
            while done < file.length {
                written(done);
                reader
                    .read_exact(&mut page)
                    .await
                    .map_err(|_| XboxError::Protocol)?;
                let plain = (file.length - done).min(PAGE) as usize;
                let bytes: Vec<u8> = match file.sealed {
                    true => page.clone(),
                    false => page[..plain].iter().map(|byte| byte ^ MASK).collect(),
                };
                writer
                    .write_all(&bytes)
                    .await
                    .map_err(|_| XboxError::Protocol)?;
                done += plain as u64;
            }
            Ok(())
        })
    }
}

/// A package that holds `files`, each a path, its bytes and whether it is
/// sealed, and the package's own bytes.
fn package(files: &[(&str, &[u8], bool)]) -> (Plain, Vec<u8>) {
    // A header page comes first, as in a package.
    let mut image = vec![0xee; PAGE_BYTES];
    let mut named = Vec::new();
    for (path, bytes, sealed) in files {
        let offset = image.len() as u64;
        let mut stored: Vec<u8> = bytes.iter().map(|byte| byte ^ MASK).collect();
        stored.resize(bytes.len().div_ceil(PAGE_BYTES) * PAGE_BYTES, 0);
        named.push(PackageFile {
            path: (*path).to_owned(),
            offset,
            length: bytes.len() as u64,
            sealed: *sealed,
            pages: stored
                .chunks(PAGE_BYTES)
                .map(|page| Sha256::digest(page)[..20].try_into().unwrap())
                .collect::<Vec<[u8; 20]>>()
                .into(),
        });
        image.extend(stored);
    }
    let package = Plain {
        files: named,
        installs: AtomicUsize::new(0),
        held: None,
    };
    (package, image)
}

/// `length` bytes that differ from one `seed` to another.
fn bytes(length: usize, seed: u8) -> Vec<u8> {
    (0..length)
        .map(|index| (index as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

/// The build `version` of `package`, on each of `cdns`.
fn build(
    package: Arc<Plain>,
    cdns: &[&Cdn],
    installed: Vec<PackageFile>,
    version: &str,
) -> Build<Plain> {
    Build {
        urls: cdns
            .iter()
            .map(|cdn| Url::parse(&format!("{}/package", cdn.base())).unwrap())
            .collect(),
        package,
        version: version.to_owned(),
        installed,
    }
}

/// A content server that holds `image` at `/package`.
fn serving(image: Vec<u8>) -> Cdn {
    Cdn::in_memory(move |arrival| match arrival.path() {
        "/package" => Reply::ok(image.clone()),
        _ => Reply::status(404, ""),
    })
}

async fn install(
    package: Plain,
    cdns: &[&Cdn],
    installed: Vec<PackageFile>,
    version: &str,
    root: &Path,
) -> (Arc<Plain>, Result<DownloadSummary, XboxError>) {
    let package = Arc::new(package);
    let summary = download(
        reaching(cdns),
        build(package.clone(), cdns, installed, version),
        root,
        &CancelToken::new(),
        |_| {},
    )
    .await;
    (package, summary)
}

#[tokio::test]
async fn every_file_is_written_decrypted_and_a_sealed_one_as_the_package_holds_it() {
    let game = bytes(3 * PAGE_BYTES + 100, 1);
    let data = bytes(10, 2);
    let (package, image) = package(&[
        ("Binaries\\Game.exe", &game, true),
        ("Data\\Levels\\one.pak", &data, false),
        ("empty.txt", &[], false),
    ]);
    let cdn = serving(image);
    let root = tempfile::tempdir().unwrap();
    let (package, summary) = install(package, &[&cdn], Vec::new(), "v1", root.path()).await;
    let summary = summary.unwrap();
    assert_eq!(summary.total_bytes, (game.len() + data.len()) as u64);
    assert_eq!(summary.reused_bytes, 0);
    assert_eq!(summary.completed_files, 3);
    assert_eq!(
        fs::read(root.path().join("Data/Levels/one.pak")).unwrap(),
        data
    );
    assert_eq!(fs::read(root.path().join("empty.txt")).unwrap(), b"");
    // The program stays as the package holds it, to the end of its last page.
    let sealed = fs::read(root.path().join("Binaries/Game.exe")).unwrap();
    assert_eq!(sealed.len(), 4 * PAGE_BYTES);
    assert!(
        sealed[..game.len()]
            .iter()
            .zip(&game)
            .all(|(stored, plain)| *stored == plain ^ MASK)
    );
    assert_eq!(package.installs.load(Ordering::SeqCst), 3);
    // Each file's pages were asked, and nothing else of the package.
    let mut ranges: Vec<_> = cdn
        .arrivals()
        .into_iter()
        .map(|arrival| arrival.range.unwrap())
        .collect();
    ranges.sort_by_key(|range| range.start);
    let page = PAGE;
    assert_eq!(ranges, [page..5 * page, 5 * page..6 * page]);
    // The list of finished files goes once every file is installed.
    assert!(!root.path().join(PARTIAL_DIRECTORY).join(FINISHED).exists());
}

#[tokio::test]
async fn a_large_file_is_read_a_block_at_a_time() {
    let large = bytes(2 * BLOCK as usize + 5 * PAGE_BYTES + 1, 3);
    let (package, image) = package(&[("large.pak", &large, false)]);
    let cdn = serving(image);
    let root = tempfile::tempdir().unwrap();
    let (_, summary) = install(package, &[&cdn], Vec::new(), "v1", root.path()).await;
    assert_eq!(summary.unwrap().content_bytes, 2 * BLOCK + 6 * PAGE);
    assert_eq!(fs::read(root.path().join("large.pak")).unwrap(), large);
    let mut lengths: Vec<_> = cdn
        .arrivals()
        .into_iter()
        .map(|arrival| {
            let range = arrival.range.unwrap();
            range.end - range.start
        })
        .collect();
    lengths.sort_unstable();
    assert_eq!(lengths, [6 * PAGE, BLOCK, BLOCK]);
}

#[tokio::test]
async fn a_page_that_is_not_the_one_the_header_tells_fails_the_transfer() {
    let data = bytes(2 * PAGE_BYTES, 4);
    let (package, mut image) = package(&[("data.pak", &data, false)]);
    // One byte of the file's second page changed on its way.
    image[2 * PAGE_BYTES + 7] ^= 1;
    let cdn = serving(image);
    let root = tempfile::tempdir().unwrap();
    let (_, summary) = install(package, &[&cdn], Vec::new(), "v1", root.path()).await;
    assert!(matches!(summary, Err(XboxError::Integrity)));
}

/// An attempt at the build `version` of a package of `files` in `root`,
/// which fails on `b.pak` once it has finished `a.pak`.
async fn interrupted(files: &[(&str, &[u8], bool)], version: &str, root: &Path) {
    let released = Arc::new(Notify::new());
    let (mut package, image) = package(files);
    package.held = Some(("b.pak", released.clone()));
    let cdn = serving(image);
    let list = root.join(PARTIAL_DIRECTORY).join(FINISHED);
    let releasing = async {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !fs::read_to_string(&list).is_ok_and(|list| list.lines().any(|path| path == "a.pak"))
        {
            assert!(
                std::time::Instant::now() < until,
                "a.pak was never finished"
            );
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        released.notify_one();
    };
    let cdns = [&cdn];
    let attempt = install(package, &cdns, Vec::new(), version, root);
    let (attempt, ()) = tokio::join!(attempt, releasing);
    assert!(matches!(attempt.1, Err(XboxError::Integrity)));
}

#[tokio::test]
async fn the_next_attempt_at_a_build_keeps_the_files_the_last_one_finished() {
    let (first, second) = (bytes(PAGE_BYTES, 5), bytes(PAGE_BYTES, 6));
    let files: [(&str, &[u8], bool); 2] = [("a.pak", &first, false), ("b.pak", &second, false)];
    let root = tempfile::tempdir().unwrap();
    interrupted(&files, "v1", root.path()).await;
    assert_eq!(fs::read(root.path().join("a.pak")).unwrap(), first);

    let (resumed, image) = package(&files);
    let cdn = serving(image.clone());
    let (resumed, summary) = install(resumed, &[&cdn], Vec::new(), "v1", root.path()).await;
    let summary = summary.unwrap();
    assert_eq!(summary.reused_bytes, PAGE);
    assert_eq!(resumed.installs.load(Ordering::SeqCst), 1);
    assert_eq!(cdn.arrivals().len(), 1);
    assert_eq!(fs::read(root.path().join("b.pak")).unwrap(), second);

    // An attempt at another build keeps nothing an attempt at this one
    // finished: the file may have changed.
    let stale = tempfile::tempdir().unwrap();
    interrupted(&files, "v1", stale.path()).await;
    let (next_build, _) = package(&files);
    let cdn = serving(image);
    let (next_build, summary) = install(next_build, &[&cdn], Vec::new(), "v2", stale.path()).await;
    assert_eq!(summary.unwrap().reused_bytes, 0);
    assert_eq!(next_build.installs.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_update_reads_the_files_that_changed_and_removes_those_that_went() {
    let (same, old, gone) = (
        bytes(PAGE_BYTES, 7),
        bytes(PAGE_BYTES, 8),
        bytes(PAGE_BYTES, 9),
    );
    let (before, image) = package(&[
        ("same.pak", &same, false),
        ("changed.pak", &old, false),
        ("gone.pak", &gone, false),
    ]);
    let installed = before.files.clone();
    let root = tempfile::tempdir().unwrap();
    let cdn = serving(image);
    install(before, &[&cdn], Vec::new(), "v1", root.path())
        .await
        .1
        .unwrap();

    let new = bytes(2 * PAGE_BYTES, 10);
    let (after, image) = package(&[("same.pak", &same, false), ("changed.pak", &new, false)]);
    let cdn = serving(image);
    let (after, summary) = install(after, &[&cdn], installed, "v2", root.path()).await;
    let summary = summary.unwrap();
    assert_eq!(summary.reused_bytes, PAGE);
    assert_eq!(after.installs.load(Ordering::SeqCst), 1);
    assert_eq!(fs::read(root.path().join("same.pak")).unwrap(), same);
    assert_eq!(fs::read(root.path().join("changed.pak")).unwrap(), new);
    assert!(!root.path().join("gone.pak").exists());
}

#[tokio::test]
async fn a_file_cut_short_on_disk_is_read_again_whatever_names_it_whole() {
    let data = bytes(2 * PAGE_BYTES, 11);
    let files: [(&str, &[u8], bool); 1] = [("data.pak", &data, false)];
    let (first, image) = package(&files);
    let installed = first.files.clone();
    let root = tempfile::tempdir().unwrap();
    let cdn = serving(image.clone());
    install(first, &[&cdn], Vec::new(), "v1", root.path())
        .await
        .1
        .unwrap();
    fs::write(root.path().join("data.pak"), &data[..100]).unwrap();
    let (again, _) = package(&files);
    let cdn = serving(image);
    let (again, summary) = install(again, &[&cdn], installed, "v1", root.path()).await;
    assert_eq!(summary.unwrap().reused_bytes, 0);
    assert_eq!(again.installs.load(Ordering::SeqCst), 1);
    assert_eq!(fs::read(root.path().join("data.pak")).unwrap(), data);
}

#[tokio::test]
async fn a_server_that_fails_gives_way_to_the_next_one() {
    let data = bytes(PAGE_BYTES, 12);
    let (package, image) = package(&[("data.pak", &data, false)]);
    let down = Cdn::in_memory(|_| Reply::status(503, ""));
    let up = serving(image);
    let root = tempfile::tempdir().unwrap();
    let (_, summary) = install(package, &[&down, &up], Vec::new(), "v1", root.path()).await;
    summary.unwrap();
    assert_eq!(fs::read(root.path().join("data.pak")).unwrap(), data);
    assert_eq!((down.arrivals().len(), up.arrivals().len()), (1, 1));
}

#[tokio::test]
async fn a_path_that_leaves_the_installation_is_refused_before_any_file_is_written() {
    for path in [
        "..\\outside.exe",
        "C:\\Windows\\evil.dll",
        ".obelisk-install.json",
        ".OBELISK-PACKAGE",
        "folder\\..\\..\\outside",
    ] {
        let data = bytes(16, 13);
        let (package, image) = package(&[("fine.pak", &data, false), (path, &data, false)]);
        let cdn = serving(image);
        let root = tempfile::tempdir().unwrap();
        let (package, summary) = install(package, &[&cdn], Vec::new(), "v1", root.path()).await;
        assert!(matches!(summary, Err(XboxError::UnsafePath(_))), "{path}");
        assert_eq!(package.installs.load(Ordering::SeqCst), 0, "{path}");
        assert!(cdn.arrivals().is_empty(), "{path}");
    }
}

#[tokio::test]
async fn a_cancelled_transfer_stops_and_says_so() {
    let data = bytes(PAGE_BYTES, 14);
    let (package, _) = package(&[("data.pak", &data, false)]);
    let silent = Cdn::in_memory(|_| Reply::Silent);
    let root = tempfile::tempdir().unwrap();
    let cancel = CancelToken::new();
    let cancelling = cancel.clone();
    let stopping = async {
        silent.taken(1).await;
        cancelling.cancel();
    };
    let downloading = download(
        reaching(&[&silent]),
        build(Arc::new(package), &[&silent], Vec::new(), "v1"),
        root.path(),
        &cancel,
        |_| {},
    );
    let (summary, ()) = tokio::join!(downloading, stopping);
    assert!(matches!(summary, Err(XboxError::Cancelled)));
}

#[test]
fn a_page_is_told_by_the_first_twenty_bytes_of_its_sha_256() {
    let page = bytes(PAGE_BYTES, 15);
    let digest: [u8; 20] = Sha256::digest(&page)[..20].try_into().unwrap();
    assert!(intact(&page, &[digest]));
    assert!(!intact(&page, &[[0; 20]]));
    // A file the header gives no digest of is not told.
    assert!(intact(&page, &[]));
}
