# The contract between Obelisk and Voile

Obelisk runs Windows games in a [Voile](https://github.com/Zagrios/Voile) runtime it downloads on its own: as a Windows game launches, it reads Voile's signed `voile-feed.json` and offers the player the newest release of its contract. The contract is everything Obelisk relies on inside a runtime. One number counts its changes, on both sides:

- Voile's `CONTRACT` file, which every release built from that commit carries in its `runtime.json`;
- `contract` in Obelisk's `crates/game-runtime/voile-release.json`.

Obelisk runs only the releases whose contract equals its own. A release older than `CONTRACT` counts as contract 1.

## When to raise it

Raise both numbers in the change that alters anything below, whichever repository it starts in. A fix inside the runtime that keeps all of it, such as a Wine, Linux engine, DXMT or Neptune fix, keeps the contract: players get it with the next published release.

An addition that Obelisk makes only when the player asked for it, and that a runtime without it ignores, keeps the contract too. `wsd --render-percent` is one: a Voile release that predates it ignores the argument and the game renders at all of the screen's pixels.

So does a part only one storefront's games need, when their launch looks for it first. Xbox games are the case: their launch refuses a release whose Wine has no `xgameruntime.dll`, and asks the player to update Voile. Such a release also predates everything else an Xbox game relies on, listed below, and no other game relies on any of it.

A release of a new contract reaches only the Obelisk builds of that contract. Older builds stay on the last release of theirs until Sparkle updates them.

## Optional Rosetta process rules, version 1

The presence of `lib/obelisk/process-v1/EpicGamesLauncher.exe` identifies the matching Wine implementation. A profile that needs the Epic parent or an Agility SDK checks for it before creating its prefix. Profiles with only image rules keep the original launch on earlier runtimes. Earlier Obelisk builds skip profiles with this unknown field.

- The Epic parent takes a checked absolute Windows executable path on Z: and the original arguments. It inherits the working directory, waits for the child and propagates its exit code. The receipt and the supervisor still name the original game program.
- With an Epic updater, the parent temporarily registers the Epic protocol in the game's Wine prefix if it has no handler. It accepts only `com.epicgames.launcher://apps/<app>?action=launch` for `WINE_OBELISK_EPIC_APP`. After the child exits, it allows one second for handoff and waits up to a minute for the image matching `WINE_OBELISK_EPIC_UPDATER`. A request creates an empty file at `WINE_OBELISK_EPIC_SIGNAL` in a private temporary directory. Following a successful exit, the supervisor can request one fresh launch plan for that same game, keeping one cloud session. It never uses the URL as a command or replays credentials.
- `WINE_OBELISK_PROCESSES` carries newline-separated rows of three tab-separated fields. The first field is a Windows image suffix starting with a backslash. The second is empty, `wined3d` or `dxmt`. The third is a space-separated list of simple switches. Wine applies the first case-insensitive match per image. A command line containing `--type=` receives no extra switches. An existing `-key=value` takes precedence over a default for the same key, even if the value differs. A backend affects only the matching process. Compatibility mode suppresses backend changes.
- `WINE_OBELISK_AGILITY` names a single absolute game image on Z: under D3DMetal. Only this process prefers the native D3D12 core and loads its adjacent `D3D12-REDIST/D3D12Core.dll` at startup.

These keys belong to the game session. They are reserved against overrides from the profile table. Wineboot and prerequisite installers run without them.

## Optional Epic overlay, version 1

Each compatible engine ships an empty `eos-overlay-v1` file in its runtime directory (the release root for Rosetta, `linux/` for Linux, `arm64/` for Mach9). Development builds follow the same layout.

For Epic Windows games, Obelisk checks the selected engine after the player accepts or skips a Voile update and again when preparing the Wine prefix. Without the file, the launch skips the overlay download and ignores any cached copy. On downgrade, Obelisk removes only the Wine registration it owns. The game can still launch.

## What it covers

### Paths inside a release

- `bin/wine`, `bin/wineserver`
- `runtime.json`, and its `version` field
- `lib/d3dmetal`, `lib/dxmt`: each graphics backend's DLLs, which `WINEDLLPATH_PREPEND` names and `wineboot` lays into prefixes
- `lib/external/D3DMetal.framework/D3DMetal`, `lib/external/libd3dshared.dylib`
- `lib/gstreamer-1.0`
- `share/wine/mono/wine-mono-*`: its folder name is recorded in each prefix, and a new one updates the prefix
- `steam/steamclient.dll`, `steam/steamclient64.dll`, copied into each prefix
- `linux/engine/fexdarwin-run`, `linux/engine/wsd`, `linux/engine/wsdctl`, `linux/engine/obelisk-input`, `linux/engine/run-with-timeout.sh`
- `linux/root`, the Linux guest's root, and `linux/wine`, bound at `/opt/wine`
- `linux/windows/{d3d11,dxgi,d3d12}.dll`, copied into the Linux engine's prefix on each launch
- `linux/wine/lib/wine/x86_64-windows/nptunix.dll`, copied into a Linux engine's prefix that lacks it; a launch refuses a runtime without it or without one of the three above
- `linux/steam/linux64`, Valve's Linux steamclient, bound at `/opt/steam`
- `linux/guest/steam-hostpid.so`, preloaded in the guest
- `linux/graphics/libexec/virgl_render_server`, `linux/graphics/dxmt-native.framework`
- `linux/graphics/x86_64/{bin/virgl_test_server, libexec/virgl_render_server, lib/libd3dmetal-native.dylib}`
- `lib/wine/x86_64-windows/xgameruntime.dll` and `linux/wine/lib/wine/x86_64-windows/xgameruntime.dll`, the Xbox runtime of each engine's Wine: an Xbox game's launch refuses a release without it

### Wine macOS ARM

An optional `arm64/` directory in the same release adds Mach9 to contract 1. Obelisk offers it on macOS 27 or newer when the selected Voile build contains it, except for Xbox games. Older releases still run their existing engines. A saved ARM choice keeps its own prefix if that engine becomes unavailable.

- `arm64/bin/wine` and `arm64/bin/wineserver` start through the original links into the signed `wine.app`. Its files stay unchanged.
- Mach9 uses Wine Mono from `share/wine/mono` at the root of the same Voile release. Obelisk sets the prefix’s Mono `RuntimePath` and installs the matching Windows support MSI. Moving to a new release with the same Mono version only changes the path.
- `arm64/steam` links to `../steam`. Obelisk places the Windows Steam bridge from `arm64/bridge/{aarch64-windows,i386-windows}/{lsteamclient.dll,steam.exe}` in system32 and syswow64. Mach9 finds `aarch64-unix/lsteamclient.so` through `WINEDLLPATH` pointing to `arm64/bridge`.
- `USER=crossover` gives the ARM prefix the same Windows account name that Cloud uses in the other engines.

### What Obelisk's Wine reads

On the macOS engine, the variables Obelisk sets and the Wine features they need:

- `WINEDLLPATH_PREPEND`, the backend folders searched before Wine's own
- `CX_ACTIVE_GRAPHICS_BACKEND`, `CX_APPLEGPTK_LIBD3DSHARED_PATH`, `CX_HIDE_BUILTIN_VERSION_RESOURCES`
- `D3DMETAL_FRAMEWORK_PATH`, `D3DM_SUPPORT_DXR`
- `GST_PLUGIN_SYSTEM_PATH`, `GST_REGISTRY`
- `WINEMSYNC`, `WINE_LARGE_ADDRESS_AWARE`, `ROSETTA_ADVERTISE_AVX`, `DOTNET_EnableWriteXorExecute`
- `WINE_OBELISK_INPUT_SOCKET`, which Voile's Obelisk input bus reads
- the DLL overrides Obelisk sets: `mscoree`, `mshtml`, `winemenubuilder.exe`

In the Linux engine's guest:

- `WINEARCH`, `WINEDLLOVERRIDES` with `d3d11,dxgi,d3d12=n`
- `VTEST_SOCKET_NAME`, `NPT_DEBUG`, `LD_PRELOAD`

On either engine, for an Xbox game alone, each a path as the unix side of that engine's Wine sees it:

- `WINE_OBELISK_XBOX_SOCKET`, the Unix socket where the Xbox runtime asks the Game session the player's Microsoft account tickets, in xodus-service's protocol
- `WINE_OBELISK_SEALED`, the game's installation, and `WINE_OBELISK_UNSEALED`, the folder that holds the plain bytes of its sealed programs at the same relative paths: Wine opens the second wherever a program names a file of the first that it holds

### The Linux engine's launch

`crates/game-runtime/src/wine/linux_engine/launch.sh`, built into Obelisk, assembles a launch from the runtime. Its contract covers:

- the `FEXDARWIN_LKD`, `FEXDARWIN_ROOT`, `FEXDARWIN_ROOT_RO`, `FEXDARWIN_SUPERVISOR_PID` and `FEXDARWIN_BIND` variables, and `fexdarwin-run --cwd`
- `wsd --dir`, and the bundle `wsd` is copied into
- `virgl_test_server --no-virgl --no-fork --multi-clients --socket-path`, with `RENDER_SERVER_EXEC_PATH`, `NPT_BACKEND`, `NPT_{D3D11,DXGI,D3D12}_LIBRARY_PATH` and `DMN_RESIDENCY_SET`
- the render server's `--obelisk-translate`
- `obelisk-input --dir`, and the `wsd.sock`, `vtest.sock` and `input.sock` sockets it waits for
- `wineserver -p0` and `wineserver -w`
- `--bind /run/obelisk-session=<folder>`, the folder an Xbox Game session shares with its game: the guest reads the unsealed programs there and connects to the socket it holds

### Optional USB controller modes

On Wine Linux, the player can choose how a game sees a DualSense Edge connected over USB. The launcher sets `OBELISK_CONTROLLER_MODE` only for that installation's `obelisk-input` process. The value `usb-edge` requests the Edge identity and `dualsense` requests the standard DualSense identity. Both require a runtime with matching USB support in its input service and Wine bus.

The default leaves the variable unset and keeps Xbox input. The launcher discards inherited values, profiles cannot set the variable, and macOS engines never request a USB mode. A stock runtime ignores the variable and keeps its usual input service.

### The Steam bridge

- Voile's ntdll sends the exports of `steamclient(64).dll` to lsteamclient.
- On macOS, lsteamclient loads the matching slice of Obelisk's `steamclient.dylib` (Intel on Rosetta, ARM64 on Mach9) from `STEAM_COMPAT_CLIENT_INSTALL_PATH`.
- `steam.exe` starts the game, which gets `SteamAppId`, `SteamGameId` and `SteamOS`.
- In the Linux engine, `~/.steam/sdk64` leads to `/opt/steam/linux64`.

### The game overlay

- Voile's Wine posts the distributed notification `com.zagrios.obelisk.overlayKey`, with its `pid`, for a Shift-Tab it gets while its game has the displays captured.
- Obelisk keeps the state of the Darwin notification `com.zagrios.obelisk.overlay` while it runs: its own process in the high 32 bits and, in the low 32 bits, the process of the game's application its overlay covers, zero for none. Voile's window drivers read it as their game loses the keyboard: they leave a covered game in the foreground and in view, and `obelisk-input` shows it its gamepads at rest. Obelisk posts the notification when the overlay closes and its game stays behind another application.

Neither side needs the other's part, so both keep the contract. A runtime that predates the state puts the game in the background, as for any application. A runtime that finds no state gives the captured displays back before it tells of Shift-Tab, as an Obelisk that predates it has to become the active application.

## Releasing across a change

1. In Voile, raise `CONTRACT`, then run the Release workflow and publish the release. The Feed workflow offers it, and Obelisk builds of the old contract ignore it.
2. In Obelisk, raise `contract` in `voile-release.json` with the change that needs it, then tag a release. Its workflow pins the newest Voile release of the new contract with `scripts/pin-voile.sh`, and refuses to build when there is none.
3. Sparkle brings players the new Obelisk, which moves them to the new release.

## The feed

`voile-feed.json` lives on Voile's `main`, newest release first:

```json
{
  "format": 1,
  "releases": [
    {
      "version": "v26.3.0-16",
      "contract": 1,
      "published": "2026-10-21",
      "url": "https://github.com/Zagrios/Voile/releases/download/v26.3.0-16/voile-v26.3.0-16.tar.xz",
      "size": 431204816,
      "sha256": "…",
      "notes": "### Fixes\n\n- …"
    }
  ]
}
```

Voile's Feed workflow writes a release's entry when the release is published, from its assets, its notes and its commit's `CONTRACT`. Obelisk shows the notes, Markdown as GitHub shows them, of each release newer than the player's before they take one; run the workflow again with the version after editing a release's notes. Entries written before notes were added have none. It then signs the file with Ed25519 into `voile-feed.json.sig`, the base64 of the signature. Obelisk checks it with the public key in `crates/game-runtime/src/voile/feed.rs`, which Voile's `scripts/feed-key.sh` made; it ignores a feed whose signature does not hold, or of another `format`, and goes on with the last one it checked.

To withdraw a release, run the Feed workflow from Voile's Actions tab with its version and a reason. The entry stays, with `withdrawn`: Obelisk no longer runs that release, downloads the newest one left on the next launch, and removes the withdrawn one once no game runs. Running the workflow again with an empty reason puts the release back.

## A game that needs a release

A game profile in `crates/game-runtime/profiles.json` can name the oldest release its game runs in, with `minimum_voile`. It is a floor, not a pin: the game runs in the newest release installed, as every game does. Every Windows game's launch that finds a newer release asks the player first: they take it, and it downloads before the game starts, or skip it, and the game starts with the release in place; the next launch asks again. Only when the release in place is older than the game's `minimum_voile` can it not be skipped: the player takes it, or closes the question, which stops the launch.
