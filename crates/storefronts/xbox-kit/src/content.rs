//! Installing a package's files.
//!
//! A package is one file on Microsoft's content servers, which holds every
//! file of the game, each at its place. Its header names them; Obelisk reads
//! each one's bytes there, a block at a time, checks every page against the
//! digest the header gives of it, and writes the file decrypted, unless the
//! package seals it: a sealed file, a program, stays encrypted on disk as it
//! does on Windows, and is opened only for a Game session.
//!
//! The speed limit, the stall limit and the byte counting are obelisk-core's
//! `CdnClient`'s. A file is written in place, from its first byte: a
//! cancelled Transfer leaves a list of the files it finished, which its next
//! attempt at the same build keeps, and an update keeps every file whose
//! pages did not change. The header's own signature is not checked yet, as
//! Xodus does not check it either.
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
};

use bytes::{Buf, Bytes};
use futures_util::{
    StreamExt, TryStreamExt,
    future::BoxFuture,
    stream::{self, FuturesOrdered},
};
use obelisk_core::{
    install::{PARTIAL_DIRECTORY, checked_file_path, ensure_directory, safe_relative_path},
    transfer::{
        CancelToken, CdnClient, CdnError, DownloadPhase, DownloadProgress, DownloadSummary,
        NETWORK_RETRY_WAITS, Reporter,
    },
};
use reqwest::Url;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncSeek, AsyncWrite, AsyncWriteExt, ReadBuf};

use crate::{
    XboxError,
    upstream::{ContentKey, PAGE, Package, PackageFile},
};

/// The copy of its package's header an installation keeps, which names its
/// files and tells how its sealed ones open.
pub(crate) const HEADER_FILE: &str = ".obelisk-package";
/// The header a Transfer reads, until its files are all installed.
const PENDING_HEADER: &str = "package";
/// The files a Transfer finished, for its next attempt at the same build.
const FINISHED: &str = "xbox-finished";
/// Files written at once.
const FILES: usize = 4;
/// What one request reads of a file. A multiple of a page.
const BLOCK: u64 = 4 * 1024 * 1024;
/// Blocks of a file asked ahead of the one being written.
const READ_AHEAD: usize = 3;

/// The build a download installs.
pub(crate) struct Build<P> {
    /// Where its package is, on each content server that holds it.
    pub urls: Vec<Url>,
    pub package: Arc<P>,
    /// What tells it from another build of the game.
    pub version: String,
    /// The files of the build the installation holds, if it holds one.
    pub installed: Vec<PackageFile>,
}

/// What a download asks of a package: the files it holds, and each one
/// written as an installation holds it. Xodus's format is the one behind it;
/// tests stand in for it.
pub(crate) trait Format: Send + Sync + 'static {
    fn files(&self) -> &[PackageFile];
    /// Writes `file` to `writer` from `reader`, which is the whole package:
    /// decrypted, unless the package seals it. `written` is told how far the
    /// file is, of its length.
    fn install<'a>(
        &'a self,
        reader: &'a mut FileReader,
        writer: &'a mut FileWriter,
        file: &'a PackageFile,
        written: &'a mut (dyn FnMut(u64) + Send),
    ) -> BoxFuture<'a, Result<(), XboxError>>;
}

/// A package with the key its licence gave.
pub(crate) struct Licensed {
    pub package: Package,
    pub key: ContentKey,
}

impl Format for Licensed {
    fn files(&self) -> &[PackageFile] {
        self.package.files()
    }

    fn install<'a>(
        &'a self,
        reader: &'a mut FileReader,
        writer: &'a mut FileWriter,
        file: &'a PackageFile,
        written: &'a mut (dyn FnMut(u64) + Send),
    ) -> BoxFuture<'a, Result<(), XboxError>> {
        Box::pin(
            self.package
                .install(reader, writer, file, &self.key, written),
        )
    }
}

/// The first failure of a file's reading or writing, which Xodus's own
/// errors would hide.
#[derive(Clone, Default)]
struct Failure(Arc<Mutex<Option<XboxError>>>);

