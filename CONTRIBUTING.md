# Contributing to Obelisk

This guide covers building Obelisk from source, testing it and finding your way around the code. To install Obelisk as a player, see the [README](README.md).

## Contents

- [Requirements](#requirements)
- [Building and running](#building-and-running)
- [Testing](#testing)
- [Windows games in development](#windows-games-in-development)
- [Project layout](#project-layout)
- [Interface text and translations](#interface-text-and-translations)
- [Editing the Xcode project](#editing-the-xcode-project)
- [Releases](#releases)
- [License](#license)

## Requirements

- A Mac with Apple silicon and macOS 26 or later. Builds target the Mac's own architecture.
- Xcode with its command-line tools.
- Stable Rust with Cargo, through [rustup](https://rustup.rs), with both Mac targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`. Part of the Steam host is built for Intel, for the Windows games Wine runs under Rosetta.
- `protoc`, the Protocol Buffers compiler: `brew install protobuf`. The build of Xodus, which the Xbox store links, generates code with it.
- An Apple Development signing identity, with its private key in your Keychain. The build, test and DMG scripts refuse ad hoc signatures.

Obelisk does not use the App Sandbox, so that it can open games and manage Wine processes. It ships no driver, privileged entitlement or system helper.

## Building and running

Signing settings shared by Debug and Release live in `apps/macos/Config/Signing.xcconfig`. To pick your own certificate and team:

```sh
cp apps/macos/Config/Signing.local.xcconfig.example apps/macos/Config/Signing.local.xcconfig
security find-identity -v -p codesigning   # lists your certificates
```

Set the identity and team in `Signing.local.xcconfig`, which git ignores. Use a certificate's fingerprint to avoid an ambiguous match.

Then build and launch Obelisk:

```sh
./scripts/run.sh
```

You can also open `apps/macos/Obelisk.xcodeproj` in Xcode, select the **Obelisk** scheme and choose **Run**. The first build downloads the Cargo dependencies and generates the Swift bindings of the Rust core.

Keep the same signing identity across builds: macOS then keeps trusting it for the Keychain items Obelisk saves sessions in. After a change of identity, macOS asks once for your login Keychain password; choose **Always Allow**.

Debug builds save sessions in their own Keychain items, `com.zagrios.obelisk.debug.steam`, `.debug.epic`, `.debug.gog` and `.debug.xbox`, so sign in to each store once in a Debug build. A release is signed by another team, and macOS would otherwise ask for your password each time one build reads an item the other saved.

By default, a build uses the same library as the installed app, in `~/Library/Application Support/com.zagrios.obelisk`. Set `OBELISK_LIBRARY_DIRECTORY` before launching the binary to use another one.

## Testing

```sh
./scripts/test.sh
```

This checks the translations, runs `cargo fmt`, Clippy and the Rust tests, runs the Swift ↔ Rust integration tests in Xcode, and verifies the app's signature. Tests use temporary folders and never launch games.

## Windows games in development

Windows games run in [Voile](https://github.com/Zagrios/voile), Obelisk's Wine runtime, in `<library>/Voile/<version>`. Obelisk runs the newest release installed of its contract, the paths, variables and programs it relies on in a runtime, which [docs/CONTRACT.md](docs/CONTRACT.md) lists and `crates/game-runtime/voile-release.json` numbers. As a Windows game launches, Obelisk reads Voile's signed `voile-feed.json`: a newer release of its contract downloads once no game runs, and a game whose profile needs a newer release than the one in place waits for it. The first Windows game gets a release with its download. `voile-release.json` also names the release a build installs before it has read the feed; the Release workflow writes the newest one there with `scripts/pin-voile.sh` before it builds, so it needs no commit.

- **A local Voile build:** run Voile's `./scripts/install-dev.sh`. It installs the runtime in `<library>/Voile/current`, which takes precedence over every release.
- **A local copy of the release in `voile-release.json`:** a Debug build given `OBELISK_VOILE_ARCHIVE=<path to the archive>` installs that file instead of downloading it, after checking its SHA-256.

To test Wine macOS ARM on macOS 27 or later, build Mach9 in the Voile checkout with `scripts/build-mach9.sh` after `scripts/build.sh`. The development install and release archive both put the engine in `arm64/`. To exercise the Steam bridge without a Steam account, set `OBELISK_TEST_VOILE` to the absolute path of an extracted release and `OBELISK_TEST_PROBE` to a directory with `x86_64.exe` and `i686.exe` built from Voile's `tests/mach9-steam.c` using the respective llvm-mingw compilers. Run `cargo test -p game-runtime mach9_readies_a_steam_prefix -- --ignored`.

Steam games also need Valve's Steam components, pinned in `crates/game-runtime/runtime-manifest.json` and downloaded from Valve's CDN into `~/Library/Caches/com.zagrios.obelisk/SteamRuntime`. Obelisk never ships a Valve binary.

Windows games from Epic Games use the social overlay when the selected Voile engine advertises [support](docs/CONTRACT.md#optional-epic-overlay-version-1), including games without a profile. Obelisk downloads both architectures from Epic's public launcher asset to `<library>/EpicRuntime/EOSOverlay` once and reuses the copy offline across accounts and engines. Wine registers the folder in each game's prefix and preserves any registration made by another installer. If the download or registration fails, the game still starts.

The Linux engine mounts the overlay read-only at `/opt/eos`. Wine selects software rendering and local fonts only for the two Chromium renderer executables in that mount. Obelisk copies missing Arial fonts from the Mac into the game's prefix and registers them there for DirectWrite. These fonts stay local.

Neptune presents D3D11 swap chains through DXGI. Within one guest context, each device opens its own texture over the same shared memory. In Neptune, run `scripts/test-shared-textures.sh` to check lifetime and isolation without a GPU.

On macOS, build the Neptune client, render server and native DXMT, then run `scripts/test-shared-texture-devices.sh` to verify device identity and pixel transfers through Wine in a temporary prefix. Set `VOILE` to a release directory and `NPT_DXMT` to a native library to override the defaults. With Voile's x86_64 render server built, run the same script with `NPT_BACKEND=d3dmetal` to exercise D3DMetal under Rosetta.

With `OBELISK_TEST_VOILE` set to a release with all three engines, run `cargo test -p game-runtime voile_registers_and_removes_only_the_overlay_in_each_prefix -- --ignored` on macOS 27 or later to exercise registration in temporary prefixes.

What Obelisk knows about particular Windows games is in `crates/game-runtime/profiles.json`. A Release build reads it again from `main` as it starts and as a Windows game launches and keeps the last one in its library, so a change pushed to `main` reaches players within minutes; a Debug build keeps the file it was built with, as edited. An entry names its game by Steam app ID (`steam`), Epic namespace and app name (`epic`), GOG product ID (`gog`) or Xbox Store ID (`xbox`), and by a file only that game's installation holds (`path`, relative to the installation), which finds it on any storefront. Obelisk looks for the storefront's ID first, then for the file. A game no entry names runs on the Linux engine when its installation holds Easy Anti-Cheat, which refuses Rosetta's Wine: an `EasyAntiCheat` folder whose `Settings.json` names the game's program, beside the bootstrapper, the program whose version resource describes it as "Easy Anti-Cheat Bootstrapper" whatever its file's name, in the installation's folder or two levels below. It renders with D3DMetal when the game's program imports Direct3D 12 without Direct3D 11, else with DXMT. On the Linux engine, which runs neither 32-bit nor .NET programs, a storefront's launch program of either kind gives way to that bootstrapper, with the same arguments, unless the profile names an `executable`. An Xbox installation keeps its programs sealed, so none of this reads them: an Xbox game that needs the Linux engine, or another program than its publisher's, takes an entry that says so. Any entry for the game wins over this, even one that changes nothing. The entry can then give the `engine` (`Rosetta` or `Linux`) and the `graphics` backend (`D3DMetal` or `Dxmt`) the game runs with, the `executable` started instead of the publisher's, relative to the installation, the `arguments` added after the storefront's, the environment `variables` and `dll_overrides` its Wine needs, and the oldest Voile release it runs in, `minimum_voile`, such as `v26.3.0-16`: the game still runs in the newest release installed, and its launch waits for a download only when an older one is in place. `game_mode`, set to `false`, keeps macOS's Game Mode off for a game that runs slower with it, on an engine that can keep it off; a player can turn it back on. An Obelisk older than the key leaves out the whole entry, as it does for any key it does not know, so set it only on an entry those can run without. Its `note` says why. Obelisk checks each entry as it reads the file and leaves out one that sets what a profile may not: another key, one of Obelisk's own variables or DLLs, a `DYLD_` or `LD_` variable, a path outside the installation. The file's `format` changes only when an older Obelisk would read it wrong. A player's launch settings apply over it. A Visual C++ runtime installer, which storefronts run as a prerequisite, runs with `CX_HIDE_BUILTIN_VERSION_RESOURCES=1`: otherwise it keeps Wine's own `msvcp140`, `msvcp140_2` and `vcruntime140_1`, whose versions match its own, and a `n,b` override of them would find no Microsoft DLL. `cargo test -p game-runtime profile` checks the file.

Use `arguments_unless` alongside `arguments` to skip the whole group when Steam or the player already selected a conflicting option. List the switch names without values. Matching ignores case and accepts both a standalone switch and `-key=value`. For a storefront-specific launcher, `replace_only` limits `executable` to one installation-relative launch target. The original launch survives if the alternative is missing, linked or incomplete. On Rosetta, `hide_avx` opts a game out of AVX advertisement without exposing the reserved environment variable.

On Rosetta a profile named only by storefront IDs may set `processes`. Its `rules` array holds up to 16 entries in priority order. Each `path_suffix` is a relative executable path with forward slashes. Prefer enough parent directories to distinguish similarly named launchers. An entry sets `graphics` (`WineD3D` or `Dxmt`), `arguments` (up to eight simple switches), or both. Use the existing top-level fields for defaults that apply throughout a game. `processes.epic_parent` is the original installation-relative Epic target and requires an Epic-only profile. Add `processes.epic_updater` only when that parent must wait for an updater to request a fresh launch through Epic. Give its path suffix including its containing folder. `processes.agility_sdk` is the relative path of the game that checks its bundled D3D12 core. See [the runtime contract](docs/CONTRACT.md) for availability and matching.

What Obelisk tells players about particular games is in `crates/game-runtime/notes.json`: a few sentences a game's page shows under its metrics, such as what works of the game and what does not yet. Like the profiles, a Release build reads it again from `main`, as it starts, and keeps the last one in its library, so a note pushed to `main` reaches players without a release; a Debug build keeps the file it was built with. An entry names its game by Steam app ID (`steam`), Epic namespace and app name (`epic`), GOG product ID (`gog`) or Xbox Store ID (`xbox`), and gives its `text` by language code, `en` always: a page shows the note in Obelisk's language, else in English. Each text holds at most 400 characters. Obelisk leaves out an entry without English or with a longer or empty text, and ignores a file that does not parse or holds no note it can show: pages then show the last notes it read, else those it was built with. It leaves other keys aside. A note changes nothing about how its game runs, and stays out of `profiles.json`, whose older readers would leave out an entry with a key they do not know. `cargo test -p game-runtime notes` checks the file.

Logs are in `~/Library/Logs/Obelisk`, one folder per store. A file named `winedebug` at the root of an installed Voile runtime replaces Obelisk's default Wine debug channels, for example `err+all,+steamclient`.

## Project layout

```text
apps/macos/
  Obelisk.xcodeproj     Xcode project, generated from project.yml
  project.yml           XcodeGen definition
  Config/               Name, version, bundle identifier and signing
  Obelisk/
    App/                Lifecycle, app state, overlay and menu bar
    Bridge/             Swift side of the Rust core; Generated/ is written by the build
    DesignSystem/       Shared visual components
    Features/           Home, store libraries, game pages, settings, overlay
    Models/             Store accounts, downloads, games and Cloud saves
    Resources/          Assets and Localizable.xcstrings
  ObeliskTests/         Swift ↔ Rust integration tests
crates/
  obelisk-core/         Library cache, verification, publishing and the shared download engine
  obelisk-bridge/       UniFFI bridge between Swift and Rust
  game-runtime/         Installations, download queue, launches, Wine, Cloud sync
  cloud-vault/          Local archive of each account's save versions
  steam-native/         Host that runs Valve's Steam components for games
  storefronts/          steam-kit, epic-kit, gog-kit and xbox-kit: each store's protocols
packaging/              DMG layout and helper apps
scripts/                Build, run, test and release scripts
```

`CONTEXT.md` defines the words the code uses, such as Transfer, Game session or Reservation. Read it before changing how games install or launch.

The Steam, Epic Games and GOG protocols are implemented in Rust, from a study of public projects such as SteamKit, DepotDownloader, Legendary and Heroic. Obelisk runs none of them, nor SteamCMD. This repository redistributes neither the Steamworks SDK nor Wine.

The Xbox store is the exception. Its Microsoft account, licensing and package protocols are those of [Xodus](https://github.com/xodus-gaming/xodus), which `xbox-kit` links at the commit the workspace's `Cargo.toml` pins and reaches through its `upstream` module alone; the Store's collections and catalogs are read in `xbox-kit` itself. Xodus tags no release: moving the pin is a change to review like any other, with `upstream` the one module to follow its interfaces. `xal`, Xodus's fork of the Xbox Live authentication library, is pinned beside it at the commit Xodus builds with, and moves with it: an account's Microsoft tickets are bound to the device this Mac is to Microsoft, and Xbox Live takes them only in requests that device signs, which `xal` does. A fix that belongs in Xodus goes to Xodus, under its own contribution rules, which accept no AI-assisted change to that code.

An Xbox package comes from Microsoft's content servers over plain HTTP, as the Xbox app gets it. `xbox-kit` checks each page it reads against the digest the package's header gives of it, and a package's programs and data are encrypted with a key only the game's licence gives. The header's own signature is not checked yet, as Xodus does not check it either: until it is, the check tells a damaged download, not a forged package.

A running Xbox game asks its player's tickets of Obelisk through Voile's Xbox runtime, over a socket whose frames `xbox-kit`'s `play` module and voile-wine's `dlls/xgameruntime` both write. `cargo test -p xbox-kit -- --ignored live_the_runtime_of_voile` checks the two against each other, with no Microsoft account: it runs voile-wine's `voile/tests/xgameruntime-sign-in.c`, built with llvm-mingw as the program `OBELISK_XBOX_SIGN_IN` names, under the wine `WINE` names in the prefix of `WINEPREFIX`, with the network closed to it. Run it when either side of the socket changes. `live_the_public_catalog` reads the public PC Game Pass list and catalog the same way.

## Interface text and translations

The interface is in English, French, German, Italian, Japanese, Portuguese (Brazil), Simplified Chinese and Spanish. It follows the system language and falls back to English, unless the player picks a language in **Settings → Language**. That choice is saved as Obelisk's own `AppleLanguages`, as macOS's per-app language setting does, and applies when Obelisk restarts.

- Every text shown to the player lives in `apps/macos/Obelisk/Resources/Localizable.xcstrings` and is read through the `L10n` helper.
- Add a text in every language together: `LANGUAGES` in `scripts/verify-localization.py` lists them.
- Text that has to stay in code, such as technical diagnostics, is in English.
- `python3 scripts/verify-localization.py` checks the catalog and every key the code uses.
- The language picker lists every translation the app bundle contains. Each one needs its flag in `Assets.xcassets`, as an image set named `Flag-<country>` such as `Flag-jp`, taken from the same [Free Flat Flags](https://github.com/Zagrios/bs-manager/blob/chore/ressources/Img/free_flat_flags_227.zip) set as the others. A language several countries speak shows two flags split across the diagonal, as English shows the United States' and the United Kingdom's: `AppLanguage.countries` names them. Any other language shows the flag of the country it is spoken in most, as Japanese shows Japan's.

## Editing the Xcode project

After adding, moving or removing Swift files, or changing Xcode settings, install [XcodeGen](https://github.com/yonaskolb/XcodeGen) 2.46.0 or later and regenerate the project:

```sh
./scripts/generate-project.sh
```

Never edit the files in `Bridge/Generated`: `scripts/build-rust.sh` regenerates them. `Cargo.lock` pins the Rust dependencies.

The app's display name and version are in `apps/macos/Config/App.xcconfig`. The storage identifier, `com.zagrios.obelisk`, must stay the same when the app is renamed, or come with a migration.

## Releases

```sh
./scripts/build-dmg.sh
```

This builds the Release app, signs it with the Developer ID set as `DISTRIBUTION_CODE_SIGN_IDENTITY`, and creates `build/dist/Obelisk-<version>-arm64.dmg` with its SHA-256. It then notarizes and staples the disk image, with the notarytool keychain profile `obelisk-notary` (or `$OBELISK_NOTARY_PROFILE`), or the App Store Connect API key given by `OBELISK_NOTARY_KEY`, `OBELISK_NOTARY_KEY_ID` and `OBELISK_NOTARY_ISSUER`. `--no-notarize` skips that step for a local test.

To publish a version, set `MARKETING_VERSION` in `apps/macos/Config/App.xcconfig`, commit, and push a tag `v<version>`, such as `v0.2.0`. The Release workflow checks the tag against the app version, builds the notarized DMG and drafts the GitHub release with it.

Obelisk updates itself with [Sparkle](https://sparkle-project.org). It reads `appcast.xml` from the latest release, so players get a version only once its release is published. Publishing a release, or editing its notes afterwards, runs the Appcast workflow: it signs the DMG with the EdDSA key in the `SPARKLE_ED_PRIVATE_KEY` secret, turns the release notes into the HTML Sparkle shows, and attaches `appcast.xml`. The feed also lists the newest pre-release newer than that release, on Sparkle's beta channel, which only players who turn on **Beta versions** read. `scripts/write-appcast.sh` writes the same feed locally, with the key that `generate_keys --account zagrios` keeps in the login Keychain. The key's public half is `SUPublicEDKey` in `apps/macos/Config/Info.plist`. Without the private key, Obelisks already installed accept no new version, so keep a copy of it outside this Mac. Debug builds never update.

Betas are versions `X.Y.Z.beta<n>`, which Sparkle orders `0.6.2 < 0.6.3.beta1 < 0.6.3.beta2 < 0.6.3`; it ignores what follows a dash, so never `0.6.3-beta.1`. The Beta workflow makes them every two hours when `main` changed since the newest version published, release or beta, Markdown, `docs`, `.github`, `profiles.json` and `notes.json` aside (`scripts/beta.sh` names them): it builds the next beta with the Release workflow, without committing its version, publishes it at once as a pre-release with the commits since as notes, then runs Appcast, since a release the workflow's own token makes starts no workflow. The next beta continues the newest beta's version, else takes the patch after the newest release; set `MARKETING_VERSION` on `main` to a newer version, such as `0.7.0`, to start its betas. A deleted beta's number is never used again, since its tag stays, and a beta that failed is built again only once `main` changed, or when Beta is run by hand. A beta tag pushed by hand is drafted as a pre-release. Betas are never posted on Discord. A player who turns **Beta versions** off while running a beta goes back to the latest release as Obelisk quits: Sparkle never installs an older version, so Obelisk downloads that release, checks its EdDSA and code signatures and swaps the app itself (`ReleaseReturn.swift`). It does so only for a build whose own version names a beta, never below the newest release a feed ever listed, and a player who installs a beta without having chosen takes beta versions from then on.

## License

Obelisk is under the [GNU General Public License v3.0](LICENSE). By sending a contribution, you agree that it is shared under the same license.
