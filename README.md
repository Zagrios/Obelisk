<a name="readme-top"></a>

<div align="center">
  <img src="assets/readme/icon.png" alt="Obelisk icon" width="200" height="200">
  <h1>Obelisk</h1>
  <p>
    One launcher for every store.<br>
    Download, update and play your games from one app.
  </p>
  <p>
    <a href="https://getobelisk.app"><b>Website</b></a>
    ·
    <a href="https://github.com/Zagrios/obelisk/releases/latest"><b>Download</b></a>
    ·
    <a href="https://discord.gg/h5a7F4rZ6f">Discord</a>
    ·
    <a href="https://github.com/Zagrios/obelisk/issues/new?template=bug_report.yml">Report a bug</a>
    ·
    <a href="https://github.com/Zagrios/obelisk/issues/new?template=feature_request.yml">Request a feature</a>
  </p>
  <p>
    <a href="https://github.com/Zagrios/obelisk/releases/latest"><img src="https://img.shields.io/github/v/release/Zagrios/obelisk?style=for-the-badge&label=version" alt="Latest version"></a>
    <a href="https://github.com/Zagrios/obelisk/releases"><img src="https://img.shields.io/github/downloads/Zagrios/obelisk/total?style=for-the-badge" alt="Downloads"></a>
    <img src="https://img.shields.io/badge/macOS-26.4%2B-000000?style=for-the-badge&logo=apple&logoColor=white" alt="macOS 26.4 or later">
    <img src="https://img.shields.io/badge/Apple%20silicon-only-000000?style=for-the-badge" alt="Apple silicon only">
    <a href="LICENSE"><img src="https://img.shields.io/github/license/Zagrios/obelisk?style=for-the-badge" alt="License: GPL-3.0"></a>
  </p>
</div>

<p align="center">
  <a href="https://getobelisk.app"><img src="assets/readme/macbook.png" alt="Obelisk's Home on a MacBook Pro: Rocket League, the recently played games and the games installed on this Mac" width="800"></a>
</p>

## Contents

