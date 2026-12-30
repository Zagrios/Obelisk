use super::*;
use std::{cell::RefCell, convert::Infallible};

const ARM64: u32 = 0x0100_000c;
const X86_64: u32 = 0x0100_0007;
const I386: u32 = 7;

fn thin(cpu: u32) -> Vec<u8> {
    let mut bytes = vec![0xcf, 0xfa, 0xed, 0xfe];
    bytes.extend(cpu.to_le_bytes());
    bytes.resize(64, 0);
    bytes
}

fn thin_32(cpu: u32) -> Vec<u8> {
    let mut bytes = vec![0xce, 0xfa, 0xed, 0xfe];
    bytes.extend(cpu.to_le_bytes());
    bytes.resize(64, 0);
    bytes
}

fn universal(cpus: &[u32]) -> Vec<u8> {
    let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe];
    bytes.extend((cpus.len() as u32).to_be_bytes());
    for cpu in cpus {
        bytes.extend(cpu.to_be_bytes());
        bytes.extend([0; 16]);
    }
    bytes
}

/// The plist `plutil -convert binary1` writes for CFBundleName "Café",
/// CFBundleExecutable "My Game" and LSMinimumSystemVersion "11.0".
const BINARY_PLIST: &[u8] = &[
    0x62, 0x70, 0x6c, 0x69, 0x73, 0x74, 0x30, 0x30, 0xd3, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x5f,
    0x10, 0x12, 0x43, 0x46, 0x42, 0x75, 0x6e, 0x64, 0x6c, 0x65, 0x45, 0x78, 0x65, 0x63, 0x75, 0x74,
    0x61, 0x62, 0x6c, 0x65, 0x5f, 0x10, 0x16, 0x4c, 0x53, 0x4d, 0x69, 0x6e, 0x69, 0x6d, 0x75, 0x6d,
    0x53, 0x79, 0x73, 0x74, 0x65, 0x6d, 0x56, 0x65, 0x72, 0x73, 0x69, 0x6f, 0x6e, 0x5c, 0x43, 0x46,
    0x42, 0x75, 0x6e, 0x64, 0x6c, 0x65, 0x4e, 0x61, 0x6d, 0x65, 0x57, 0x4d, 0x79, 0x20, 0x47, 0x61,
    0x6d, 0x65, 0x54, 0x31, 0x31, 0x2e, 0x30, 0x64, 0x00, 0x43, 0x00, 0x61, 0x00, 0x66, 0x00, 0xe9,
    0x08, 0x0f, 0x24, 0x3d, 0x4a, 0x52, 0x57, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x60,
];

fn xml_plist(executable: &str) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n\
         \t<key>CFBundleName</key>\n\t<string>Game</string>\n\
         \t<key>CFBundleExecutable</key>\n\t<string>{executable}</string>\n</dict>\n</plist>\n"
    )
    .into_bytes()
}

#[test]
fn an_arm64_slice_is_found_in_thin_and_universal_programs_only() {
    assert!(has_arm64(&thin(ARM64)));
    assert!(has_arm64(&universal(&[X86_64, ARM64])));
    assert!(!has_arm64(&thin(X86_64)));
    assert!(has_intel(&thin(X86_64)));
    assert!(has_intel(&universal(&[ARM64, X86_64])));
    assert!(!has_intel(&thin(ARM64)));
    assert!(!has_intel(&thin_32(X86_64)));
    assert!(!has_arm64(&thin_32(I386)));
    assert!(!has_arm64(&thin_32(ARM64)));
    assert!(!has_arm64(&universal(&[I386, X86_64])));
    // A Java class file: 0xcafebabe, then its version.
    assert!(!has_arm64(&[
        0xca, 0xfe, 0xba, 0xbe, 0x00, 0x00, 0x00, 0x34
    ]));
    assert!(!has_arm64(b"#!/bin/sh\n"));
    assert!(!has_arm64(&[]));
    // A slice table cut short names no arm64 slice beyond its end.
    assert!(!has_arm64(&universal(&[X86_64, ARM64])[..30]));
}

#[test]
fn a_universal_binary_of_64_bit_entries_or_either_byte_order_is_read() {
    let mut wide = vec![0xca, 0xfe, 0xba, 0xbf, 0, 0, 0, 2];
    for cpu in [X86_64, ARM64] {
        wide.extend(cpu.to_be_bytes());
        wide.extend([0; 28]);
    }
    assert!(has_arm64(&wide));
    let mut swapped = vec![0xbe, 0xba, 0xfe, 0xca];
    swapped.extend(1u32.to_le_bytes());
    swapped.extend(ARM64.to_le_bytes());
    swapped.extend([0; 16]);
    assert!(has_arm64(&swapped));
}

