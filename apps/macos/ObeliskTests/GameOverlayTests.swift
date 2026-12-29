import AppKit
import SwiftUI
import XCTest
import notify
@testable import Obelisk

final class GameOverlayTests: XCTestCase {
    private static let game = OverlayApplication(pid: 4_242, bundleIdentifier: "com.zagrios.obelisk.game.620")
    private static let finder = OverlayApplication(pid: 4_343, bundleIdentifier: "com.apple.finder",
                                                   executable: URL(fileURLWithPath: "/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder"))
    private static let obelisk = OverlayApplication(pid: ProcessInfo.processInfo.processIdentifier,
                                                    bundleIdentifier: "com.zagrios.obelisk")

    @MainActor
    func testAKeyPressChoosesTheShortcutUnlessItsGameWouldLoseAKeyAlone() throws {
        func pressed(_ keyCode: UInt16, _ modifiers: NSEvent.ModifierFlags, _ characters: String) throws -> NSEvent {
            try XCTUnwrap(NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0, windowNumber: 0,
                context: nil, characters: characters, charactersIgnoringModifiers: characters, isARepeat: false,
                keyCode: keyCode
            ))
        }
        XCTAssertNil(OverlayShortcut(try pressed(48, [], "\t")), "Tab alone")
        XCTAssertNil(OverlayShortcut(try pressed(46, [], "m")), "A letter alone")
        XCTAssertEqual(OverlayShortcut(try pressed(48, .shift, "\t")), .shiftTab)
        XCTAssertEqual(OverlayShortcut(try pressed(99, .shift, "\u{F706}")), .shiftF3)
        XCTAssertEqual(OverlayShortcut(try pressed(48, .option, "\t"))?.name, "⌥⇥")
        XCTAssertEqual(OverlayShortcut(try pressed(100, [], "\u{F70B}"))?.name, "F8", "A function key alone")
        let controlShiftReturn = try XCTUnwrap(OverlayShortcut(try pressed(36, [.control, .shift], "\r")))
        XCTAssertEqual(controlShiftReturn.name, "⌃⇧↩")
        XCTAssertEqual(controlShiftReturn.caps, ["⌃", L10n.string("ui.settings.key_shift"), "↩"])
        // A letter reads as its key cap on the Mac's own layout: M on QWERTY, a comma on AZERTY.
        let controlM = try pressed(46, .control, "m")
        XCTAssertEqual(OverlayShortcut(controlM)?.key, controlM.characters(byApplyingModifiers: [])?.uppercased())