- [What is Obelisk?](#what-is-obelisk)
- [Requirements](#requirements)
- [Installation](#installation)
- [Getting started](#getting-started)
- [Features](#features)
- [Store support](#store-support)
- [Windows games](#windows-games)
- [Performance](#performance)
- [How games run](#how-games-run)
- [Privacy](#privacy)
- [Known limitations](#known-limitations)
- [FAQ](#faq)
- [Support](#support)
- [Credits](#credits)
- [Contributing](#contributing)
- [License](#license)

## What is Obelisk?

Obelisk is a free game launcher for Macs with Apple silicon. Sign in with your Steam, Epic Games, GOG and Xbox accounts, and every game you own shows up in one library, ready to download and play.

Windows games play too. Obelisk sets everything up for you: no bottles to create, no Wine to configure, no launcher to install. Click **Download**, then **Play**.

- **One library.** Every store in one place, with search across all of them, your recently played games and what is installed on this Mac.
- **No other launcher needed.** Steam, the Epic Games Launcher, GOG Galaxy and the Xbox app do not need to be installed. Obelisk downloads, updates and launches games itself.
- **Windows games without setup.** Windows versions run through [Voile](https://github.com/Zagrios/voile), Obelisk's Windows runtime, which Obelisk installs and keeps up to date on its own.
- **Know how a game runs before you play.** A game's page shows the compatibility rating other players gave it out of five.
- **Your saves follow you.** Steam and Epic Cloud saves sync before you play and after you quit.
- **Your friends are here.** See who is online and what they play, chat with Steam friends, and invite them or join their games.
- **Made for the Mac.** A native macOS app, made with SwiftUI.

## Requirements

- A Mac with Apple silicon (M1 or later). Intel Macs are not supported.
- macOS Tahoe 26.4 or later.
- Rosetta, for the default Windows engine and games that use Intel components. If it is missing, Obelisk asks macOS to install it the first time a game needs it.
- Disk space for your games. The first Windows game also downloads [Voile](https://github.com/Zagrios/voile), a few hundred MB, once.

## Installation

1. Download `Obelisk-<version>-arm64.dmg` from the [latest release](https://github.com/Zagrios/obelisk/releases/latest).
2. Open the disk image and drag **Obelisk** onto **Applications**.
3. Open Obelisk from your Applications folder.

Obelisk is signed and notarized by Apple, so it opens without a security warning.

**Updating Obelisk:** Obelisk looks for a new version by itself. It downloads it in the background and installs it the next time you quit Obelisk. If you rarely do, it offers the new version in a window after a while. **Check for Updates…** in the Obelisk menu looks right away, and **Settings → Updates** lets Obelisk ask before downloading instead. **Beta versions**, in the same place, also gets the pre-releases of Obelisk and of the Voile engine, whichever version is newest. Turned off, Obelisk goes back to its latest release when you quit it, and Voile at the next Windows game launch. Your games, saves and sign-ins stay where they are.

## Getting started

<img src="https://github.com/user-attachments/assets/432d27ea-de67-4132-bf00-a3d2810847d8" />

1. Open Obelisk. The **Home** page offers to sign in to each store.
2. Sign in to the stores you use:
   - **Steam:** scan the QR code with the Steam mobile app, or enter your account name and password, then confirm with Steam Guard.
   - **Epic Games** and **GOG:** a window shows the store's own sign-in page. Sign in there, and Obelisk takes over once you are done.
   - **Xbox:** a window shows Microsoft's own sign-in page. The first sign-in adds this Mac to the devices of your Microsoft account, as a Windows PC is added: Microsoft issues a game's licence to a device. You can remove it at any time on [account.microsoft.com/devices](https://account.microsoft.com/devices).
3. Keep **Remember me** on to stay signed in. Obelisk stores the session in your macOS Keychain, never your password.
4. Open a game and choose **Download**. Once it is installed, choose **Play**.

## Features

### Library

<img src="https://github.com/user-attachments/assets/ce35c3c8-c9de-4fb3-ae14-8b4431ba06af" />

- **Home** shows your last game, your recently played games and the games installed on this Mac, and searches all your libraries at once.
- Each store has its own library with cover art, sorted by last played, name or playtime, and filtered to installed games, games compatible with macOS or games you have already played.
- **Other** holds the games and applications you add yourself from outside any store, such as osu!: a Mac application, a Windows program, or a Windows installer (`.exe` or `.msi`) that Obelisk runs first in its own Windows environment, before keeping the program it installed. Each one shows its icon until you choose a cover and a banner for it, Obelisk counts its playtime, and Home shows them beside your stores' games.
- A game's page shows your playtime, when you last played, its size, its achievements, its news on Steam and its details on Epic Games, GOG and Xbox.
- See the game's **Compatibility** rating under Play. Learn [how games run](#how-games-run).

### Steam Workshop

Open **Workshop** on a Steam game’s page to browse or search items and manage subscriptions. Subscribing updates Steam; downloading makes that revision available on this Mac. A failed update keeps the previous download. Retry the same revision without subscribing again. Removing a subscription only affects the selected account. A downloaded item may still need to be enabled in the game.

MCP clients can follow the game’s `workshop` link to `items?query=map&page=1`, `subscriptions`, and `items/{publishedFileId}/content`.

### Downloads and updates

- **Download** prefers the Mac version when it runs natively on Apple silicon. Otherwise, Obelisk downloads the Windows version if available. When both versions are offered, use the arrow on the button to choose one, then click **Download**.
- Each additional installation has a card beside the game's cover. Click a card to switch versions or platforms. Click **+** to open **Versions** and install another one alongside it.
- Downloads wait in one queue, whatever their store, and run one at a time. The **downloads** button above Settings in the sidebar shows the download speed and lets you pause, resume, reorder or remove each download.
- An interrupted download resumes where it stopped, even after quitting Obelisk.
- To keep downloads from using your whole connection, limit their speed with **Download settings** in **Settings → Games**. The limit applies at once, whatever the store. The same row chooses whether speeds read in bytes or in megabits per second.
- Games update automatically when a new version comes out. Updates wait while you play. To update only when you launch a game, turn off **Update games automatically** in **Settings → Games**.
- You can play an installed game while another one downloads.
- **Verify game files**, in the gear menu next to the **Play** button, repairs missing or damaged files. **Uninstall** is in the same menu.

<img src="assets/readme/downloads.jpg">

### Cloud saves

- Steam and Epic Games Cloud saves sync before a game starts and after it quits.
- If your saves on this Mac and in the Cloud differ, Obelisk asks which version to keep. It never overwrites one side silently.
- A game's page shows when its saves last synced, with **Sync now** when something is waiting to be sent.

### Friends, chat and invitations

- The account menu of Steam and Epic Games opens your friends list: who is online, away or playing, and which game.
- Steam friends can chat with you in Obelisk, and you can invite them to the game you are playing.
- When a Steam friend invites you, Obelisk shows a notification. Choose **Join Game** to start the game and join them. You can also right-click a friend who is playing to join their game.
- While Obelisk is open, your Steam friends see you as online.

### In-game overlay

Press **Shift+Tab** during a game to open the overlay without leaving it; Settings lets you pick other keys. It shows your friends, the game's achievements, its store page and the invitations you received. Steam games can also ask you there to authorize an in-game purchase.

<img src="https://github.com/user-attachments/assets/77b7c3f4-f817-4640-be39-c06bd8f6d4c0" />


### Model Context Protocol

Open **Settings → MCP server** to let a client control Obelisk. The server is off by default. Set a Bearer token (or use **Generate and copy**), then turn on **Allow connections**. The default address is `http://127.0.0.1:8765/mcp`. Use **Apply** after editing the host, port or authentication. Anyone who can reach the server can control Obelisk if you turn off **Require token**. Use a trusted network; the endpoint uses plain HTTP.

Use a Streamable HTTP client for MCP `2026-07-28`. Start with `inspect` on `obelisk://` and follow the returned links. A resource lists the actions available now and the arguments they take. Call `perform` with its `uri`, `action` and `arguments`. For example, `obelisk://stores/steam/accounts/{account}/games/{game}/installations` addresses one account’s copies even when you switch tabs. Closing the listener leaves running games alone.

### Controllers

Gamepads work in Windows games, which see them as Xbox controllers. Mac games use macOS's own controller support.

Some controllers, such as the Steam Controller, get full support once Obelisk is allowed in **System Settings → Privacy & Security → Input Monitoring**.

## Store support

|                           | Steam | Epic Games | GOG | Xbox |
| ------------------------- | :---: | :--------: | :-: | :--: |
| Mac games                 |  ✅   |     ✅     | ✅  | (none exist) |
| Windows games             |  ✅   |     ✅     | ✅  | ✅ (see [Known limitations](#known-limitations)) |
| PC Game Pass              |       |            |     |  ✅  |
| Automatic updates         |  ✅   |     ✅     | ✅  |  ✅  |
| Cloud saves               |  ✅   |     ✅     | ❌  |  ❌  |
| Achievements              |  ✅   |     ✅     | ✅  |  ❌  |
| Friends list              |  ✅   |     ✅     | ❌  |  ❌  |
| Chat and invitations      |  ✅   |     ❌ (in game)     | ❌ (in game)  |  ❌  |
| In-game overlay           |  ✅   |     ✅     | ✅  |  ✅  |

Support for more stores is planned in the near future.

## Windows games

When a game has no Mac version, Obelisk installs its Windows version and runs it through [Voile](https://github.com/Zagrios/voile), a Windows runtime built on Wine, the same kind of technology as CrossOver and Steam's Proton. You do not need to do anything:

- Obelisk downloads [Voile](https://github.com/Zagrios/voile) with your first Windows game and keeps it up to date.
- Each Windows game gets its own Windows environment. Uninstalling the game deletes it, after its Cloud saves are safe.
- The software a game needs, such as DirectX or Visual C++, installs by itself before its first launch.
- Direct3D 10, 11 and 12 games draw with Metal: 64-bit games through Apple's D3DMetal, 32-bit games through DXMT.
- **Wine macOS ARM** is an experimental engine for macOS 27 or later. When your Voile release includes [Mach9](https://github.com/athei/mach9), you can choose it in a game's Launch Settings to run Windows games without Rosetta. Each engine keeps a separate Windows profile, so local saves may differ when you switch. Xbox games use the other engines.
- A Windows game's **Launch Settings**, in the gear menu of its page, add arguments to its command line and choose the engine that runs it and what draws its Direct3D: D3DMetal or DXMT. On D3DMetal, ray tracing can be turned off for a game that renders wrongly with it. Metal's performance HUD can show the frame rate over the game. On the Linux engine, a game can render at any share of the Retina screen's pixels, from 1 % to Native: fewer pixels, more FPS, and macOS scales the picture up. DLSS is not supported yet. A **Frame rate limit** saves battery and heat, **Low input delay** queues one frame instead of up to three (Rosetta's DXMT and the Linux engine), and **Scroll speed** sets how far the wheel scrolls. On Rosetta's Wine, **OpenGL (compatibility)** starts DirectX 10 and 11 games neither backend runs, **Classic resolutions** such as 800×600 suit older games, DXMT can upscale through **MetalFX**, and each game starts from its own app bundle so macOS's **Game Mode** applies.


**Anti-cheat:** We already run games whose anti-cheat supports Linux, such as **Rocket League** and **ELDEN RING**, and more are coming. We are currently working on BattlEye support, and still studying how to run games whose anti-cheat only supports Windows, such as Easy Anti-Cheat on Windows, or works at a lower level of the system. We never modify or bypass an anti-cheat, so every game runs fully legitimately.

We cannot test every game that exists. If a game does not work well, or does not work at all, please [open an issue](#support).

## Performance

Performance and compatibility are our priority. If a tool slows a game down or keeps it from running, we change it. If no tool does the job, we write our own, down to the layers that draw the game. All of it is open source.

We wrote these from scratch:

- [Voile](https://github.com/Zagrios/voile), the Windows runtime Obelisk installs. It builds every piece below from pinned sources and ships them in one release.
- [voile-lkd](https://github.com/Zagrios/voile-lkd), the Linux engine behind games whose anti-cheat supports Linux, such as Rocket League and ELDEN RING. It runs x86-64 Linux programs as native macOS processes, with no virtual machine:
  - LKD implements about 375 Linux system calls on top of macOS.
  - fexdarwin runs the game's x86-64 code, translated to arm64 by FEX.
  - wsd opens the game's windows and shows its frames with Metal, without copying them.
  - obelisk-input serves your gamepads to both of Voile's engines.

We forked and changed these:

- [voile-wine](https://github.com/Zagrios/voile-wine), CrossOver's open-source Wine with fixes from Proton's Wine and our own, for Steam, gamepads, fullscreen windows and audio. It also holds the drivers that connect Wine to the Linux engine.
- [FEX](https://github.com/Zagrios/FEX), FEX-Emu's x86-64 translator, ported to run inside a macOS process.
- [DXMT](https://github.com/Zagrios/dxmt), 3Shain's Direct3D 10 and 11 on Metal. Our fork adds the native backend of UTM's fork and a fix of our own, so the Linux engine can render with it.
- [Neptune](https://github.com/Zagrios/neptune), UTM's Direct3D 11 and 12 driver for virtual machines, adapted to run in Wine on voile-lkd. It hands each Direct3D call to a render server on macOS, which draws it with DXMT or D3DMetal.

If a game runs worse in Obelisk than in another app on the same Mac, [tell us](#support). We treat that as a bug.

## How games run

A game's **Compatibility** score is the average of players' ratings from 1 to 5 for that store and build (Windows or Mac). Click **Compatibility** to read individual ratings and comments, newest first. Click a player's configuration to see their launch settings and software versions. [getobelisk.app](https://getobelisk.app/#performance) also shows averages for each Apple chip.

For an installed Windows game, a green checkmark and **Current profile** identify ratings that match your launch settings. Click **Apply profile** on another rating to compare its settings with yours. Confirm to use them the next time you launch the game. The launch arguments shown in the comparison replace your custom arguments. If no arguments appear in the comparison, yours stay unchanged. Obelisk skips unknown switches and commands such as `-exec` and never imports store or built-in profile arguments.

Obelisk asks how well a game ran after your first session and whenever the launch settings or Voile version change. If you last gave the game one star, a change in the Obelisk version also triggers the question after your next session.

Choose a star from 1 (won't start) to 5 (runs perfectly), add an optional comment of up to 400 characters and click **Send**. Selecting one star also offers **SOS** to review and send game logs in a separate bug report. Sending a rating never sends logs. You can dismiss the question and use **Rate** or **Edit rating** in the compatibility list later. Added programs are excluded.

Turn off **Ask for compatibility ratings** in **Settings → Games** to skip these questions. You can still read and send ratings from a game's page.

## Privacy

Obelisk has no account of its own and does not track what you do in it. It talks to Steam, Epic Games, GOG and Microsoft to sign you in and get your games, to getobelisk.app for [how games run](#how-games-run) and for the bug reports you send, and to GitHub to look for a new version of Obelisk.

- **Compatibility ratings.** Closing a game sends nothing to getobelisk.app. Choosing **Send** publishes the rating, optional comment, game name, store and game ID, build platform, Mac chip, macOS, Obelisk and Voile versions, and the launch settings used by the game. This includes filtered profile and custom arguments. Obelisk excludes storefront arguments and environment variables. The filter can miss sensitive data. Check the preview and comment for personal details before sending.
- **Editing a rating.** Obelisk keeps the last configuration and your submitted review locally. A random key specific to that game, store and build lets this copy of Obelisk replace your vote. The service stores a hash of the key.
- **Reading ratings.** Obelisk automatically fetches one table for all games at most once an hour. If the request fails, you can retry it from the ratings list. The request does not name the games in your library. Opening the list for a rated game requests its reviews by store, game ID and build. Obelisk reuses the most recent list for five minutes.
- **Bug reports.** Obelisk sends one only when you send it yourself, from **SOS** on a game's page or **I found a bug** in **Settings → Help**. It holds what you wrote, the contact you gave if any, your Mac's chip, model and macOS version, and the versions of Obelisk and Voile. With **Attach logs** on, it adds the files the sheet lists: the game's logs, Obelisk's log from the last hour and recent crash reports. Obelisk removes your user name from file paths and the device identifiers macOS writes in crash reports. getobelisk.app passes the report to a private channel of Obelisk's Discord server and keeps nothing.

## Known limitations

- Other: Windows programs and packages built for ARM, and Mac applications built only for Intel Macs, are not supported yet. Games added there do not show in the in-game overlay yet.
- Steam: Beta branches are not available yet.
- GOG: Cloud saves, friends and GOG Galaxy's online features are not available yet. Games only offered in GOG's older download format cannot be installed yet.
- Xbox: this store is new, and many of its games do not start yet. Voile's Xbox runtime answers only part of what a game may ask of Xbox, so a game may stop at its first screen. Only the games the Microsoft Store packages for PC in its MSIXVC format appear: older Microsoft Store games, games in the newer MSIXVC2 format, and games that start through their publisher's own launcher, such as EA's or Ubisoft's, cannot be installed yet. Cloud saves, playtime, achievements in Obelisk and friends are not available yet. An edition that bundles games, such as a game with its expansions, appears as the games it bundles. With PC Game Pass or Game Pass Ultimate, the library lists every PC Game Pass game Obelisk can install; another subscription's games are those your account already claimed. A game you hold through a subscription plays for as long as the subscription includes it.
- Games whose anti-cheat does not accept Wine or Linux do not run yet (see [Windows games](#windows-games)).

## FAQ

<details>
<summary><b>Do I need Steam, the Epic Games Launcher, GOG Galaxy or the Xbox app installed?</b></summary>
<br>
No. Obelisk talks to the stores directly. It downloads, updates and launches games without them.
</details>

<details>
<summary><b>Is my password safe?</b></summary>
<br>
Obelisk never saves your password. Your Steam password goes to Steam to sign in and is then forgotten. Epic Games, GOG and Microsoft passwords are typed on their own websites, which Obelisk never reads. With <b>Remember me</b> on, only the session is kept, in your macOS Keychain.
</details>

<details>
<summary><b>Where are my games installed?</b></summary>
<br>
In <code>~/Library/Application Support/com.zagrios.obelisk/Games</code> unless you chose another folder, such as one on an external disk, in <b>Settings → Storage → Games folder</b>. Its <b>Show in Finder</b> button opens the folder.
</details>

<details>
<summary><b>Can I play while something downloads?</b></summary>
<br>
Yes. Any installed game launches while others download. Automatic updates pause while you play and resume afterwards.
</details>

<details>
<summary><b>What happens if I quit Obelisk while playing?</b></summary>
<br>
Closing Obelisk's window keeps the game running, and Obelisk stays in the menu bar. Quitting Obelisk stops the game, after syncing its Cloud saves.
</details>

<details>
<summary><b>Will a game run well on my Mac?</b></summary>
<br>
Check the <b>Compatibility</b> rating on its page in Obelisk, or look up ratings for your Mac’s chip on <a href="https://getobelisk.app/#performance">getobelisk.app</a>.
</details>

<details>
<summary><b>Does Obelisk collect data about me?</b></summary>
<br>
Compatibility ratings and bug reports are optional. Obelisk only submits them when you choose Send. See <a href="#privacy">Privacy</a>.
</details>

<details>
<summary><b>Is Obelisk free?</b></summary>
<br>
Yes. Obelisk is free, and you only play games you own.
</details>

<details>
<summary><b>How do I remove Obelisk completely?</b></summary>
<br>
Deleting the app alone leaves your games and settings on the Mac. To remove everything:

1. Quit Obelisk and move it from Applications to the Trash.
2. In Finder, choose **Go → Go to Folder…**, enter `~/Library`, and delete:
   - `Application Support/com.zagrios.obelisk`: your games, their Windows environments and [Voile](https://github.com/Zagrios/voile),
   - `Caches/com.zagrios.obelisk`, `HTTPStorages/com.zagrios.obelisk` and `WebKit/com.zagrios.obelisk`,
   - `Preferences/com.zagrios.obelisk.plist`,
   - `Logs/Obelisk`.
3. In the Keychain Access app, delete the items named `com.zagrios.obelisk.steam`, `com.zagrios.obelisk.epic`, `com.zagrios.obelisk.gog` and `com.zagrios.obelisk.xbox`.
</details>

## Support

Found a bug or a game that does not work? The quickest way to tell us is from Obelisk: press **SOS** on the game's page, or **I found a bug** in **Settings → Help** for a problem with Obelisk itself. Say what happened, keep **Attach logs** on and send. Obelisk then shows a code. Mention it on [Discord](https://discord.gg/h5a7F4rZ6f), or press **Open a GitHub issue** to get GitHub's bug form with your report already filled in.

You can also [open an issue](https://github.com/Zagrios/obelisk/issues/new?template=bug_report.yml) yourself. The form asks for your Mac, its macOS version, your Obelisk version (shown in **Settings**) and what happened.

Have an idea? [Request a feature](https://github.com/Zagrios/obelisk/issues/new?template=feature_request.yml), or press **Request a feature** in **Settings → Help**.

Logs help a lot. They are in `~/Library/Logs/Obelisk` (Finder: **Go → Go to Folder…**). Attach the ones of the game you tried, after checking they show nothing you want to keep private. A Windows game's log starts with a line that says how Obelisk ran it: its engine, graphics backend, [Voile](https://github.com/Zagrios/voile) release and the launch arguments you added.

Enjoying Obelisk? Star the repository: it helps other Mac players find it.

## Credits

Obelisk is developed by [Zagrios](https://github.com/Zagrios)

It builds on the work of many open-source projects, without which Windows games could not run on a Mac:

- [Wine](https://www.winehq.org) and [CrossOver](https://www.codeweavers.com/crossover)'s open-source Wine by CodeWeavers, the base of [voile-wine](https://github.com/Zagrios/voile-wine).
- [Proton](https://github.com/ValveSoftware/Proton) by Valve, whose Steam bridge connects Windows games to Steam.
- Apple's [Game Porting Toolkit](https://developer.apple.com/games/game-porting-toolkit/) and its D3DMetal, and [DXMT](https://github.com/3Shain/dxmt), which draw Direct3D with Metal.
- [FEX](https://github.com/FEX-Emu/FEX), and [UTM](https://github.com/utmapp/UTM)'s Neptune and virglrenderer, which power parts of the Linux engine.
- [SDL](https://github.com/libsdl-org/SDL), for gamepads, and [Wine Mono](https://gitlab.winehq.org/mono/wine-mono), for .NET games.
- [Xodus](https://github.com/xodus-gaming/xodus), which signs you in to Xbox, asks your games' licences and reads their packages, and its Xbox runtime for Wine.

Obelisk is not affiliated with or endorsed by Valve, Epic Games, GOG, Microsoft or Apple. Steam, Epic Games, GOG, Xbox and the games shown are trademarks of their respective owners.

## Contributing

Want to build Obelisk from source or help with its development? Read the [contributing guide](CONTRIBUTING.md).

<div align="right">

[Back to top](#readme-top)

</div>