#[test]
fn the_bundle_executable_is_read_from_xml_and_binary_plists() {
    assert_eq!(
        bundle_executable(&xml_plist("Tom &amp; Jerry&#x21;")).as_deref(),
        Some("Tom & Jerry!")
    );
    assert_eq!(bundle_executable(BINARY_PLIST).as_deref(), Some("My Game"));
    for unsafe_name in ["", "..", "MacOS/Game", "Bad&unknown;"] {
        assert_eq!(bundle_executable(&xml_plist(unsafe_name)), None);
    }
    assert_eq!(bundle_executable(b"<plist><dict></dict></plist>"), None);
    assert_eq!(bundle_executable(&BINARY_PLIST[..100]), None);
}

/// A build listing whose files read from memory, recording what was read.
struct Build {
    listing: Listing<usize>,
    files: Vec<(String, Vec<u8>)>,
    reads: RefCell<Vec<(String, u64)>>,
}

impl Build {
    fn new(files: &[(&str, Vec<u8>)]) -> Self {
        let mut listing = Listing::default();
        for (index, (path, bytes)) in files.iter().enumerate() {
            listing.file(path, index, bytes.len() as u64);
        }
        Self {
            listing,
            files: files
                .iter()
                .map(|(path, bytes)| ((*path).to_owned(), bytes.clone()))
                .collect(),
            reads: RefCell::default(),
        }
    }

