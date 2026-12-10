//! Bounds-checked reads of the little-endian files Obelisk looks into: an
//! executable, an installer package, a shortcut. Each read of bytes a file
//! does not hold is `None`, never a panic. The text they hold is decoded
//! here too.
use std::{fs::File, os::unix::fs::FileExt};

/// `length` bytes of `file` from `offset`, when it holds them all.
pub(crate) fn read(file: &File, offset: u64, length: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; length];
    file.read_exact_at(&mut bytes, offset).ok()?;
    Some(bytes)
}

pub(crate) fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub(crate) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

/// The UTF-16 units `bytes` holds.
pub(crate) fn utf16_units(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .collect()
}

/// The UTF-16 text `bytes` hold, up to its NUL.
pub(crate) fn utf16(bytes: &[u8]) -> String {
    let mut units = utf16_units(bytes);
    if let Some(end) = units.iter().position(|&unit| unit == 0) {
        units.truncate(end);
    }
    String::from_utf16_lossy(&units)
}

/// The text `bytes` hold in Western European Windows text, the code page
/// 1252, which places punctuation and a few letters where Latin-1 has
/// control characters.
pub(crate) fn western(bytes: &[u8]) -> String {
    const PUNCTUATION: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9f => PUNCTUATION[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect()
}
