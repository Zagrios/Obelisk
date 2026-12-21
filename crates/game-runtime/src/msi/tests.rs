use super::*;
use std::path::PathBuf;

/// The sector table's marks: its own sector, a chain's end and a free sector.
const TABLE_SECTOR: u32 = 0xffff_fffd;
const END: u32 = 0xffff_fffe;
const FREE: u32 = 0xffff_ffff;
/// The class of a Windows Installer patch, a compound file too.
pub(crate) const PATCH: [u8; 16] = [
    0x86, 0x10, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

/// A Windows Installer package for the tests, as written in its file: a
/// version 3 compound file of 512-byte sectors.
pub(crate) struct Fixture<'a> {
    pub class: [u8; 16],
    /// Its summary's template, which names the processor.
    pub template: &'a str,
    pub subject: Option<&'a str>,
    /// The ProductName of its Property table, which names its manufacturer
    /// too.
    pub product: Option<&'a str>,
    /// Its tables reference strings in three bytes, as a package with very
    /// many strings does.
    pub wide_references: bool,
    /// Bytes of a string that comes first in its string pool, which take its
    /// strings' data past the small streams' size.
    pub padding: usize,
}

impl Default for Fixture<'_> {
    fn default() -> Self {
        Self {
            class: PACKAGE,
            template: "x64;1033",
            subject: None,
            product: None,
            wide_references: false,
            padding: 0,
        }
    }
}

impl Fixture<'_> {
    /// An x64 package of `product`.
    pub(crate) fn of(product: &str) -> Fixture<'_> {
        Fixture {
            subject: Some("Installation Database"),
            product: Some(product),
            ..Fixture::default()
        }
    }

    /// The file.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let (pool, data, properties) = self.tables();
        let streams = [
            (SUMMARY.encode_utf16().collect(), self.summary()),
            (table("_StringPool"), pool),
            (table("_StringData"), data),
            (table("Property"), properties),
        ];
        compound(self.class, &streams)
    }

    fn summary(&self) -> Vec<u8> {
        let mut properties = vec![(
            CODE_PAGE,
            [SHORT.to_le_bytes(), 1252u32.to_le_bytes()].concat(),
        )];
        let mut text = |id: u32, written: &str| {
            let mut value = TEXT.to_le_bytes().to_vec();
            value.extend(u32::try_from(written.len() + 1).unwrap().to_le_bytes());
            value.extend(written.as_bytes());
            value.push(0);
            value.resize(value.len().next_multiple_of(4), 0);
            properties.push((id, value));
        };
        if let Some(subject) = self.subject {
            text(SUBJECT, subject);
        }
        text(TEMPLATE, self.template);

        let mut section = Vec::new();
        let mut at = 8 + properties.len() * 8;
        let mut values = Vec::new();
        for (id, value) in &properties {
            section.extend(id.to_le_bytes());
            section.extend(u32::try_from(at).unwrap().to_le_bytes());
            at += value.len();
            values.extend(value);
        }
        let size = u32::try_from(8 + section.len() + values.len()).unwrap();
        let count = u32::try_from(properties.len()).unwrap();
        let section = [
            &size.to_le_bytes()[..],
            &count.to_le_bytes(),
            &section,
            &values,
        ]
        .concat();

        let mut stream = vec![0xfe, 0xff, 0, 0];
        stream.extend(0x0002_0006u32.to_le_bytes());
        stream.extend([0; 16]);
        stream.extend(1u32.to_le_bytes());
        stream.extend([
            0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10, 0xab, 0x91, 0x08, 0x00, 0x2b, 0x27,
            0xb3, 0xd9,
        ]);
        stream.extend(48u32.to_le_bytes());
        stream.extend(section);
        stream
    }

    /// Its string pool, its strings' data and its Property table.
    fn tables(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut strings: Vec<String> = Vec::new();
        if self.padding > 0 {
            strings.push("x".repeat(self.padding));
        }
        let mut number = |text: &str| {
            let at = strings
                .iter()
                .position(|string| string == text)
                .unwrap_or_else(|| {
                    strings.push(text.to_owned());
                    strings.len() - 1
                });
            u32::try_from(at + 1).unwrap()
        };
        let properties = [
            ("Manufacturer", Some("Someone")),
            ("ProductName", self.product),
        ];
        let rows: Vec<(u32, u32)> = properties
            .iter()
            .filter_map(|(name, value)| Some((number(name), number((*value)?))))
            .collect();

        let flag = if self.wide_references { 0x8000u16 } else { 0 };
        let mut pool = [1252u16.to_le_bytes(), flag.to_le_bytes()].concat();
        let mut data = Vec::new();
        for string in &strings {
            pool.extend(u16::try_from(string.len()).unwrap().to_le_bytes());
            pool.extend(1u16.to_le_bytes());
            data.extend(string.as_bytes());
        }
        let width = if self.wide_references { 3 } else { 2 };
        let mut table = Vec::new();
        for column in [
            rows.iter().map(|row| row.0).collect::<Vec<_>>(),
            rows.iter().map(|row| row.1).collect(),
        ] {
            for number in column {
                table.extend(&number.to_le_bytes()[..width]);
            }
        }
        (pool, data, table)
    }
}