        // The open overlay tells its own shortcut among the keys it gets.
        XCTAssertTrue(OverlayShortcut.shiftTab.isPressed(by: try pressed(48, .shift, "\t")))
        XCTAssertFalse(OverlayShortcut.shiftTab.isPressed(by: try pressed(48, [], "\t")), "Tab alone")
        XCTAssertFalse(OverlayShortcut.shiftTab.isPressed(by: try pressed(48, [.shift, .option], "\t")))
        XCTAssertTrue(controlShiftReturn.isPressed(by: try pressed(36, [.control, .shift], "\r")))
    }

    @MainActor
    func testTheCoverTellsVoilesDriversWhichGameTheOverlayIsOver() async throws {
        let name = "com.zagrios.obelisk.tests.overlay.\(UUID().uuidString)"
        var token: Int32 = NOTIFY_TOKEN_INVALID
        XCTAssertEqual(notify_register_check(name, &token), UInt32(NOTIFY_STATUS_OK))
        defer { notify_cancel(token) }
        func state() -> UInt64 {
            var value: UInt64 = 0
            notify_get_state(token, &value)
            return value
        }
        // A check tells of the posts since the one before it.
        var heard = false
        func posted() -> Bool {
            var check: Int32 = 0
            notify_check(token, &check)
            heard = heard || check != 0
            return heard
        }
        let obelisk = UInt64(ProcessInfo.processInfo.processIdentifier) << 32

        var cover: OverlayCover? = OverlayCover(name: name)
        XCTAssertEqual(state(), obelisk, "Obelisk runs, its overlay over no game")
        cover?.cover(4_242)
        XCTAssertEqual(state(), obelisk | 4_242)
        _ = posted() // The first check always tells of one.
        heard = false
        cover?.cover(nil)
        XCTAssertEqual(state(), obelisk)
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertFalse(posted(), "A game that comes back in front is told nothing")

        cover?.cover(4_242)
        cover?.leaveBehind()
        XCTAssertEqual(state(), obelisk)
        try await eventually { posted() }
        cover = nil
        XCTAssertEqual(state(), 0, "No Obelisk to show an overlay")
    }

    @MainActor
    func testThePanelTakesTheKeyboardWithoutObeliskBeingTheActiveApp() {
        // macOS keeps a game that captured the displays in front: only a
        // panel of this kind gets the keys over it.
        let panel = GameOverlayPanel(overlay: OverlayFixture().overlay)
        XCTAssertTrue(panel.styleMask.contains(.nonactivatingPanel))
        XCTAssertTrue(panel.canBecomeKey)
    }

    @MainActor
    func testThePlayersShortcutReplacesShiftTabAndIsKept() async throws {
        let fixture = OverlayFixture()
        let overlay = fixture.overlay
        XCTAssertEqual(overlay.shortcut, .shiftTab)
        XCTAssertEqual(overlay.hint("ui.overlay.closeHint", chosen: "ui.overlay.closeHint_keys"),
                       L10n.string("ui.overlay.closeHint"))
        fixture.frontmost = Self.game
        fixture.steamSessions.fake.show(.steam(appID: 620, id: "portal"))
        try await eventually { overlay.session != nil && fixture.hotKey.isRegistered }
        XCTAssertEqual(fixture.hotKey.shortcut, .shiftTab)

        // Chosen while the game is in front, the new keys take the hot key at once.
        let optionTab = OverlayShortcut(keyCode: 48, modifiers: 0x0800, key: "⇥")
        overlay.shortcut = optionTab
        XCTAssertEqual(fixture.hotKey.shortcut, optionTab)
        XCTAssertEqual(OverlayShortcut(defaults: fixture.defaults), optionTab)
        XCTAssertEqual(overlay.hint("ui.overlay.closeHint", chosen: "ui.overlay.closeHint_keys"),
                       L10n.string("ui.overlay.closeHint_keys", "⌥⇥"))
        fixture.hotKey.press()
        XCTAssertTrue(overlay.isPresented)
        fixture.hotKey.press()
        XCTAssertFalse(overlay.isPresented)

        // Voile's Wine only tells of Shift-Tab, which no longer opens the overlay.
        overlay.overlayKeyPressed(in: Self.game)
        XCTAssertFalse(overlay.isPresented)
    }

    @MainActor
    func testTheShortcutIsKeptFromOneLaunchToTheNextAndShiftTabAsNoChoice() {
        let defaults = isolatedDefaults()
        XCTAssertEqual(OverlayShortcut(defaults: defaults), .shiftTab)
        let controlF8 = OverlayShortcut(keyCode: 100, modifiers: 0x1000, key: "F8")
        controlF8.save(in: defaults)
        XCTAssertEqual(OverlayShortcut(defaults: defaults), controlF8)
        OverlayShortcut.shiftTab.save(in: defaults)
        XCTAssertNil(defaults.object(forKey: "overlay.shortcut"))
    }

    @MainActor
    func testTheOverlayShowsOnlyOverARunningGameAndGivesItsFocusBack() async throws {
        let fixture = OverlayFixture()
        let overlay = fixture.overlay
        var visibility: [Bool] = []
        overlay.onVisibilityChanged = { visibility.append($0) }
        XCTAssertFalse(overlay.present(.home), "No game runs to show it over")
        XCTAssertFalse(overlay.isPresented)

        fixture.steamSessions.fake.show(.steam(appID: 620, id: "portal", phase: .preparing))
        try await eventually { fixture.steamSessions.active != nil }
        XCTAssertNil(overlay.session, "A game still preparing has no overlay yet")
        fixture.frontmost = Self.game
        fixture.steamSessions.fake.show(.steam(appID: 620, id: "portal"))
        try await eventually { overlay.session?.game == .steam(appId: 620) }
        XCTAssertTrue(fixture.hotKey.isRegistered, "The game was already in front")

        XCTAssertTrue(overlay.present(.home))
        XCTAssertTrue(overlay.isPresented)
        XCTAssertEqual(overlay.request, .home)
        XCTAssertEqual(fixture.presenter.shown, [Self.game], "Over the game's screen")
        XCTAssertEqual(visibility, [true])

        // Its pages open inside it; Back returns home.
        fixture.frontmost = Self.obelisk
        let store = URL(string: "https://store.steampowered.com/app/620")!
        overlay.present(.webPage(store))
        XCTAssertEqual(overlay.request, .webPage(store))
        overlay.show(.achievements)
        XCTAssertEqual(overlay.request, .achievements)
        XCTAssertEqual(overlay.achievements?.storeID, "steam")
        XCTAssertTrue(overlay.back())
        XCTAssertEqual(overlay.request, .home)
        XCTAssertFalse(overlay.back(), "Home is the first page")
        overlay.present(.user(steamId: 76_561_198_000_000_001))
        XCTAssertEqual(overlay.request, .webPage(URL(string: "https://steamcommunity.com/profiles/76561198000000001")!),
                       "Someone who is no friend shows their profile")
        XCTAssertEqual(fixture.presenter.shown.count, 1, "It was already open")
        XCTAssertEqual(visibility, [true])

        overlay.hide()
        XCTAssertFalse(overlay.isPresented)
        XCTAssertEqual(overlay.request, .home)
        XCTAssertEqual(fixture.presenter.hidden, [Self.game], "The game comes back in front")
        XCTAssertEqual(visibility, [true, false])

        // Shift-Tab toggles it.
        fixture.frontmost = Self.game
        overlay.applicationActivated(Self.game)
        fixture.hotKey.press()
        XCTAssertTrue(overlay.isPresented)
        XCTAssertEqual(overlay.request, .home)
        fixture.hotKey.press()
        XCTAssertFalse(overlay.isPresented)
        XCTAssertEqual(visibility, [true, false, true, false])
    }

    @MainActor
    func testShiftTabIsTheOverlaysOnlyWhileTheGameOrTheOverlayIsInFront() async throws {
        let fixture = OverlayFixture()
        let overlay = fixture.overlay
        fixture.frontmost = Self.finder
        fixture.epicSessions.fake.show(.epic(account: "epic-account", namespace: "ns", appName: "fortnite", id: "fn"))
        try await eventually { overlay.session?.game == .epic("ns:fortnite") }
        XCTAssertFalse(fixture.hotKey.isRegistered, "Another app is in front")
        XCTAssertNil(overlay.friends, "Epic's friends show once its account is connected")

        // The Linux engine's game, then Rosetta Wine's.
        overlay.applicationActivated(Self.game)
        XCTAssertTrue(fixture.hotKey.isRegistered)
        overlay.applicationActivated(Self.finder)
        XCTAssertFalse(fixture.hotKey.isRegistered)
        let wine = OverlayApplication(pid: 4_444, executable: fixture.voile.appending(path: "current/bin/wine"))
        overlay.applicationActivated(wine)
        XCTAssertTrue(fixture.hotKey.isRegistered)

        // Obelisk in front for the overlay keeps it, so Shift-Tab closes it.
        fixture.frontmost = wine
        fixture.hotKey.press()
        XCTAssertTrue(overlay.isPresented)
        overlay.applicationActivated(Self.obelisk)
        XCTAssertTrue(fixture.hotKey.isRegistered)
        fixture.hotKey.press()
        XCTAssertFalse(overlay.isPresented)
        XCTAssertEqual(fixture.presenter.hidden, [wine])
        overlay.applicationActivated(Self.obelisk)
        XCTAssertFalse(fixture.hotKey.isRegistered, "Obelisk's own window takes Shift-Tab back")
    }

    @MainActor
    func testWineTellsOfShiftTabWhileItsGameCapturesTheDisplays() async throws {
        let fixture = OverlayFixture()
        let overlay = fixture.overlay
        let wine = OverlayApplication(pid: 4_444, executable: fixture.voile.appending(path: "current/bin/wine"))
        fixture.frontmost = wine
        overlay.overlayKeyPressed(in: wine)
        XCTAssertFalse(overlay.isPresented, "No game runs")

        fixture.steamSessions.fake.show(.steam(appID: 620, id: "portal"))
        try await eventually { overlay.session?.game == .steam(appId: 620) }
        overlay.overlayKeyPressed(in: Self.finder)
        XCTAssertFalse(overlay.isPresented, "Only the game's Wine is heard")
        overlay.overlayKeyPressed(in: wine)
        XCTAssertTrue(overlay.isPresented)
        XCTAssertEqual(fixture.presenter.shown, [wine], "Over the game's screen")
        overlay.overlayKeyPressed(in: wine)
        XCTAssertTrue(overlay.isPresented, "Obelisk's own Shift-Tab closes it")
    }

    @MainActor
    func testTheGameEndingClosesTheOverlayAndReleasesShiftTab() async throws {
        let fixture = OverlayFixture()
        let overlay = fixture.overlay
        var visibility: [Bool] = []
        overlay.onVisibilityChanged = { visibility.append($0) }
        fixture.frontmost = Self.game
        fixture.gogSessions.fake.show(GameSessionState(id: "gog", game: .gog(accountId: "gog-account", productId: "1207658924"),
                                                       phase: .running, reconnecting: false, cloud: .idle, host: nil,
                                                       observed: true, runtimeInstall: nil))
        try await eventually { overlay.session?.game == .gog("1207658924") }
        XCTAssertNil(overlay.friends, "GOG shows no friends")
        XCTAssertNil(overlay.chat)
        overlay.present(.achievements)
        XCTAssertEqual(overlay.achievements?.storeID, "gog")
        XCTAssertTrue(fixture.hotKey.isRegistered)

        fixture.gogSessions.fake.show(nil)
        try await eventually { overlay.session == nil }
        XCTAssertFalse(overlay.isPresented)
        XCTAssertFalse(fixture.hotKey.isRegistered)
        XCTAssertNil(overlay.achievements)
        XCTAssertEqual(fixture.presenter.hidden, [nil], "The game that ended gets no focus")
        XCTAssertEqual(visibility, [true, false])
        XCTAssertFalse(overlay.present(.home))
        overlay.applicationActivated(Self.game)
        XCTAssertFalse(fixture.hotKey.isRegistered)
    }

    /// An Xbox game runs in Voile's Wine, as every Windows game does: the
    /// overlay is its own while it runs.
    @MainActor
    func testAnXboxGameInVoilesWineTakesTheOverlay() async throws {
        let fixture = OverlayFixture()
        let overlay = fixture.overlay
        let wine = OverlayApplication(pid: 4_444, executable: fixture.voile.appending(path: "current/bin/wine"))
        fixture.frontmost = wine
        fixture.xboxSessions.fake.show(GameSessionState(
            id: "xbox", game: .xbox(accountId: "2535428504476914", productId: "BQVQTL3PCH05"), phase: .running,
            reconnecting: false, cloud: .idle, host: nil, observed: true, runtimeInstall: nil))
        try await eventually { overlay.session?.game == .xbox("BQVQTL3PCH05") }
        XCTAssertTrue(fixture.hotKey.isRegistered)
        XCTAssertNil(overlay.friends, "Xbox shows no friends yet")
        XCTAssertNil(overlay.chat)

        fixture.hotKey.press()
        XCTAssertTrue(overlay.isPresented)
        XCTAssertEqual(fixture.presenter.shown, [wine], "Over the game's screen")
        XCTAssertTrue(overlay.present(.achievements))
        XCTAssertEqual(overlay.achievements?.storeID, "xbox")

        fixture.xboxSessions.fake.show(nil)
        try await eventually { overlay.session == nil }
        XCTAssertFalse(overlay.isPresented)
        XCTAssertFalse(fixture.hotKey.isRegistered)
    }

    @MainActor
    func testEachEnginesGameIsToldApartFromOtherApps() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "ObeliskOverlay-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let voile = root.appending(path: "Voile")
        let development = root.appending(path: "voile-build")
        let game = root.appending(path: "Games/Thronefall")
        for folder in [voile.appending(path: "26.3.0-12/bin"), development.appending(path: "bin"), game] {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        }
        try FileManager.default.createSymbolicLink(at: voile.appending(path: "development"), withDestinationURL: development)
        let match = GameApplicationMatch(voile: voile.path, native: [game.path])
        func app(_ executable: URL?, bundle: String? = nil) -> OverlayApplication {
            OverlayApplication(pid: 1, bundleIdentifier: bundle, executable: executable)
        }

        XCTAssertTrue(match.contains(app(nil, bundle: "com.zagrios.obelisk.game.thronefall")), "The Linux engine's wsd")
        XCTAssertTrue(match.contains(app(voile.appending(path: "26.3.0-12/bin/wine"))), "Rosetta Wine")
        let bundle = root.appending(path: "Prefixes/steam-620-windows/obelisk-game.app/Contents/MacOS/wine")
        XCTAssertTrue(match.contains(app(bundle, bundle: "com.zagrios.obelisk.rosetta.steam-620-windows")),
                      "Rosetta Wine's game bundle, its loader copied into the prefix")
        XCTAssertFalse(match.contains(app(bundle, bundle: "com.zagrios.obelisk.rosetta-helper")),
                       "A similar bundle name is not a game")
        XCTAssertTrue(match.contains(app(development.appending(path: "bin/wine"))), "A linked development runtime")
        XCTAssertTrue(match.contains(app(game.appending(path: "Thronefall.app/Contents/MacOS/Thronefall"))), "A Mac game")
        XCTAssertFalse(match.contains(app(nil, bundle: "com.zagrios.obelisk")), "Obelisk itself")
        XCTAssertFalse(match.contains(app(root.appending(path: "Games/Thronefall 2/Game"))), "A neighbouring folder")
        XCTAssertFalse(match.contains(app(URL(fileURLWithPath: "/Applications/Safari.app/Contents/MacOS/Safari"))))
    }

    @MainActor
    func testRenderOverlayWhenRequested() async throws {
        guard let path = ProcessInfo.processInfo.environment["OBELISK_RENDER_PREVIEWS"], !path.isEmpty else {
            throw XCTSkip("Set OBELISK_RENDER_PREVIEWS to render the overlay in an isolated native window")
        }
        let output = URL(fileURLWithPath: path)
        try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
        let session = ChatBridgeTestSession(games: [SteamGame(appId: 620, name: "Portal 2", iconHash: "", lastPlayed: 0,
                                                              playtimeMinutes: 0)])
        let sessions = SteamGameSessions()
        let model = friendsTestModel(connect: { _ in session }, gameSessions: sessions)
        let fixture = OverlayFixture(steam: model, showsPanel: true)
        await model.start()
        defer { model.signOut() }
        try await eventually { model.friends?.connection == .connected && !model.library.games.isEmpty }
        var state = GameSessionState.steam(appID: 620, accountID: FriendsWireFixture.accountID, id: "portal")
        state.startedAt = UInt64(Date().timeIntervalSince1970) - 3_900
        sessions.fake.show(state)
        session.chat.ownGame(appId: 620, lobbyId: 1, connect: nil)
        try await eventually { fixture.overlay.session != nil && model.chat.ownGame != nil }
        fixture.overlay.present(.home)
        let panel = try XCTUnwrap(fixture.presenter.panel)
        func render(_ name: String) async throws {
            let host = try XCTUnwrap(panel.contentView)
            for _ in 0..<12 {
                await drainMainQueue()
                host.layoutSubtreeIfNeeded()
                panel.displayIfNeeded()
            }
            try await Task.sleep(for: .milliseconds(500))
            let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
            host.cacheDisplay(in: host.bounds, to: bitmap)
            try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: output.appending(path: "overlay-\(name).png"))
        }
        try await render("home")
        state.inviteRequest = SteamInviteRequest(sequence: 1, invite: .lobby(lobbyId: 1))
        sessions.fake.show(state)
        try await eventually { model.chat.invitePicker != nil }
        try await render("invite")
        fixture.overlay.hide()

        let now = UInt64(Date().timeIntervalSince1970)
        state.receivedInvites = [
            SteamReceivedInvite(friendSteamId: ChatBridgeTestSession.friendID, appId: 620, invite: .lobby(lobbyId: 1),
                                receivedAt: now - 120),
            SteamReceivedInvite(friendSteamId: 76_561_198_000_000_009, appId: 620, invite: .connect(connect: "+connect 1"),
                                receivedAt: now - 3_600),
        ]
        sessions.fake.show(state)
        try await eventually { fixture.overlay.receivedInvites.count == 2 }
        fixture.overlay.present(.home)
        try await render("invitations")
        fixture.overlay.show(.achievements)
        try await render("invitations-column")
        fixture.overlay.hide()

        let toast = OverlayToastPanel()
        toast.sharingType = .none
        toast.show(OverlayToastView(toast: OverlayToast(friend: model.friends?.friends.first,
                                                        message: L10n.string("ui.overlay.invites.toast", "Alice", "Portal 2"),
                                                        hint: L10n.string("ui.overlay.invites.toastHint")),
                                    avatars: fixture.overlay.avatars, open: {}))
        let size = try XCTUnwrap(toast.contentView?.fittingSize)
        toast.setFrame(NSRect(x: -20_000, y: -20_000, width: size.width, height: size.height), display: true)
        toast.orderFrontRegardless()
        for _ in 0..<12 { await drainMainQueue(); toast.displayIfNeeded() }
        try await Task.sleep(for: .milliseconds(300))
        let toastHost = try XCTUnwrap(toast.contentView)
        let toastBitmap = try XCTUnwrap(toastHost.bitmapImageRepForCachingDisplay(in: toastHost.bounds))
        toastHost.cacheDisplay(in: toastHost.bounds, to: toastBitmap)
        try XCTUnwrap(toastBitmap.representation(using: .png, properties: [:])).write(to: output.appending(path: "overlay-toast.png"))
        toast.orderOut(nil)

        state.microTxn = SteamMicroTxn(orderId: 4_242, appId: 620)
        sessions.fake.show(state)
        try await eventually { fixture.overlay.request == .microTxn(orderId: 4_242) }
        try await render("purchase")
        fixture.overlay.hide()
    }
}