    async fn run(&self, executable: &str, libraries: &[&str]) -> Option<Run> {
        let read = |file: usize, bytes: u64| {
            let (path, content) = &self.files[file];
            self.reads.borrow_mut().push((path.clone(), bytes));
            std::future::ready(Ok::<_, Infallible>(content[..bytes as usize].to_vec()))
        };
        runs(&self.listing, executable, libraries, read)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_bundle_runs_natively_when_its_program_and_steam_library_hold_arm64() {
    let mut program = universal(&[X86_64, ARM64]);
    program.resize(10_000, 0);
    let build = Build::new(&[
        ("Game.app/Contents/Info.plist", xml_plist("Game")),
        ("Game.app/Contents/MacOS/Game", program),
        (
            "Game.app/Contents/Frameworks/libsteam_api.dylib",
            universal(&[X86_64, ARM64]),
        ),
    ]);
    assert_eq!(
        build.run("game.APP", &["libsteam_api.dylib"]).await,
        Some(Run::Native)
    );
    // Only a program's head is read.
    assert!(
        build
            .reads
            .borrow()
            .contains(&("Game.app/Contents/MacOS/Game".into(), PROGRAM_HEAD))
    );
    assert_eq!(build.run("Game.app", &[]).await, Some(Run::Native));
}

#[tokio::test]
async fn a_64_bit_intel_build_runs_under_rosetta_and_a_32_bit_one_not_at_all() {
    // Hotline Miami's Mac build names its i386 program itself.
    let build = Build::new(&[
        ("Hotline Miami.app/Contents/MacOS/YoYo70", thin_32(I386)),
        (
            "Hotline Miami.app/Contents/MacOS/libsteam_api.dylib",
            universal(&[I386]),
        ),
    ]);
    assert_eq!(
        build
            .run(
                "Hotline Miami.app/Contents/MacOS/YoYo70",
                &["libsteam_api.dylib"]
            )
            .await,
        None
    );
    // Its program and its library share only the Intel slice.
    let build = Build::new(&[
        ("Game.app/Contents/Info.plist", xml_plist("Game")),
        ("Game.app/Contents/MacOS/Game", universal(&[X86_64, ARM64])),
        ("Game.app/Contents/MacOS/libsteam_api.dylib", thin(X86_64)),
    ]);
    assert_eq!(
        build.run("Game.app", &["libsteam_api.dylib"]).await,
        Some(Run::Rosetta)
    );
    assert_eq!(build.run("Game.app", &[]).await, Some(Run::Native));
    // An Intel program beside an arm64-only library shares no slice.
    let build = Build::new(&[
        ("Game.app/Contents/MacOS/Game", thin(X86_64)),
        ("Game.app/Contents/MacOS/libsteam_api.dylib", thin(ARM64)),
    ]);
    assert_eq!(build.run("Game.app", &["libsteam_api.dylib"]).await, None);
    // Two Intel slices, as an old Mac-only game ships them.
    let build = Build::new(&[("Game/Game", thin(X86_64))]);
    assert_eq!(build.run("Game/Game", &[]).await, Some(Run::Rosetta));
}

#[tokio::test]
async fn a_missing_program_plist_or_required_library_is_not_native() {
    let build = Build::new(&[
        ("Game.app/Contents/Info.plist", xml_plist("Other")),
        ("Game.app/Contents/MacOS/Game", thin(ARM64)),
        (
            "run.sh",
            b"#!/bin/sh\nexec Game.app/Contents/MacOS/Game\n".to_vec(),
        ),
    ]);
    assert_eq!(build.run("Game.app", &[]).await, None);
    assert_eq!(build.run("Missing.app", &[]).await, None);
    assert_eq!(build.run("run.sh", &[]).await, None);
    assert_eq!(
        build
            .run("Game.app/Contents/MacOS/Game", &["libsteam_api.dylib"])
            .await,
        None
    );
    assert_eq!(
        build.run("Game.app/Contents/MacOS/Game", &[]).await,
        Some(Run::Native)
    );
}

#[tokio::test]
async fn a_script_launcher_starts_the_application_bundle_it_names() {
    let script = br#"#!/bin/bash
GAMEROOT=$(cd "${0%/*}" && echo $PWD)
BINROOT="${GAMEROOT}/GarrysMod_Signed.app/Contents/MacOS"
GAMEEXE=gmod
exec "${BINROOT}"/${GAMEEXE} "$@"
"#
    .to_vec();
    let build = Build::new(&[
        (
            "GarrysMod_Signed.app/Contents/Info.plist",
            xml_plist("gmod"),
        ),
        ("GarrysMod_Signed.app/Contents/MacOS/gmod", thin(X86_64)),
        (
            "GarrysMod_Signed.app/Contents/MacOS/libsteam_api.dylib",
            thin(X86_64),
        ),
        ("hl2_osx", script),
    ]);
    assert_eq!(
        build.run("hl2_osx", &["libsteam_api.dylib"]).await,
        Some(Run::Rosetta)
    );
    // A script that names no application bundle is not native.
    let build = Build::new(&[("run.sh", b"#!/bin/sh\nexit 0\n".to_vec())]);
    assert_eq!(build.run("run.sh", &[]).await, None);
    // MyGame.app is not Game.app.
    let build = Build::new(&[
        ("Game.app/Contents/Info.plist", xml_plist("Game")),
        ("Game.app/Contents/MacOS/Game", thin(ARM64)),
        (
            "launch.sh",
            b"#!/bin/sh\nexec MyGame.app/Contents/MacOS/Game\n".to_vec(),
        ),
    ]);
    assert_eq!(build.run("launch.sh", &[]).await, None);
}

#[tokio::test]
async fn links_lead_to_their_targets_and_a_cycle_to_nothing() {
    let mut build = Build::new(&[
        ("Game.app/Contents/Info.plist", xml_plist("Game")),
        ("Game.app/Contents/MacOS/Game-arm64", thin(ARM64)),
        (
            "Game.app/Contents/Frameworks/Steam.framework/Versions/A/libsteam_api.dylib",
            thin(ARM64),
        ),
    ]);
    build.listing.link(
        "Game.app/Contents/MacOS/Game",
        "Game.app/Contents/MacOS/Game-arm64",
    );
    build.listing.link(
        "Game.app/Contents/Frameworks/Steam.framework/Versions/Current",
        "Game.app/Contents/Frameworks/Steam.framework/Versions/A",
    );
    assert_eq!(
        build.run("Game.app", &["libsteam_api.dylib"]).await,
        Some(Run::Native)
    );
    // A cycle never resolves.
    build.listing.link(
        "Loop.app/Contents/Info.plist",
        "Loop.app/Contents/Info.plist",
    );
    build.listing.file("Loop.app/Contents/MacOS/Loop", 0, 1);
    assert_eq!(build.run("Loop.app", &[]).await, None);
}

#[tokio::test]
async fn the_library_a_launch_would_load_decides() {
    // A folder's own files come before its subfolders, and the last
    // subfolder is searched first.
    let build = Build::new(&[
        ("Game/Game", thin(ARM64)),
        ("Game/a/libsteam_api.dylib", thin(ARM64)),
        ("Game/b/libsteam_api.dylib", thin(X86_64)),
        ("Game/.hidden/libsteam_api.dylib", thin(ARM64)),
        ("Other/libsteam_api.dylib", thin(ARM64)),
    ]);
    assert_eq!(build.run("Game/Game", &["libsteam_api.dylib"]).await, None);
    let build = Build::new(&[
        ("Game/Game", thin(ARM64)),
        ("Game/LIBSTEAM_API.dylib", thin(ARM64)),
        ("Game/b/libsteam_api.dylib", thin(X86_64)),
    ]);
    assert_eq!(
        build.run("Game/Game", &["libsteam_api.dylib"]).await,
        Some(Run::Native)
    );
}

#[test]
fn paths_take_either_separator_and_resolve_their_dots() {
    assert_eq!(
        normalized(r"Game.app\Contents/./MacOS//Game"),
        "Game.app/Contents/MacOS/Game"
    );
    assert_eq!(normalized("a/b/../c"), "a/c");
    assert_eq!(normalized("../../a"), "a");
}
