//! What Obelisk reads of a Windows Installer package, an .msi file: the
//! product it installs and the processor it installs it for. A package is a
//! compound file, a small file system of streams that hold the installer's
//! database. Only the sectors of the few streams Obelisk asks for are read,
//! each within bounds, so a package's size does not slow it down; a file that
//! is no package, or whose sectors point outside it, reads as nothing.
use crate::{
    bytes::{read, u16_at, u32_at, u64_at, utf16_units, western},
    pe::Machine,
};
use std::{fs::File, ops::Range, path::Path};

/// A compound file's first eight bytes.
const SIGNATURE: [u8; 8] = [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
/// The class of a compound file that is a Windows Installer package, rather
/// than a patch, a transform or a document:
/// {000C1084-0000-0000-C000-000000000046}.
const PACKAGE: [u8; 16] = [
    0x84, 0x10, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];
/// The last number of a sector; those above end a chain, are free, or mark
/// the file's own tables. A directory entry names no entry with any of them.
const LAST_SECTOR: u32 = 0xffff_fffa;
/// The size of a directory entry, and the kinds of entries Obelisk reads: a
/// stream, and the root, whose own stream holds the small streams.
const ENTRY: usize = 128;
const STREAM: u8 = 2;
const ROOT: u8 = 5;
/// How many sectors of the sector table the header lists itself.
const HEADER_LIST: usize = 109;
/// The size of a small stream's sectors, inside the root's stream.
const MINI_SECTOR: u64 = 64;
/// At most this many bytes a stream Obelisk reads holds, and this many
/// entries the directory holds.
const STREAM_SIZE: u64 = 16 * 1024 * 1024;
const ENTRIES: usize = 16 * 1024;
/// The stream of the package's summary, and the summary's properties Obelisk
/// reads: its subject, which names the product, and its template, which
/// names the processor.
const SUMMARY: &str = "\u{5}SummaryInformation";
const SUBJECT: u32 = 3;
const TEMPLATE: u32 = 7;
/// The summary's code page, and the types of its properties Obelisk reads.
const CODE_PAGE: u32 = 1;
const SHORT: u32 = 2;
const TEXT: u32 = 30;
/// The code pages of the text Obelisk reads: none, which leaves it ASCII,
/// Western European Windows text and UTF-8.
const NEUTRAL: u32 = 0;
const WESTERN: u32 = 1252;
const UTF8: u32 = 65001;

/// A Windows Installer package, read from its file as each question is
/// asked.
pub(crate) struct Package {
    file: File,
    /// The size of its sectors.
    sector: u64,
    /// How many sectors the file holds, which no chain outgrows.
    sectors: u64,
    /// Where each sector of its sector table is.
    table: Vec<u32>,
    /// A stream smaller than this is a small stream, in the root's stream.
    cutoff: u64,
    /// The small streams' sector table.
    mini_table: Vec<u32>,
    /// The sectors of the root's stream.
    mini_stream: Vec<u32>,
    /// The streams at its root.
    streams: Vec<Stream>,
}

/// A stream at a package's root.
struct Stream {
    name: Vec<u16>,
    start: u32,
    size: u64,
}

impl Package {
    /// The package at `path`, when it is a Windows Installer package.
    pub(crate) fn open(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let header = read(&file, 0, 512)?;
        if header[..8] != SIGNATURE {
            return None;
        }
        let version = u16_at(&header, 0x1a)?;
        let sector = match (version, u16_at(&header, 0x1e)?) {
            (3, 9) => 512,
            (4, 12) => 4096,
            _ => return None,
        };
        if u16_at(&header, 0x20)? != 6 {
            return None;
        }
        // No table lists more sectors than the file holds.
        let sectors = file.metadata().ok()?.len() / sector;
        let mut package = Self {
            file,
            sector,
            sectors,
            table: Vec::new(),
            cutoff: u64::from(u32_at(&header, 0x38)?),
            mini_table: Vec::new(),
            mini_stream: Vec::new(),
            streams: Vec::new(),
        };
        package.table = package.table_sectors(&header, sectors)?;

        let mut directory = Vec::new();
        for sector in package.chain(u32_at(&header, 0x30)?, None)? {
            directory.extend(package.sector_bytes(sector)?);
        }
        let entries = directory.as_chunks::<ENTRY>().0;
        let root = entries.first()?;
        if root[66] != ROOT || root[80..96] != PACKAGE {
            return None;
        }
        // A version 3 file leaves the high half of a stream's size unset.
        let size = |entry: &[u8; ENTRY]| {
            let size = u64_at(entry, 120)?;
            Some(if version == 3 {
                size & 0xffff_ffff
            } else {
                size
            })
        };
        let mini_count = u64::from(u32_at(&header, 0x40)?);
        if mini_count > sectors {
            return None;
        }
        let mut mini_table = Vec::new();
        for sector in package.chain(u32_at(&header, 0x3c)?, Some(mini_count * sector))? {
            mini_table.extend(numbers(&package.sector_bytes(sector)?));
        }
        package.mini_table = mini_table;
        package.mini_stream = package.chain(u32_at(root, 116)?, Some(size(root)?))?;
        package.streams = root_streams(entries)
            .filter(|entry| entry[66] == STREAM)
            .map(|entry| {
                let length = usize::from(u16_at(entry, 64)?).min(64);
                let mut name = utf16_units(&entry[..length]);
                // The name's length counts its NUL.
                name.pop();
                Some(Stream {
                    name,
                    start: u32_at(entry, 116)?,
                    size: size(entry)?,
                })
            })
            .collect::<Option<_>>()?;
        Some(package)
    }

    /// The processor it installs for, as its summary's template names it:
    /// x86 for a template that names none.
    pub(crate) fn machine(&self) -> Machine {
        let template = self
            .summary()
            .and_then(|summary| summary.text(TEMPLATE))
            .unwrap_or_default();
        // "x64;1033": the processor, then the languages.
        let processor = template.split([';', ',']).next().unwrap_or_default();
        match processor.trim().to_ascii_lowercase().as_str() {
            "" | "intel" => Machine::X86,
            "x64" | "amd64" => Machine::X86_64,
            "arm64" => Machine::Arm64,
            _ => Machine::Other,
        }
    }

    /// The name of the product it installs: its Property table's
    /// ProductName, else its summary's subject.
    pub(crate) fn product_name(&self) -> Option<String> {
        self.property("ProductName")
            .or_else(|| self.summary()?.text(SUBJECT))
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
    }

    /// The value of property `name` in its Property table, whose rows hold
    /// a name and a value, each a string of its string pool.
    fn property(&self, name: &str) -> Option<String> {
        let strings = Strings::new(
            self.stream(&table("_StringPool"))?,
            self.stream(&table("_StringData"))?,
        )?;
        let properties = self.stream(&table("Property"))?;
        let width = strings.width;
        // A table keeps each column whole, one after the other.
        let rows = properties.len() / (2 * width);
        let string = |at: usize| strings.get(reference(&properties, at, width)?);
        (0..rows)
            .find(|row| string(row * width).is_some_and(|key| key == name))
            .and_then(|row| string((rows + row) * width))
    }

    fn summary(&self) -> Option<Summary> {
        Summary::new(self.stream(&SUMMARY.encode_utf16().collect::<Vec<_>>())?)
    }

    /// The bytes of the stream at its root named `name`, when it holds at
    /// most `STREAM_SIZE`.
    fn stream(&self, name: &[u16]) -> Option<Vec<u8>> {
        let stream = self.streams.iter().find(|stream| stream.name == name)?;
        if stream.size > STREAM_SIZE {
            return None;
        }
        let size = usize::try_from(stream.size).ok()?;
        let mut bytes = Vec::with_capacity(size);
        if stream.size < self.cutoff {
            let mut mini = stream.start;
            while bytes.len() < size {
                let at = u64::from(mini) * MINI_SECTOR;
                let host = *self
                    .mini_stream
                    .get(usize::try_from(at / self.sector).ok()?)?;
                let length = (size - bytes.len()).min(MINI_SECTOR as usize);
                bytes.extend(read(
                    &self.file,
                    self.offset(host)? + at % self.sector,
                    length,
                )?);
                mini = *self.mini_table.get(usize::try_from(mini).ok()?)?;
            }
        } else {
            for sector in self.chain(stream.start, Some(stream.size))? {
                let length = (size - bytes.len()).min(self.sector as usize);
                bytes.extend(read(&self.file, self.offset(sector)?, length)?);
            }
        }
        Some(bytes)
    }

    /// Where each sector of the sector table is: the header lists the
    /// first, then a chain of sectors the rest. `sectors` is how many the
    /// file holds.
    fn table_sectors(&self, header: &[u8], sectors: u64) -> Option<Vec<u32>> {
        let count = u32_at(header, 0x2c)?;
        if u64::from(count) > sectors {
            return None;
        }
        let count = usize::try_from(count).ok()?;
        let mut table = numbers(header.get(0x4c..0x4c + HEADER_LIST * 4)?);
        let mut next = u32_at(header, 0x44)?;
        while table.len() < count && next <= LAST_SECTOR {
            let bytes = self.sector_bytes(next)?;
            // Each sector of the chain ends with the next one's number.
            let (listed, last) = bytes.split_at(bytes.len() - 4);
            table.extend(numbers(listed));
            next = u32_at(last, 0)?;
        }
        if table.len() < count {
            return None;
        }
        table.truncate(count);
        Some(table)
    }

    /// The sectors of the chain from `start`: as many as `size` bytes fill,
    /// or, without a size, all of them, as long as they hold `ENTRIES`
    /// directory entries at most. A chain that loops, or runs short of its
    /// size, is broken.
    fn chain(&self, start: u32, size: Option<u64>) -> Option<Vec<u32>> {
        let limit = match size {
            Some(size) => size.div_ceil(self.sector),
            None => ((ENTRIES * ENTRY) as u64 / self.sector).min(self.sectors),
        };
        if limit > self.sectors {
            return None;
        }
        let mut sectors = Vec::new();
        let mut sector = start;
        loop {
            let count = sectors.len() as u64;
            if size.is_some() && count == limit {
                return Some(sectors);
            }
            if sector > LAST_SECTOR {
                return size.is_none().then_some(sectors);
            }
            if count == limit {
                return None;
            }
            sectors.push(sector);
            sector = self.next(sector)?;
        }
    }

    /// The sector after `sector` in its chain, as the sector table says.
    fn next(&self, sector: u32) -> Option<u32> {
        let per_sector = self.sector / 4;
        let holder = *self
            .table
            .get(usize::try_from(u64::from(sector) / per_sector).ok()?)?;
        let at = self.offset(holder)? + u64::from(sector) % per_sector * 4;
        u32_at(&read(&self.file, at, 4)?, 0)
    }

    fn sector_bytes(&self, sector: u32) -> Option<Vec<u8>> {
        read(&self.file, self.offset(sector)?, self.sector as usize)
    }

    /// Where `sector` is in the file, after its header's sector.
    fn offset(&self, sector: u32) -> Option<u64> {
        (sector <= LAST_SECTOR).then(|| (u64::from(sector) + 1) * self.sector)
    }
}

/// The entries directly under the root of `entries`, the directory, whose
/// first entry is the root: each entry names its siblings to its left and
/// right, and a storage its first child.
fn root_streams(entries: &[[u8; ENTRY]]) -> impl Iterator<Item = &[u8; ENTRY]> {
    let mut pending: Vec<u32> = entries
        .first()
        .and_then(|root| u32_at(root, 76))
        .into_iter()
        .collect();
    // Each entry once at most, whatever its siblings name.
    let mut visits = entries.len();
    std::iter::from_fn(move || {
        let entry = entries.get(usize::try_from(pending.pop()?).ok()?)?;
        visits = visits.checked_sub(1)?;
        let siblings = [u32_at(entry, 68)?, u32_at(entry, 72)?];
        pending.extend(siblings.into_iter().filter(|&id| id <= LAST_SECTOR));
        Some(entry)
    })
}

/// The name of the stream that holds table `name`: Windows Installer packs
/// two of its letters, digits, dots and underscores in each character, after
/// a character that marks a table.
fn table(name: &str) -> Vec<u16> {
    let packed = |letter: u8| -> Option<u16> {
        Some(u16::from(match letter {
            b'0'..=b'9' => letter - b'0',
            b'A'..=b'Z' => letter - b'A' + 10,
            b'a'..=b'z' => letter - b'a' + 36,
            b'.' => 62,
            b'_' => 63,
            _ => return None,
        }))
    };
    let mut units = vec![0x4840];
    let mut letters = name.bytes().peekable();
    while let Some(letter) = letters.next() {
        let Some(first) = packed(letter) else {
            units.push(u16::from(letter));
            continue;
        };
        match letters.peek().copied().and_then(packed) {
            Some(second) => {
                letters.next();
                units.push(0x3800 + first + (second << 6));
            }
            None => units.push(0x4800 + first),
        }
    }
    units
}

/// A package's string pool: each string of its database, by number, as its
/// tables name them.
struct Strings {
    data: Vec<u8>,
    /// Where each string is in `data`; the string numbered 0 is none.
    ranges: Vec<Range<usize>>,
    code_page: u32,
    /// How many bytes a table's reference to a string takes.
    width: usize,
}

impl Strings {
    /// The strings `data` holds, as `pool` measures them: after its code
    /// page, each string's length and how many references it has, two
    /// 16-bit numbers. A string longer than 65535 bytes takes two such
    /// pairs: an empty length, then its length's low and high halves.
    fn new(pool: Vec<u8>, data: Vec<u8>) -> Option<Self> {
        let words = utf16_units(&pool);
        let (low, high) = (*words.first()?, *words.get(1)?);
        let code_page = u32::from(low) | u32::from(high & 0x7fff) << 16;
        let width = if high & 0x8000 == 0 { 2 } else { 3 };
        let mut ranges = vec![Range::default()];
        let mut offset = 0;
        let mut at = 2;
        while at + 1 < words.len() {
            let (length, references) = (words[at], words[at + 1]);
            let length = match (length, references) {
                // A string removed from the pool keeps its number.
                (0, 0) => {
                    at += 2;
                    ranges.push(0..0);
                    continue;
                }
                (0, _) => {
                    let length =
                        u32::from(*words.get(at + 2)?) | u32::from(*words.get(at + 3)?) << 16;
                    at += 4;
                    usize::try_from(length).ok()?
                }
                (length, _) => {
                    at += 2;
                    usize::from(length)
                }
            };
            let end = offset + length;
            if end > data.len() {
                return None;
            }
            ranges.push(offset..end);
            offset = end;
        }
        Some(Self {
            data,
            ranges,
            code_page,
            width,
        })
    }

    /// The string numbered `number`, when one is.
    fn get(&self, number: u32) -> Option<String> {
        let range = self.ranges.get(usize::try_from(number).ok()?)?.clone();
        decoded(self.data.get(range)?, self.code_page)
    }
}

/// A package's summary: properties of the package, each a number and a
/// typed value.
struct Summary {
    /// Its one section: its size, its properties' count, each property's
    /// number and where its value is, then the values.
    section: Vec<u8>,
    code_page: u32,
}

impl Summary {
    fn new(stream: Vec<u8>) -> Option<Self> {
        if u16_at(&stream, 0)? != 0xfffe {
            return None;
        }
        let offset = usize::try_from(u32_at(&stream, 44)?).ok()?;
        let mut summary = Self {
            section: stream.get(offset..)?.to_vec(),
            code_page: NEUTRAL,
        };
        // A code page above 32767 is kept as a negative number.
        summary.code_page = summary
            .value(CODE_PAGE)
            .filter(|value| u32_at(value, 0) == Some(SHORT))
            .and_then(|value| u16_at(value, 4))
            .map_or(NEUTRAL, u32::from);
        Some(summary)
    }

    /// Where the value of property `id` starts: its type, then its data.
    fn value(&self, id: u32) -> Option<&[u8]> {
        let count = usize::try_from(u32_at(&self.section, 4)?).ok()?;
        let at = (0..count.min(self.section.len() / 8))
            .map(|index| 8 + index * 8)
            .find(|&at| u32_at(&self.section, at) == Some(id))?;
        let offset = usize::try_from(u32_at(&self.section, at + 4)?).ok()?;
        self.section.get(offset..)
    }

    /// The text of property `id`: its length, its NUL counted, then its
    /// bytes.
    fn text(&self, id: u32) -> Option<String> {
        let value = self.value(id)?;
        if u32_at(value, 0)? != TEXT {
            return None;
        }
        let length = usize::try_from(u32_at(value, 4)?).ok()?;
        let bytes = value.get(8..8usize.checked_add(length)?)?;
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        decoded(&bytes[..end], self.code_page)
    }
}

/// `bytes` as text: UTF-8, or Western European Windows text in its code
/// page or one that names none. Text of another code page reads as nothing
/// rather than as the wrong letters.
fn decoded(bytes: &[u8], code_page: u32) -> Option<String> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some(text.to_owned());
    }
    matches!(code_page, NEUTRAL | WESTERN | UTF8).then(|| western(bytes))
}

/// A table's reference to a string at `at`, `width` bytes wide.
fn reference(table: &[u8], at: usize, width: usize) -> Option<u32> {
    let bytes = table.get(at..at.checked_add(width)?)?;
    Some(
        bytes
            .iter()
            .rev()
            .fold(0, |number, &byte| number << 8 | u32::from(byte)),
    )
}

/// The 32-bit numbers `bytes` holds.
fn numbers(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|number| u32::from_le_bytes(*number))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