/// The overlay over test Game sessions of every storefront, with a hot key and
/// a presenter that record what the overlay asks of them. Its panel, when it
/// shows one, opens off screen.
@MainActor
final class OverlayFixture {
    let app: AppModel
    let hotKey = RecordingOverlayHotKey()
    let presenter = RecordingOverlayPresenter()
    let toaster = RecordingOverlayToastPresenter()
    let steamSessions: SteamGameSessions
    let epicSessions = EpicGameSessions()
    let gogSessions = GogGameSessions()
    let xboxSessions = XboxGameSessions()
    let voile: URL
    /// The test's own, where the overlay keeps its shortcut.
    let defaults = isolatedDefaults()
    /// The application in front, as the overlay asks.
    var frontmost: OverlayApplication? {
        get { front.application }
        set { front.application = newValue }
    }
    var overlay: GameOverlayController { app.overlay }
    private let front: Front

    @MainActor final class Front {
        var application: OverlayApplication?
    }

    init(steam: SteamModel? = nil, showsPanel: Bool = false) {
        let directory = FileManager.default.temporaryDirectory.appending(path: "ObeliskOverlay-\(UUID().uuidString)")
        let voile = directory.appending(path: "Voile")
        try? FileManager.default.createDirectory(at: voile.appending(path: "current/bin"), withIntermediateDirectories: true)
        self.voile = voile
        let steam = steam ?? SteamModel(directory: directory, gameSessions: SteamGameSessions())
        steamSessions = steam.gameSessions
        let front = Front()
        self.front = front
        presenter.showsPanel = showsPanel
        app = AppModel(
            directory: directory, defaults: defaults, steam: steam,
            epic: EpicModel(directory: directory, keychain: MemoryStore<WebAccountCredentials>(nil), gameSessions: epicSessions),
            gog: GogModel(directory: directory, keychain: MemoryStore<WebAccountCredentials>(nil), gameSessions: gogSessions),
            xbox: XboxModel(directory: directory, keychain: MemoryStore<WebAccountCredentials>(nil),
                            gameSessions: xboxSessions),
            overlay: GameOverlayEnvironment(hotKey: hotKey, presenter: presenter, toaster: toaster,
                                            frontmost: { front.application }, voile: voile.path,
                                            observesActivations: false)
        )
    }
}

