//! What Obelisk reads of a Windows program, a PE file: the machine its code
//! is for, whether it is a .NET program, the DLLs it imports, what its
//! version resource says of it and its icon. Only the headers and the parts
//! they point to are read, each within bounds, so a game's largest program
//! reads as fast as its smallest; a file that is no PE, or whose headers
//! point outside it, reads as nothing.
use crate::bytes::{read, u16_at, u32_at, utf16};
use std::{fs::File, os::unix::fs::FileExt, path::Path};

/// The machines of 32-bit x86, x86-64 and arm64 code, as a PE header names
/// them. An ARM64X program, which holds arm64 and ARM64EC code, names arm64.
const I386: u16 = 0x14c;
const AMD64: u16 = 0x8664;
const ARM64: u16 = 0xaa64;
/// The data directories Obelisk reads, by index.
const IMPORTS: usize = 1;
const RESOURCES: usize = 2;
const LOAD_CONFIG: usize = 10;
const DELAY_IMPORTS: usize = 13;
/// .NET's header: a program with one is a .NET program.
const CLR: usize = 14;
/// Where a 64-bit load configuration keeps the address of its hybrid
/// metadata, which only ARM64EC code has: such a program names x86-64 as its
/// machine, yet runs only where Windows runs arm64 code.
const HYBRID_METADATA: usize = 200;
/// The resource types of an icon, a group of icons and a version resource.
const ICON: u32 = 3;
const GROUP_ICON: u32 = 14;
const VERSION: u32 = 16;
/// At most this many sections, DLLs imported, resource entries a directory
/// lists, and bytes a DLL's name, a version resource or an icon holds.
const SECTIONS: usize = 96;
const DLLS: usize = 1024;
const ENTRIES: usize = 1024;
const NAME: usize = 256;
const VERSION_SIZE: u32 = 64 * 1024;
const ICON_SIZE: u32 = 4 * 1024 * 1024;

/// The processor a Windows program's code is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Machine {
    /// 32-bit x86.
    X86,
    X86_64,
    /// arm64, an ARM64X program's too.
    Arm64,
    /// ARM64EC: arm64 code that calls x86-64 code, which only Windows on arm64
    /// runs, though its header names x86-64.
    Arm64Ec,
    /// Any other, such as Itanium's.
    Other,
}

impl Machine {
    /// Whether Voile's Wine runs its code: x86 and x86-64 alone, as no engine
    /// has an arm64 Wine yet.
    pub fn runs_in_wine(self) -> bool {
        matches!(self, Self::X86 | Self::X86_64)
    }
}

/// A Windows program, read from its file as each question is asked.
pub(crate) struct Program {
    file: File,
    machine: u16,
    /// Each data directory's address as the program loads, 0 for none.
    directories: Vec<u32>,
    sections: Vec<Section>,
}

/// Where a part of the loaded program is in its file.
struct Section {
    address: u32,
    size: u32,
    offset: u32,
    stored: u32,
}

impl Program {
    /// Only select optional replacements fully installed under the game's root.
    /// Reject redirected paths and partially downloaded file-backed sections.
    pub(crate) fn installed(root: &Path, relative: &Path) -> Option<Self> {
        let file = obelisk_core::install::checked_file_path(root, relative).ok()?;
        let program = Self::open(&file)?;
        program.has_complete_sections().then_some(program)
    }

    /// The program at `path`, when it is a Windows program.
    pub(crate) fn open(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let dos = read(&file, 0, 64)?;
        if &dos[..2] != b"MZ" {
            return None;
        }
        let header = u64::from(u32_at(&dos, 60)?);
        let coff = read(&file, header, 24)?;
        if &coff[..4] != b"PE\0\0" {
            return None;
        }
        let machine = u16_at(&coff, 4)?;
        let section_count = usize::from(u16_at(&coff, 6)?);
        let optional_size = usize::from(u16_at(&coff, 20)?);
        if section_count > SECTIONS {
            return None;
        }
        let optional = read(&file, header + 24, optional_size)?;
        // PE32 and PE32+ place the directories' count and the directories
        // apart by the width of their addresses.
        let (count_at, first) = match u16_at(&optional, 0)? {
            0x10b => (92, 96),
            0x20b => (108, 112),
            _ => return None,
        };
        let count = (u32_at(&optional, count_at)? as usize).min(16);
        let directories = (0..count)
            .map(|index| u32_at(&optional, first + index * 8))
            .collect::<Option<_>>()?;
        let table = read(
            &file,
            header + 24 + optional_size as u64,
            section_count * 40,
        )?;
        let sections = table
            .as_chunks::<40>()
            .0
            .iter()
            .map(|section| {
                Some(Section {
                    size: u32_at(section, 8)?,
                    address: u32_at(section, 12)?,
                    stored: u32_at(section, 16)?,
                    offset: u32_at(section, 20)?,
                })
            })
            .collect::<Option<_>>()?;
        Some(Self {
            file,
            machine,
            directories,
            sections,
        })
    }