impl Failure {
    fn set(&self, error: XboxError) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(error);
    }

    fn is_set(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    fn take(&self) -> Option<XboxError> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// What reads a package's bytes from its content servers.
struct Servers {
    cdn: CdnClient,
    urls: Vec<Url>,
    cancel: CancelToken,
    reporter: Arc<Reporter>,
}

impl Servers {
    /// The bytes of the package in `range`, from the first server that
    /// gives them. A network or server failure is tried again on every
    /// server, after each of the waits; any other answer fails at once.
    async fn read(&self, range: Range<u64>) -> Result<Vec<u8>, XboxError> {
        let mut failure = CdnError::Network;
        for wait in std::iter::once(None).chain(NETWORK_RETRY_WAITS.into_iter().map(Some)) {
            if let Some(wait) = wait {
                self.cancel.race(tokio::time::sleep(wait)).await?;
            }
            for url in &self.urls {
                let read = self
                    .cdn
                    .get_range(url.clone(), range.clone(), &self.cancel, |bytes| {
                        self.reporter.update(|progress| {
                            progress.network_bytes += bytes;
                            progress.content_bytes += bytes;
                        });
                    })
                    .await;
                match read {
                    Ok(bytes) => return Ok(bytes),
                    Err(CdnError::Cancelled) => return Err(XboxError::Cancelled),
                    Err(error) => failure = error,
                }
            }
            if !failure.is_outage() {
                break;
            }
        }
        Err(match failure {
            CdnError::Network => XboxError::Network,
            CdnError::Http(status) => XboxError::Http(status),
            // A server that sends another length than asked sends another file.
            CdnError::Size => XboxError::Integrity,
            CdnError::Cancelled => XboxError::Cancelled,
        })
    }
}

/// A block of a file, once the servers gave it and its pages were checked.
type Block = BoxFuture<'static, Result<Vec<u8>, XboxError>>;

/// One file's bytes in its package, read in order from the content servers
/// and checked page by page. Xodus reads the package through it.
pub(crate) struct FileReader {
    servers: Arc<Servers>,
    /// Where the file is in the package, to the end of its last page.
    window: Range<u64>,
    /// The digest of each of its pages; none for a file the package gives
    /// none of.
    pages: Arc<[[u8; 20]]>,
    /// The next byte to ask the servers.
    asked: u64,
    /// Blocks asked and not read yet, in order.
    pending: FuturesOrdered<Block>,
    block: Bytes,
    failure: Failure,
}

impl FileReader {
    fn new(servers: Arc<Servers>, file: &PackageFile, failure: Failure) -> Self {
        let length = file.length.div_ceil(PAGE) * PAGE;
        Self {
            servers,
            window: file.offset..file.offset + length,
            // A file that starts inside a page cannot be told page by page.
            pages: match file.offset.is_multiple_of(PAGE) {
                true => file.pages.clone(),
                false => Arc::new([]),
            },
            asked: file.offset,
            pending: FuturesOrdered::new(),
            block: Bytes::new(),
            failure,
        }
    }

    /// Asks the blocks that follow, as far ahead as a file is read.
    fn ask_ahead(&mut self) {
        while self.pending.len() < READ_AHEAD && self.asked < self.window.end {
            let range = self.asked..(self.asked + BLOCK).min(self.window.end);
            self.asked = range.end;
            let (servers, pages, start) =
                (self.servers.clone(), self.pages.clone(), self.window.start);
            self.pending.push_back(Box::pin(async move {
                let bytes = servers.read(range.clone()).await?;
                // Hashing 4 MiB takes a few milliseconds: off the workers.
                let checked = servers.cancel.spawn_blocking(move || {
                    let first = ((range.start - start) / PAGE) as usize;
                    intact(&bytes, pages.get(first..).unwrap_or_default()).then_some(bytes)
                });
                match checked.await {
                    Ok(Some(bytes)) => Ok(bytes),
                    Ok(None) => Err(XboxError::Integrity),
                    Err(_) => Err(XboxError::Cancelled),
                }
            }));
        }
    }
}

/// Whether each page of `bytes` has the digest `pages` gives of it: the
/// first twenty bytes of its SHA-256. A page `pages` does not reach is not
/// told.
fn intact(bytes: &[u8], pages: &[[u8; 20]]) -> bool {
    bytes
        .chunks(PAGE as usize)
        .zip(pages)
        .all(|(page, digest)| Sha256::digest(page)[..20] == digest[..])
}

impl AsyncRead for FileReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let reader = &mut *self;
        // A write that failed ends the file's reading too.
        if reader.failure.is_set() {
            return Poll::Ready(Err(io::Error::other("the file's Transfer failed")));
        }
        while reader.block.is_empty() {
            reader.ask_ahead();
            match reader.pending.poll_next_unpin(context) {
                Poll::Pending => return Poll::Pending,
                // The file's last page was read.
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Ready(Some(Ok(bytes))) => reader.block = Bytes::from(bytes),
                Poll::Ready(Some(Err(error))) => {
                    reader.failure.set(error);
                    return Poll::Ready(Err(io::Error::other("the package could not be read")));
                }
            }
        }
        let count = reader.block.len().min(buffer.remaining());
        buffer.put_slice(&reader.block[..count]);
        reader.block.advance(count);
        Poll::Ready(Ok(()))
    }
}