@MainActor
final class RecordingOverlayHotKey: OverlayHotKey {
    private(set) var isRegistered = false
    /// The keys it holds while it is registered.
    private(set) var shortcut: OverlayShortcut?
    private var action: (@MainActor () -> Void)?

    func register(_ shortcut: OverlayShortcut, _ action: @escaping @MainActor () -> Void) {
        guard !isRegistered else { return }
        isRegistered = true
        self.shortcut = shortcut
        self.action = action
    }

    func unregister() {
        isRegistered = false
        shortcut = nil
        action = nil
    }

    /// The player presses Shift-Tab; nothing happens unless it is registered.
    func press() { action?() }
}

@MainActor
final class RecordingOverlayPresenter: OverlayPresenter {
    var showsPanel = false
    private(set) var panel: GameOverlayPanel?
    /// The game each opening covered.
    private(set) var shown: [OverlayApplication?] = []
    /// What each closing brought back in front.
    private(set) var hidden: [OverlayApplication?] = []

    func show(_ overlay: GameOverlayController, over game: OverlayApplication?) {
        shown.append(game)
        guard showsPanel else { return }
        let panel = self.panel ?? GameOverlayPanel(overlay: overlay)
        self.panel = panel
        panel.sharingType = .none
        panel.setFrame(NSRect(x: -20_000, y: -20_000, width: 1280, height: 800), display: true)
        panel.makeKeyAndOrderFront(nil)
    }

    func hide(returningTo application: OverlayApplication?) {
        hidden.append(application)
        panel?.orderOut(nil)
    }
}

@MainActor
final class RecordingOverlayToastPresenter: OverlayToastPresenter {
    /// Each toast shown, and the game whose screen it showed on.
    private(set) var shown: [(toast: OverlayToast, game: OverlayApplication?)] = []
    private(set) var hides = 0
    /// Whether a toast shows now.
    private(set) var isShowing = false
    private var open: (@MainActor () -> Void)?

    var toasts: [OverlayToast] { shown.map(\.toast) }

    func show(_ toast: OverlayToast, avatars: FriendsAvatarCache, over game: OverlayApplication?,
              open: @escaping @MainActor () -> Void) {
        shown.append((toast, game))
        isShowing = true
        self.open = open
    }

    func hide() {
        hides += 1
        isShowing = false
        open = nil
    }

    /// The player clicks the toast showing.
    func click() {
        let open = open
        hide()
        open?()
    }
}