    /// A truncated library can still have intact headers. Check every
    /// file-backed section without having to read its contents.
    pub(crate) fn has_complete_sections(&self) -> bool {
        let Ok(metadata) = self.file.metadata() else {
            return false;
        };
        self.sections.iter().any(|s| s.stored != 0)
            && self.sections.iter().all(|s| {
                s.stored == 0 || u64::from(s.offset) + u64::from(s.stored) <= metadata.len()
            })
    }

    /// The processor its code is for.
    pub(crate) fn machine(&self) -> Machine {
        match self.machine {
            I386 => Machine::X86,
            AMD64 if self.is_hybrid() => Machine::Arm64Ec,
            AMD64 => Machine::X86_64,
            ARM64 => Machine::Arm64,
            _ => Machine::Other,
        }
    }

    /// Whether its load configuration points at hybrid metadata, which only
    /// ARM64EC code has.
    fn is_hybrid(&self) -> bool {
        let Some(at) = self
            .directory(LOAD_CONFIG)
            .and_then(|address| self.offset(address))
        else {
            return false;
        };
        let end = HYBRID_METADATA + 8;
        // The configuration's first field is its size: an older one ends
        // before the hybrid metadata.
        read(&self.file, at, 4)
            .and_then(|size| u32_at(&size, 0))
            .filter(|&size| size as usize >= end)
            .and_then(|_| read(&self.file, at + HYBRID_METADATA as u64, 8))
            .is_some_and(|address| address.iter().any(|&byte| byte != 0))
    }

    /// Whether it is a .NET program, which a .NET runtime starts.
    pub(crate) fn is_dotnet(&self) -> bool {
        self.directory(CLR).is_some()
    }

    /// The DLLs it imports, as it loads or as it first calls them, in
    /// lowercase.
    pub(crate) fn imports(&self) -> Vec<String> {
        let mut dlls = Vec::new();
        // Each descriptor's size, and where in it the DLL's name is.
        for (directory, size, name_at) in [(IMPORTS, 20, 12), (DELAY_IMPORTS, 32, 4)] {
            let Some(mut at) = self
                .directory(directory)
                .and_then(|address| self.offset(address))
            else {
                continue;
            };
            for _ in 0..DLLS {
                let Some(name) =
                    read(&self.file, at, size).and_then(|entry| u32_at(&entry, name_at))
                else {
                    break;
                };
                if name == 0 {
                    break;
                }
                dlls.extend(self.name(name).map(|name| name.to_ascii_lowercase()));
                at += size as u64;
            }
        }
        dlls
    }

    /// What its version resource describes it as, such as "Easy Anti-Cheat
    /// Bootstrapper (EOS)": the FileDescription of its first string table
    /// that gives one.
    pub(crate) fn description(&self) -> Option<String> {
        self.version_text("FileDescription")
    }

    /// The name of the product its version resource says it belongs to, such
    /// as "osu!".
    pub(crate) fn product_name(&self) -> Option<String> {
        self.version_text("ProductName")
    }

    /// The text `key` names in the first string table of its version
    /// resource that gives one.
    fn version_text(&self, key: &str) -> Option<String> {
        let version = self.resource(VERSION, None, VERSION_SIZE)?;
        let (_, info) = block(&version, 0)?;
        children(&version, info.children)
            .filter(|(name, _)| name == "StringFileInfo")
            .flat_map(|(_, file_info)| children(&version, file_info.children))
            .flat_map(|(_, table)| children(&version, table.children))
            .filter(|(name, _)| name == key)
            .map(|(_, string)| text(&version, string.value))
            .find(|value| !value.is_empty())
    }

    /// Its icon as an icon file holds it: the largest image of its first
    /// group of icons, the deepest of those as large.
    pub(crate) fn icon(&self) -> Option<Vec<u8>> {
        // A group lists its images after a six-byte header, fourteen bytes
        // each: width, height, colours, a reserved byte, planes, bits per
        // pixel, size and the id of the icon resource that holds it.
        let group = self.resource(GROUP_ICON, None, VERSION_SIZE)?;
        let count = usize::from(u16_at(&group, 4)?);
        let (entry, id) = (0..count.min(ENTRIES))
            .filter_map(|index| {
                let entry = group.get(6 + index * 14..6 + index * 14 + 14)?;
                Some((entry, u16_at(entry, 12)?))
            })
            .max_by_key(|(entry, _)| {
                // A width of 0 is 256 pixels.
                let width = match entry[0] {
                    0 => 256,
                    width => u16::from(width),
                };
                (width, u16_at(entry, 6).unwrap_or(0))
            })?;
        let image = self.resource(ICON, Some(u32::from(id)), ICON_SIZE)?;
        // An icon file holds the same entry, its last field the offset of
        // the image, which follows the file's header and its one entry.
        let mut file = vec![0, 0, 1, 0, 1, 0];
        file.extend_from_slice(&entry[..8]);
        file.extend_from_slice(&u32::try_from(image.len()).ok()?.to_le_bytes());
        file.extend_from_slice(&22u32.to_le_bytes());
        file.extend_from_slice(&image);
        Some(file)
    }