/// A compound file of class `class` holding `streams` at its root: its
/// sector table in sector 0, then its directory, its small streams' table,
/// the root's stream that holds them, and the other streams.
fn compound(class: [u8; 16], streams: &[(Vec<u16>, Vec<u8>)]) -> Vec<u8> {
    let sector = 512;
    let mut table = vec![TABLE_SECTOR];
    let mut sectors: Vec<Vec<u8>> = vec![Vec::new()];
    let place = |bytes: &[u8], table: &mut Vec<u32>, sectors: &mut Vec<Vec<u8>>| -> u32 {
        if bytes.is_empty() {
            return END;
        }
        let first = sectors.len();
        for chunk in bytes.chunks(sector) {
            let mut chunk = chunk.to_vec();
            chunk.resize(sector, 0);
            sectors.push(chunk);
            table.push(u32::try_from(sectors.len()).unwrap());
        }
        *table.last_mut().unwrap() = END;
        u32::try_from(first).unwrap()
    };

    let mut mini_stream = Vec::new();
    let mut mini_table = Vec::new();
    let mut entries = Vec::new();
    let mut large = Vec::new();
    for (index, (name, bytes)) in streams.iter().enumerate() {
        if bytes.len() < 4096 {
            let start = mini_stream.len() / 64;
            mini_stream.extend(bytes);
            mini_stream.resize(mini_stream.len().next_multiple_of(64), 0);
            let count = bytes.len().div_ceil(64);
            mini_table.extend((start + 1..start + count).map(|next| u32::try_from(next).unwrap()));
            mini_table.push(END);
            entries.push((name.clone(), u32::try_from(start).unwrap(), bytes.len()));
        } else {
            large.push(index);
            entries.push((name.clone(), 0, bytes.len()));
        }
    }
    let directory_size = (entries.len() + 1) * ENTRY;
    let directory = place(&vec![1; directory_size], &mut table, &mut sectors);
    let mini_table_bytes: Vec<u8> = mini_table
        .iter()
        .flat_map(|next| next.to_le_bytes())
        .collect();
    let mini_table_start = place(&mini_table_bytes, &mut table, &mut sectors);
    let mini_stream_start = place(&mini_stream, &mut table, &mut sectors);
    for index in large {
        entries[index].1 = place(&streams[index].1, &mut table, &mut sectors);
    }

    let entry = |name: &[u16], kind: u8, start: u32, size: usize, child: u32, right: u32| {
        let mut entry = vec![0; ENTRY];
        for (at, unit) in name.iter().enumerate() {
            entry[at * 2..at * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
        entry[64..66].copy_from_slice(&u16::try_from(name.len() * 2 + 2).unwrap().to_le_bytes());
        entry[66] = kind;
        entry[68..72].copy_from_slice(&FREE.to_le_bytes());
        entry[72..76].copy_from_slice(&right.to_le_bytes());
        entry[76..80].copy_from_slice(&child.to_le_bytes());
        if kind == ROOT {
            entry[80..96].copy_from_slice(&class);
        }
        entry[116..120].copy_from_slice(&start.to_le_bytes());
        entry[120..128].copy_from_slice(&u64::try_from(size).unwrap().to_le_bytes());
        entry
    };
    let root_name: Vec<u16> = "Root Entry".encode_utf16().collect();
    let mut directory_bytes = entry(
        &root_name,
        ROOT,
        mini_stream_start,
        mini_stream.len(),
        1,
        FREE,
    );
    for (index, (name, start, size)) in entries.iter().enumerate() {
        let right = if index + 1 < entries.len() {
            u32::try_from(index + 2).unwrap()
        } else {
            FREE
        };
        directory_bytes.extend(entry(name, STREAM, *start, *size, FREE, right));
    }
    for (index, chunk) in directory_bytes.chunks(sector).enumerate() {
        let sector_bytes = &mut sectors[usize::try_from(directory).unwrap() + index];
        sector_bytes.fill(0);
        sector_bytes[..chunk.len()].copy_from_slice(chunk);
    }

    assert!(
        table.len() <= sector / 4,
        "{} sectors need a second table sector",
        table.len()
    );
    table.resize(sector / 4, FREE);
    sectors[0] = table.iter().flat_map(|next| next.to_le_bytes()).collect();

    let mut header = vec![0; sector];
    header[..8].copy_from_slice(&SIGNATURE);
    header[0x18..0x1a].copy_from_slice(&0x3eu16.to_le_bytes());
    header[0x1a..0x1c].copy_from_slice(&3u16.to_le_bytes());
    header[0x1c..0x1e].copy_from_slice(&0xfffeu16.to_le_bytes());
    header[0x1e..0x20].copy_from_slice(&9u16.to_le_bytes());
    header[0x20..0x22].copy_from_slice(&6u16.to_le_bytes());
    header[0x2c..0x30].copy_from_slice(&1u32.to_le_bytes());
    header[0x30..0x34].copy_from_slice(&directory.to_le_bytes());
    header[0x38..0x3c].copy_from_slice(&4096u32.to_le_bytes());
    header[0x3c..0x40].copy_from_slice(&mini_table_start.to_le_bytes());
    let mini_table_sectors = u32::try_from(mini_table_bytes.len().div_ceil(sector)).unwrap();
    header[0x40..0x44].copy_from_slice(&mini_table_sectors.to_le_bytes());
    header[0x44..0x48].copy_from_slice(&END.to_le_bytes());
    header[0x4c..0x50].copy_from_slice(&0u32.to_le_bytes());
    for at in (0x50..sector).step_by(4) {
        header[at..at + 4].copy_from_slice(&FREE.to_le_bytes());
    }
    [header, sectors.concat()].concat()
}

/// `fixture`, written in a folder that lives as long as the returned TempDir.
fn written(fixture: &Fixture<'_>) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("Setup.msi");
    std::fs::write(&path, fixture.bytes()).unwrap();
    (directory, path)
}

#[test]
fn a_package_names_its_product_and_processor() {
    let (_directory, path) = written(&Fixture::of("Chuzzle Deluxe"));

    let package = Package::open(&path).unwrap();

    assert_eq!(package.product_name().as_deref(), Some("Chuzzle Deluxe"));
    assert_eq!(package.machine(), Machine::X86_64);
}

#[test]
fn a_template_names_the_processor_and_none_means_x86() {
    for (template, machine) in [
        ("Intel;1033", Machine::X86),
        (";1033", Machine::X86),
        ("x64;1033,1036", Machine::X86_64),
        ("AMD64;0", Machine::X86_64),
        ("Arm64;1033", Machine::Arm64),
        ("Intel64;1033", Machine::Other),
    ] {
        let (_directory, path) = written(&Fixture {
            template,
            ..Fixture::of("Game")
        });

        assert_eq!(
            Package::open(&path).unwrap().machine(),
            machine,
            "{template}"
        );
    }
}

#[test]
fn without_a_product_name_the_summary_s_subject_names_the_product() {
    let (_directory, path) = written(&Fixture {
        subject: Some("Cave Story"),
        ..Fixture::default()
    });

    assert_eq!(
        Package::open(&path).unwrap().product_name().as_deref(),
        Some("Cave Story")
    );
}

#[test]
fn strings_past_the_small_streams_and_in_wide_references_read_alike() {
    for wide_references in [false, true] {
        let (_directory, path) = written(&Fixture {
            wide_references,
            padding: 6000,
            ..Fixture::of("Long Game")
        });

        let package = Package::open(&path).unwrap();

        assert_eq!(
            package.product_name().as_deref(),
            Some("Long Game"),
            "wide: {wide_references}"
        );
    }
}

#[test]
fn western_windows_text_reads_with_its_punctuation() {
    assert_eq!(
        decoded(b"Game\x99 \x96 Deluxe", WESTERN).as_deref(),
        Some("Game™ – Deluxe")
    );
    assert_eq!(decoded("Jeu é".as_bytes(), 932).as_deref(), Some("Jeu é"));
    assert_eq!(
        decoded(b"\x82\xa0", 932),
        None,
        "Shift JIS reads as nothing"
    );
}

#[test]
fn a_patch_a_program_or_a_broken_package_reads_as_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let patch = Fixture {
        class: PATCH,
        ..Fixture::of("Game")
    }
    .bytes();
    let package = Fixture::of("Game").bytes();
    for (name, bytes) in [
        ("patch.msp", patch),
        ("Game.exe", crate::pe::tests::Fixture::default().bytes()),
        ("cut.msi", package[..1024].to_vec()),
        ("empty.msi", Vec::new()),
    ] {
        let path = directory.path().join(name);
        std::fs::write(&path, bytes).unwrap();

        assert!(Package::open(&path).is_none(), "{name}");
    }
}

#[test]
fn a_looping_chain_reads_as_nothing() {
    let (_directory, path) = written(&Fixture {
        padding: 6000,
        ..Fixture::of("Game")
    });
    let mut bytes = std::fs::read(&path).unwrap();
    // The sector table's every entry names its own sector as the next.
    for (index, next) in bytes[512..1024]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
        .skip(1)
    {
        *next = u32::try_from(index).unwrap().to_le_bytes();
    }
    std::fs::write(&path, bytes).unwrap();

    assert!(
        Package::open(&path)
            .and_then(|package| package.product_name())
            .is_none()
    );
}