impl AsyncSeek for FileReader {
    /// Xodus seeks once, to the file's first byte, before it reads.
    fn start_seek(self: Pin<&mut Self>, position: io::SeekFrom) -> io::Result<()> {
        match position {
            io::SeekFrom::Start(start) if start == self.window.start && self.asked == start => {
                Ok(())
            }
            _ => Err(io::ErrorKind::Unsupported.into()),
        }
    }

    fn poll_complete(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<u64>> {
        Poll::Ready(Ok(self.window.start))
    }
}

/// The file a package's file is written to. Xodus waits and writes again
/// for as long as a write fails: a failure is kept instead, every later
/// byte is dropped, and the file's reading ends.
pub(crate) struct FileWriter {
    file: tokio::fs::File,
    failure: Failure,
}

impl AsyncWrite for FileWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.failure.is_set() {
            return Poll::Ready(Ok(bytes.len()));
        }
        match Pin::new(&mut self.file).poll_write(context, bytes) {
            Poll::Ready(Err(error)) => {
                self.failure.set(XboxError::Io(error));
                Poll::Ready(Ok(bytes.len()))
            }
            written => written,
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.file).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.file).poll_shutdown(context)
    }
}

/// Where a package's file goes in the installation.
pub(crate) fn installed_path(file: &PackageFile) -> Result<PathBuf, XboxError> {
    let path = safe_relative_path(&file.path)?;
    // The header an installation keeps is Obelisk's own.
    if path
        .components()
        .next()
        .is_some_and(|first| first.as_os_str().eq_ignore_ascii_case(HEADER_FILE))
    {
        return Err(XboxError::UnsafePath(file.path.clone()));
    }
    Ok(path)
}

/// Where a Transfer of the installation in `root` keeps the header it reads.
pub(crate) fn pending_header(root: &Path) -> Result<PathBuf, XboxError> {
    Ok(ensure_directory(root, Path::new(PARTIAL_DIRECTORY))?.join(PENDING_HEADER))
}

/// The files a Transfer of one build finished, in the installation's partial
/// folder: the build on its first line, then each file's path.
struct Finished {
    list: Mutex<fs::File>,
    known: HashSet<String>,
}

impl Finished {
    /// The list of the Transfer of the build `version` names: what an
    /// earlier attempt at it finished, or an empty one for another build.
    fn open(root: &Path, version: &str) -> Result<Self, XboxError> {
        let path = ensure_directory(root, Path::new(PARTIAL_DIRECTORY))?.join(FINISHED);
        let earlier = fs::read_to_string(&path).unwrap_or_default();
        let mut lines = earlier.lines();
        let known: HashSet<String> = match lines.next() {
            Some(build) if build == version => lines.map(str::to_owned).collect(),
            _ => HashSet::new(),
        };
        let mut list = fs::File::create(&path)?;
        writeln!(list, "{version}")?;
        for path in &known {
            writeln!(list, "{path}")?;
        }
        Ok(Self {
            list: Mutex::new(list),
            known,
        })
    }

