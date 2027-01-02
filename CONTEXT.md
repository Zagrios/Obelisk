# Obelisk

Obelisk manages games owned through storefront accounts, including their installation and launch.

## Language

**Transfer**:
One account-scoped attempt to install, verify or repair a game's files. Its lifetime includes the remaining disk work after cancellation; verified reusable data can survive for a later attempt.

**Installation receipt**:
A record identifying a game installation whose required files were successfully installed. Partial download data is not an installation receipt.

**Offer**:
What a storefront says Obelisk can install of one game, with Steam's language, before any folder is chosen. The storefront picks its build as the Transfer starts: the Mac build when its game runs natively on Apple silicon, as its program's first bytes tell, else the Windows build. A Mac build its storefront refuses, or that holds what Obelisk cannot install, gives way to the Windows build like one whose game does not run natively; a failure that may pass, such as an outage, stops the Transfer instead. Until a download found that a Mac build's game does not run natively, the game's page shows the Mac build. A Mac build without an arm64 slice, Intel or 32-bit, is never installed, nor launched. Where the storefront offers both builds, the player chooses one on the game's page, and may install each beside the other: the Windows build is then taken without reading the Mac build, for a game whose Mac build its publisher left behind. A Mac build chosen there that the pick refuses installs nothing, nor leaves anything to resume: its Transfer fails, and the page then shows the Windows build, as for a game whose Mac build does not run natively. Of two installed builds, the library and an invitation play the one last played, and the page starts on it. A new installation starts from an offer, of the current Version unless the player chose another; an installed game launches, updates and uninstalls from its Installation receipt alone.
_Avoid_: download request, install target