    /// The data of its resource of type `kind`, named `name` or else its first
    /// one, in its first language, when it holds at most `limit` bytes.
    fn resource(&self, kind: u32, name: Option<u32>, limit: u32) -> Option<Vec<u8>> {
        let root = self.offset(self.directory(RESOURCES)?)?;
        let mut at = root;
        // A resource is three directories deep: by type, by name, by
        // language; the last one names its data.
        for depth in 0..3 {
            let header = read(&self.file, at, 16)?;
            let count = usize::from(u16_at(&header, 12)?) + usize::from(u16_at(&header, 14)?);
            let entries = read(&self.file, at + 16, count.min(ENTRIES) * 8)?;
            let wanted = match depth {
                0 => Some(kind),
                1 => name,
                _ => None,
            };
            let target = entries
                .as_chunks::<8>()
                .0
                .iter()
                .find(|entry| wanted.is_none_or(|wanted| u32_at(*entry, 0) == Some(wanted)))
                .and_then(|entry| u32_at(entry, 4))?;
            let directory = target & 0x8000_0000 != 0;
            if directory != (depth < 2) {
                return None;
            }
            at = root + u64::from(target & 0x7fff_ffff);
        }
        let data = read(&self.file, at, 8)?;
        let size = u32_at(&data, 4)?;
        if size > limit {
            return None;
        }
        read(&self.file, self.offset(u32_at(&data, 0)?)?, size as usize)
    }

    /// The address of data directory `index`, when the program has it.
    fn directory(&self, index: usize) -> Option<u32> {
        self.directories
            .get(index)
            .copied()
            .filter(|&address| address != 0)
    }

    /// Where `address` of the loaded program is in its file, when the file
    /// holds it.
    fn offset(&self, address: u32) -> Option<u64> {
        self.sections.iter().find_map(|section| {
            // A section without a loaded size loads what its file stores.
            let loaded = if section.size == 0 {
                section.stored
            } else {
                section.size
            };
            let within = address.checked_sub(section.address)?;
            (within < loaded.min(section.stored))
                .then(|| u64::from(section.offset) + u64::from(within))
        })
    }

    /// The ASCII name at `address`, such as a DLL's.
    fn name(&self, address: u32) -> Option<String> {
        let mut bytes = vec![0; NAME];
        let read = self.file.read_at(&mut bytes, self.offset(address)?).ok()?;
        let end = bytes[..read].iter().position(|&byte| byte == 0)?;
        String::from_utf8(bytes[..end].to_vec()).ok()
    }
}

/// One block of a version resource: where its value and its children are
/// in the resource.
struct Block {
    value: std::ops::Range<usize>,
    children: std::ops::Range<usize>,
}

/// The block at `at` in `version`, with its key.
fn block(version: &[u8], at: usize) -> Option<(String, Block)> {
    let end = at.checked_add(usize::from(u16_at(version, at)?))?;
    if end > version.len() || end < at + 6 {
        return None;
    }
    let value_length = usize::from(u16_at(version, at + 2)?);
    let is_text = u16_at(version, at + 4)? == 1;
    let key_start = at + 6;
    let key_end = (key_start..end)
        .step_by(2)
        .find(|&unit| u16_at(version, unit) == Some(0))?;
    let key = utf16(&version[key_start..key_end]);
    let value_start = aligned(key_end + 2).min(end);
    let value_end = if is_text {
        // Some programs count a text value in bytes rather than characters:
        // the text then ends at its NUL, whichever they count.
        value_start + value_length * 2
    } else {
        value_start + value_length
    }
    .min(end);
    Some((
        key,
        Block {
            value: value_start..value_end,
            children: aligned(value_end).min(end)..end,
        },
    ))
}

/// The blocks in `range` of `version`, each with its key.
fn children(
    version: &[u8],
    range: std::ops::Range<usize>,
) -> impl Iterator<Item = (String, Block)> + '_ {
    let mut at = range.start;
    std::iter::from_fn(move || {
        if at >= range.end {
            return None;
        }
        let child = block(&version[..range.end], at)?;
        at = aligned(child.1.children.end);
        Some(child)
    })
}

/// The text in `range` of `version`.
fn text(version: &[u8], range: std::ops::Range<usize>) -> String {
    utf16(&version[range]).trim().to_owned()
}

/// `at` rounded up to a multiple of four, as a version resource aligns its
/// parts.
fn aligned(at: usize) -> usize {
    at.next_multiple_of(4)
}

#[cfg(test)]
pub(crate) mod tests;