    fn add(&self, file: &PackageFile) -> Result<(), XboxError> {
        let mut list = self.list.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(writeln!(list, "{}", file.path)?)
    }

    /// Forgets the list: its Transfer installed every file.
    fn close(root: &Path) {
        let _ = fs::remove_file(root.join(PARTIAL_DIRECTORY).join(FINISHED));
    }
}

/// Whether the installation in `root` already holds `file` whole: it has
/// the file's length, and either an earlier attempt at this build `finished`
/// it or the build `installed` there has the same pages of it.
fn kept(
    root: &Path,
    file: &PackageFile,
    finished: &Finished,
    installed: &HashMap<&str, &PackageFile>,
) -> bool {
    let whole = installed_path(file)
        .ok()
        .and_then(|path| fs::symlink_metadata(root.join(path)).ok())
        .is_some_and(|metadata| metadata.is_file() && metadata.len() == file.stored_length());
    whole
        && (finished.known.contains(&file.path)
            || installed.get(file.path.as_str()).is_some_and(|earlier| {
                !file.pages.is_empty()
                    && earlier.pages == file.pages
                    && earlier.sealed == file.sealed
            }))
}

/// Installs every file of `build` in `root`. Files the installation holds
/// and the build's package no longer names are removed.
pub(crate) async fn download<P: Format>(
    cdn: CdnClient,
    build: Build<P>,
    root: &Path,
    cancel: &CancelToken,
    progress: impl Fn(DownloadProgress) + Send + Sync + 'static,
) -> Result<DownloadSummary, XboxError> {
    let Build {
        urls,
        package,
        version,
        installed,
    } = build;
    // Every path is checked before any file is written.
    for file in package.files() {
        installed_path(file)?;
    }
    let total_bytes = package.files().iter().map(|file| file.length).sum();
    let reporter = Reporter::new(
        DownloadProgress {
            phase: DownloadPhase::Verifying,
            total_bytes,
            total_files: package.files().len() as u32,
            ..DownloadProgress::default()
        },
        progress,
    );
    let (plan_root, plan_package, plan_version) = (root.to_owned(), package.clone(), version);
    let planned = cancel.spawn_blocking(move || {
        let finished = Finished::open(&plan_root, &plan_version)?;
        let earlier: HashMap<&str, &PackageFile> = installed
            .iter()
            .map(|file| (file.path.as_str(), file))
            .collect();
        let named: HashSet<&str> = plan_package
            .files()
            .iter()
            .map(|file| file.path.as_str())
            .collect();
        // What the build installed there held and this one does not.
        for file in earlier
            .values()
            .filter(|file| !named.contains(file.path.as_str()))
        {
            if let Ok(path) =
                installed_path(file).and_then(|path| Ok(checked_file_path(&plan_root, &path)?))
            {
                let _ = fs::remove_file(path);
            }
        }
        let wanted: Vec<bool> = plan_package
            .files()
            .iter()
            .map(|file| !kept(&plan_root, file, &finished, &earlier))
            .collect();
        Ok::<_, XboxError>((finished, wanted))
    });
    let (finished, wanted) = planned.await.map_err(|_| XboxError::Cancelled)??;
    cancel.check()?;
    let held = |wanted: &&bool| !**wanted;
    let reused_bytes: u64 = package
        .files()
        .iter()
        .zip(&wanted)
        .filter(|(_, wanted)| held(wanted))
        .map(|(file, _)| file.length)
        .sum();
    let reused_files = wanted.iter().filter(held).count() as u32;
    reporter.update(|progress| {
        progress.phase = DownloadPhase::Downloading;
        progress.completed_bytes = reused_bytes;
        progress.completed_files = reused_files;
    });
    let servers = Arc::new(Servers {
        cdn,
        urls,
        cancel: cancel.clone(),
        reporter: reporter.clone(),
    });
    let finished = Arc::new(finished);
    // Each file's writing owns what it needs: the package, and its place there.
    let wanted: Vec<usize> = wanted
        .iter()
        .enumerate()
        .filter_map(|(index, wanted)| wanted.then_some(index))
        .collect();
    let files = wanted.into_iter().map(|index| {
        let (servers, package, finished) = (servers.clone(), package.clone(), finished.clone());
        async move {
            let file = &package.files()[index];
            install_file(&servers, &*package, file, root).await?;
            finished.add(file)?;
            servers.reporter.update(|progress| {
                progress.completed_files += 1;
            });
            Ok::<_, XboxError>(())
        }
    });
    let installing = stream::iter(files)
        .buffer_unordered(FILES)
        .try_collect::<()>();
    cancel.race(installing).await??;
    cancel.check()?;
    Finished::close(root);
    Ok(reporter.summary(reused_bytes))
}