**Platform**:
Which of a game's builds a Transfer installs, picked by the storefront as it starts unless the player chose the Windows build, or an Installation receipt records: the Mac build, which runs natively, or the Windows build, which runs in Wine. Each storefront spells it its own way in its requests, receipts and folder names; Obelisk names it one way everywhere else. Xbox's Store serves a Windows build alone.
_Avoid_: OS, os list (Steam's declared platforms, Linux included), macos/osx/Mac as values

**Version**:
Which of a game's builds over time an installation holds, beside its Platform: the storefront's current one, which every player gets; a branch its publisher opened, such as a Steam beta or a GOG branch, whose newest build it follows; or a past build GOG still lists, which it keeps as it is. Steam serves each branch's newest build alone, and Obelisk installs no branch whose files need a password yet; Epic and the Xbox Store serve their current version alone. A version installs beside the game's others, in a folder of its own, with its own Wine prefix and launch settings, from the Versions sheet its page opens: the gear beside its Download button, or the last card over its artwork. A branch updates as the current version does, within its branch; a past build never updates, and its storefront is never asked. The page shows one version of the build it shows, the cover naming it once there are several: the one whose files download, else the one its player chose among the cards over its artwork, else the one last played; the library and an invitation play the installation last played.
_Avoid_: beta (one kind of branch), channel, release (Obelisk's own)

**Games folder**:
Where Obelisk installs games: its own folder in its library until the player chooses another, such as one on an external disk, inside which Obelisk makes its own. Choosing one moves every installation there, one at a time in the download queue: a game cannot launch while it moves, the others can, and a move the player stops leaves its game where it was. Wine prefixes, launch settings and the Cloud archive stay in the library. An installation whose disk is not connected shows as not installed until the disk comes back.
_Avoid_: library folder (Obelisk's own data), install location

**Receipt book**:
The Installation receipts one storefront account keeps, in a file of its own. Those of installations whose disk is connected show; those whose disk is not stay in the file, hidden, until it comes back. Beside them, in a second file, it keeps the records of new installations whose Transfer has not succeeded; these are not Installation receipts. A change to it, such as a finished Transfer, a move or an uninstall, applies to the receipts as they are when it happens, never as they were when the action began. It also holds the installations the account's Neighbours hold, of the games its library lists. When the library or Games folder changes or a disk returns, Obelisk can recover a missing receipt from a completed Transfer in that folder. The account must list the game and a recovered installation needs verification before play.
_Avoid_: installation list

**Neighbours**:
The accounts of one storefront signed in at once, which share its installations: a game two of them own is installed once, in one folder, with one Wine prefix and one set of launch settings. Each keeps a receipt of it in its own Receipt book, taken from the one that installed it as soon as its library lists the game, so the game shows installed for both and stays so once the other signs out. What one does to the installation, a Transfer started or finished, a move, it tells the others, whose receipts follow at once; an automatic update one of them started is the storefront's one try until the next update check. An uninstall removes it for all of them: each one's Cloud archive takes its saves before the files go, and a failure of any keeps the game. Home shows such a game once, for the account that played it last.
_Avoid_: sibling accounts, shared library (each account keeps its own library)

**Speed limit**:
The most the player lets Obelisk download per second, set in Settings. Every storefront's Transfers share it, so it bounds their total rather than each connection; it applies from the next bytes on, to a Transfer under way too, and a lower choice than 625 kB/s is raised to it. It holds games only: the downloads of Obelisk's own runtime, Voile and Valve's components, are not held by it.
_Avoid_: bandwidth cap, throttle

**Account session**:
One storefront account's signed-in connection to its storefront, from sign-in or restoration until sign-out. The account's library, Transfers, launches, friends and chat go through it. Steam tries to reconnect six times over about a minute, with growing waits. The player can retry after that, and waking the Mac or getting its network back also triggers a retry. Once Steam asks the account to sign in again, automatic retries stop. A Transfer whose turn comes meanwhile waits for the new connection, and the download queue waits with it. Each CM connection of a session is numbered, 0 for the first: its transport, in the code.
_Avoid_: login, CM connection (one connection of an account session)

**Web account session**:
The Account session of a storefront whose account signs in on its web page and whose credentials rotate: Epic's, GOG's and Xbox's. One session serves them all: a storefront supplies only how its requests name a game for playtimes and achievements, its game record and its extras, Epic's friends, status and web sign-in address, GOG's avatar. It holds an access token, renewed once it lapsed or the storefront rejected it: a renewal may rotate the credentials the Keychain keeps, and a request answered after sign-out is refused. It tells playtimes in seconds. Xbox's holds its account's Microsoft tokens instead, as Xodus keeps them, and the Keychain keeps their whole record: Microsoft's sign-in page hands them to the window that shows it, and the sign-in registers this Mac as a Device first.
_Avoid_: Epic session, GOG session, Xbox session

**Device**:
This Mac as a Microsoft account knows it, registered at the account's Xbox sign-in as Windows registers a PC: Microsoft issues a game's Licence to a device, and lists the account's devices on its site, where only the account removes one. This Mac is one device, whichever account signs in: Obelisk keeps it in the Keychain apart from any account's credentials, the first Xbox sign-in registers it, and later ones, of any Account slot, sign in on it. Signing out keeps it.
_Avoid_: console, machine id

**Licence**:
What the Xbox Store grants an account, on a Device, for a game's content: the key that opens it. It is asked at each Transfer and at each launch, and granted only while the account is entitled to the game, which it owns or holds through a subscription such as PC Game Pass, for as long as that lasts and includes the game. A launch the Store refuses one starts nothing, and tells the player why.
_Avoid_: entitlement (what the account holds), ownership token (Epic's)

**Sealed program**:
A file an Xbox package keeps encrypted on disk, as Windows does: a program, mostly. A Transfer installs it as the package holds it, and nothing ever writes it decrypted into the installation. Each launch opens the installation's sealed programs with its Licence into a private folder that lasts as long as the Game session, which the game's Wine reads in their place.
_Avoid_: encrypted executable, DRM file

**Account slot**:
One storefront account's place in Obelisk, whether or not an account is signed in there: its library's row in the sidebar, and where its saved session is kept. Each storefront starts with one. The player adds another from an account's menu to sign a second account in, and every signed-in account stays connected at once, each with its own library, Receipt book and friends; an account signs in on one slot only. Signing an account out takes its slot away, unless it is its storefront's last, which then offers its sign-in; a slot the player leaves without signing in goes too, as does one found with nothing saved at launch. A slot whose saved session could not restore yet, as without a network, stays to restore next time; one whose storefront refuses its saved session forgets it, and goes once the player has read why. A storefront's accounts share its Game sessions, so one of its games runs at a time, and how the player shows to their friends; signed in at once, they are Neighbours, and share its installations. Once a storefront holds several accounts, the sidebar names each library by its account, as do the download queue for each Transfer and Home for each game.
_Avoid_: profile, account tab (the slot's row in the sidebar)

**Library cache**:
The last library each storefront account loaded, with everything the storefront returned for each game and the game's last launch from Obelisk. The library shows from it while the account's session connects; the session keeps it as it loads, and signing the account out forgets it. It keeps each playtime as its storefront told it, Epic's in seconds and GOG's in minutes, and Obelisk reads both in seconds; Xbox's is not read yet. It is not the catalog of Added programs.
_Avoid_: launch history file

**Added program**:
A game or application the player added by hand, from no storefront, which the sidebar's Other section lists: a Mac application with an arm64 build, a Windows program for x86 or x64, or a Windows installer: a program, or a Windows Installer package (.msi), which Windows Installer installs and which is an installer whatever the player says. Obelisk refuses a Windows program or package for ARM and a Mac application for Intel Macs alone as it is added. Obelisk keeps their catalog in the library, records each one's playtime and last launch itself, and never moves or deletes a program's own files. A Windows program gets a Wine prefix and Launch settings of its own, even beside another in the same folder. An installer runs in a Wine prefix of its own on Rosetta's Wine; once it ends, the program its shortcut starts becomes the Added program, or the player picks among several, and that program keeps to Rosetta's Wine, where its files are. Its icon shows on a cover of its own until the player chooses a cover or a banner. Home shows the Added programs as one more library, beside the storefront accounts', all of them on the Mac but an installer that installed nothing yet. Removing an Added program deletes what Obelisk made for it, and with an installed one its Wine prefix.
_Avoid_: custom game, non-Steam game, external game, shortcut (an installer's, which names its program)

**Subscription game**:
A game an Xbox account holds through a subscription rather than owns. It shows in the Account library as any other, installs and updates the same, and plays while the Store grants its Licence; the library of an account whose subscription opens PC Game Pass lists every game of it that Obelisk can install.
_Avoid_: rental, Game Pass game (other subscriptions grant games too)

**Account library**:
One storefront account's games as Obelisk shows them, with what orders and narrows each: its name, playtime, last played (on its storefront or from Obelisk, whichever is later), date added, achievements unlocked and size installed. It shows from the Library cache while the account's session connects, becomes live once the session lists the games, and signing the account out forgets it. Every storefront searches, filters and orders it the same six ways, and its featured game, its hero, is the last one played, else the most played, equal ones by name. A game counts as installed when the account holds an Installation receipt for it; a receipt of a game the library does not list counts for none.
_Avoid_: filtered games, Library cache (its saved copy)

**Cloud archive**:
Obelisk's own local store of each account's save versions, together with the record of which account currently owns each physical save location. One archive serves every storefront, so two storefront copies of a game that share a save location cannot silently adopt each other's saves. If Steam lists a save under a different name that points to the same file as an archived save, the Cloud sync stops and keeps both versions.
_Avoid_: vault root, SteamCloud folder

**Last Cloud sync**:
The last moment Obelisk confirmed that an account's local saves for a game and its Cloud saves were identical, by uploading, downloading or finding them equal. Capturing or choosing a version without that confirmation does not count.
_Avoid_: last upload, last played

**Last confirmed upload**:
The last time Obelisk verified that this Mac's upload reached the Cloud. A download or a matching save sent by another device can advance the Last Cloud sync alone.
_Avoid_: last sync, local save time

**Wine prefix**:
The Windows machine one Windows installation runs in, shared by every account that launches it. It holds the game's Windows saves, is readied before each launch of the game, and goes when the installation is uninstalled.
_Avoid_: bottle, Wine folder

**Engine**:
What runs a Windows game. Rosetta's Wine is the default for most games. The Linux engine runs Voile's Linux Wine through voile-lkd for games whose anti-cheat supports Linux. Wine macOS ARM is an experimental choice that runs Mach9's native Wine with FEX on macOS 27 or later. Each engine has a runtime in the same Voile release and a separate Wine prefix for each installation. Launch settings select the engine. Without a choice, an installation with Easy Anti-Cheat runs on the Linux engine unless the game's profile says otherwise.
_Avoid_: backend (a Graphics backend renders), runner, bottle, Wine flavour

**Launch settings**:
How one Windows installation runs, for every account that launches it: what Obelisk knows of the game, with the player's choices over it, in the player's language. The player picks the arguments added after the storefront's and the game's own on its command line, its engine, then the graphics backend that renders its Direct3D there and that backend's options, each as the engine allows, the render resolution on the engines that offer one, and whether Metal's Performance HUD shows over the game. Only the choices that differ from what Obelisk knows of the game are kept. A change applies from the game's next launch, a game moved to the other engine runs in that engine's Wine prefix, and the settings go when the installation is uninstalled.
_Avoid_: bottle, container, game settings, profile (what Obelisk itself knows of a game)

**Graphics backend**:
What renders a Windows game's Direct3D through Metal: D3DMetal, for Direct3D 11 and 12 in 64-bit programs, or DXMT, for Direct3D 10 and 11. A game has one, as Windows has one dxgi per process: on DXMT it has no Direct3D 12. On Rosetta's Wine, a 32-bit program of a game on D3DMetal renders through DXMT.
_Avoid_: renderer, translation layer

**Retina resolution**:
A choice in Launch settings that lets Rosetta's Wine expose the Retina display's full pixel dimensions to a Windows game. It takes effect on the next launch of that installation. The game still chooses how many pixels to render.

**Render resolution**:
The share of the screen's backing pixels, per axis and in whole percent, that a Windows game sees and renders at, picked in Launch settings: Native, all of them, by default, and offered by the Linux engine.
_Avoid_: resolution (the game's own, which it picks in its settings), scale, Retina mode

**Prerequisite**:
A program a storefront names to run once in a Wine prefix before its game first starts, such as a DirectX or Visual C++ installer. Both macOS engines can run the storefront's full steps. The Linux engine runs only a single silent DirectX installer per supported step. Steam may name its script in the app information or flag it in a depot. Either way the script must belong to a selected depot. To recover a missing script entry at launch, Obelisk checks the installation receipt against the same selection a Transfer would use, including depots listed only by the game's DLC. A failed step runs again on the next launch and the game can still start.
_Avoid_: redistributable (Steam's name for the package, not the run), dependency

**Runtime**:
What Obelisk downloads beside a game's own files for it to run: Voile for a Windows build, Valve's Steam components for every Steam game. A Transfer gets the missing ones before the game's files, and a launch that still misses one gets it after its Admission, before its game is prepared. A Windows launch from Epic Games also prepares Epic's shared social overlay when the selected Voile engine supports it. The launch continues if that step fails. A launch that finds a newer Voile release asks the player there, with what it brings: they take it before the game starts, or skip it for that launch, unless the game needs it. A Linux launch checks the graphics libraries and Wine libraries it needs. Missing or truncated ones can be restored from the same verified Voile release. A Voile release a newer one replaced goes only once no game of any storefront may still run from it.
_Avoid_: dependency, prerequisite (a Prerequisite runs inside a Wine prefix)

**Beta releases**:
The player's choice, in Settings, to take the pre-releases of Obelisk and Voile too: GitHub releases published with the pre-release box ticked, the betas such as Obelisk 0.6.3.beta1 or Voile v26.3.0-26.beta1 that the Beta workflows build every two hours when main changed. Obelisk and Voile then each run the newest version, pre-release or release. Turned off, each goes back to its latest release: Obelisk as it next quits, having got and checked that release itself, since Sparkle never installs an older version; Voile at the next Windows launch, which leaves a pre-release in place as it leaves a withdrawn release.
_Avoid_: beta channel (the feed's list Sparkle reads), nightly

**Steam host**:
The sandboxed process that holds a Steam game's Steam session beside it, run from Valve's Steam components: it signs in as the account, proves the game's license, and carries what the game asks of Steam, its overlays, invitations and purchases. Each Steam Game session has one; losing it never ends the game.
_Avoid_: runtime (what Obelisk downloads), native runtime

**Reservation**:
The exclusive claim a Game session or Cloud maintenance holds on a game's installation. While it exists, no Transfer, uninstall or other launch of that game can start, from any account of the storefront: what one account's Transfer, uninstall or launch holds is held for its Neighbours too, and a game one of them downloads shows as queued on the others, which may take it out of the queue as well.
_Avoid_: lock, busy state

**Admission**:
The moment a launch claims its game's Reservation, before any verification, Voile download or authentication can wait. A launch cancelled before its handoff to a supervisor gives the Reservation back; once handed off, only the Game session's end does.
_Avoid_: launch start, pending launch

**Game session**:
One account-scoped launch of a game, holding a Reservation from admission until the game has really exited and its Cloud saves are settled. Obelisk keeps running in the background while it lasts; really quitting Obelisk stops its game first, and if Obelisk dies, its game stops with it.
_Avoid_: launch, supervisor session

**Diagnostics**:
The files Obelisk writes about how a game ran, in its storefront's folder under ~/Library/Logs/Obelisk: the log of the game's last launch, the one before it and its input service's, and a Steam launch's launch or failure report. A bug report attaches them. macOS's crash reports and Obelisk's unified log are not diagnostics.
_Avoid_: logs folder, launch logs

**Cloud maintenance**:
Synchronizing one game's Cloud saves without launching it, at the player's request. It runs inside Obelisk, holds the Reservation of every game of its storefront while it runs, and stops if Obelisk quits or the account signs out.
_Avoid_: Cloud resume, cloud-only session, background sync

**Cloud sync**:
One comparison of an account's local saves for a game with its Cloud saves, before a launch, after the game exits, or as Cloud maintenance. It ends with both sides equal, with the player's choice applied, or with work left pending for a later sync.
_Avoid_: Cloud check, sync cycle

**Cloud record**:
What the Cloud archive keeps of one game for one account besides its saves: the Cloud rules and the configuration that place its saves, the work a Cloud sync left pending, and whether an uninstall may have removed some of them. From an uninstall on, or once a Windows game's engine moves it to another Wine prefix, a save missing locally keeps its archived version and is never sent as deleted, until a Cloud sync finds both sides agreeing. An uninstalled game keeps its record, so its Cloud indicator and Cloud maintenance still find its pending work.
_Avoid_: Cloud context (the storefront's file that holds it), work journal

**Cloud view**:
The complete set of an account's Cloud saves for one game that a Cloud sync compares against: read from the storefront and trusted only while the storefront still lists the same saves afterwards, or what an upload just confirmed. An archived save stands in for a listed one when its size and the storefront's hash for it match, so an unchanged save is not downloaded again.
_Avoid_: remote snapshot, readback, remote listing

**Cloud question**:
A choice a Cloud sync asks the player: which saves to keep after a conflict, or whether to retry, cancel or launch anyway after a failed launch check. It takes one answer and closes with it; it closes unanswered when the sync is cancelled, the account is revoked, or nobody answers in time. An account asks at most one at a time, whichever sync asks it.
_Avoid_: prompt, Cloud decision

**Account revocation**:
Signing a storefront account out while its Game sessions may still run. It stops that account's network work and presence, keeps any exit save locally as pending for that account, and never ends a running game.
_Avoid_: sign-out cancel, logout kill

**Game action**:
What the player can do with one game of an account now, as its button shows it: download, resume or update it, launch it, wait for its queued Transfer, follow its Transfer, wait while it is uninstalled, launched or its session closes, follow a step outside any Transfer (a runtime its launch waits for, or a Cloud sync), or end its running game. A game's page and its library show the same action, except for an installed game whose storefront offers a newer build: the page offers the update alone, while the library launches it and the launch installs the update first; and for a game whose player chooses its build, whose page shows the action of the chosen build. A Game session of another account is not this account's running game.
_Avoid_: primary action, card action

**Update watch**:
What Obelisk knows of the newer builds a storefront offers of one account's installations, each of its own Version, and when it asks. An update check asks about every installation at once but those of a past build, which never update: as the account connects and each time Obelisk becomes the active app, at most every ten minutes, and at once when the account's session connects again. A launch asks about its own game. With automatic updates on, a newer build's Transfer queues as soon as it is known, once per update check: one that failed or was stopped waits for the next.
_Avoid_: update poll, updater (Sparkle updates Obelisk itself)

**Game note**:
What Obelisk tells players about one game on its page, whatever its storefront or build, such as what works of it and what does not yet: a few sentences in Obelisk's language, else in English. Obelisk writes it, not the storefront, and it changes nothing about how the game runs, which its profile decides.
_Avoid_: compatibility note, warning, badge