/// Reads `file` from the content servers and writes it in `root`.
async fn install_file<P: Format>(
    servers: &Arc<Servers>,
    package: &P,
    file: &PackageFile,
    root: &Path,
) -> Result<(), XboxError> {
    let relative = installed_path(file)?;
    if let Some(folder) = relative.parent() {
        ensure_directory(root, folder)?;
    }
    let path = checked_file_path(root, &relative)?;
    servers.reporter.update(|progress| {
        progress.current_file = relative.to_string_lossy().into_owned();
    });
    let failure = Failure::default();
    let mut writer = FileWriter {
        file: tokio::fs::File::create(&path).await?,
        failure: failure.clone(),
    };
    let mut reader = FileReader::new(servers.clone(), file, failure.clone());
    let mut counted = 0;
    let mut written = |done: u64| {
        let done = done.min(file.length);
        let added = done.saturating_sub(counted);
        counted = counted.max(done);
        servers.reporter.update(|progress| {
            progress.completed_bytes += added;
        });
    };
    let installed = package
        .install(&mut reader, &mut writer, file, &mut written)
        .await;
    let flushed = writer.flush().await;
    // What stopped the file, rather than what Xodus made of it.
    if let Some(error) = failure.take() {
        return Err(error);
    }
    installed?;
    flushed?;
    servers.reporter.update(|progress| {
        progress.completed_bytes += file.length.saturating_sub(counted);
    });
    Ok(())
}

/// Makes the header a Transfer read the installation's own, once every file
/// it names is installed.
pub(crate) fn keep_header(root: &Path) -> Result<(), XboxError> {
    let kept = checked_file_path(root, Path::new(HEADER_FILE))?;
    fs::rename(pending_header(root)?, kept)?;
    Ok(())
}

/// The header of the build the installation in `root` holds, when it holds
/// one whose header reads.
pub(crate) async fn installed_header(root: &Path) -> Option<Package> {
    let path = checked_file_path(root, Path::new(HEADER_FILE)).ok()?;
    let file = tokio::fs::File::open(path).await.ok()?;
    Package::read(file).await.ok()
}

/// The files the installation in `root` was installed with, none when it
/// holds no build whose header reads.
pub(crate) async fn installed_files(root: &Path) -> Vec<PackageFile> {
    match installed_header(root).await {
        Some(package) => package.files().to_vec(),
        None => Vec::new(),
    }
}

impl From<obelisk_core::install::InstallError> for XboxError {
    fn from(error: obelisk_core::install::InstallError) -> Self {
        use obelisk_core::install::InstallError;
        match error {
            InstallError::Cancelled => Self::Cancelled,
            InstallError::UnsafePath(path) => Self::UnsafePath(path),
            InstallError::Io(error) => Self::Io(error),
        }
    }
}

impl From<obelisk_core::transfer::Cancelled> for XboxError {
    fn from(_: obelisk_core::transfer::Cancelled) -> Self {
        Self::Cancelled
    }
}

#[cfg(test)]
mod tests;
