import AppKit
import SwiftUI
import XCTest
@testable import Obelisk

final class GameManagementButtonTests: XCTestCase {
    @MainActor
    func testInstalledGameUsesTheVersionsSheetInsteadOfALaunchMenu() async throws {
        var game = EpicGames.game("one", title: "Game")
        game.macos = true
        let session = EpicTestSession(credentials: EpicGames.credentials("current"), games: [game])
        let receipt = InstallationReceipt<String>.epic(namespace: game.namespace, appName: game.appName,
                                                       name: game.title, directory: "/fixture/mac", platform: .mac)
        let backend = FakeInstallations<EpicGames>(receipts: [receipt])
        let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let model = EpicModel(directory: directory, keychain: MemoryStore(EpicGames.credentials("current")),
                              restore: { _ in session }, gameSessions: GameSessions(),
                              installations: EpicModel.installations(backend))
        await model.start()
        defer { model.signOut() }
        await session.holdNextDetails()
        model.open(game)
        try await eventually { await session.detailsCalls.count == 1 }
        await session.completeDetails(1, with: WebGameDetails(platform: .mac, bothBuilds: true,
                                                              installationBytes: 123, macosVersion: "1.4.5",
                                                              windowsVersion: "1.5.2"))
        try await eventually { !model.isLoadingGameDetails }
        let action = GamePageAction(model: model, game: game)
        let page = ManagementButtonWindow(action)
        defer { page.close() }
        await page.prepare()
        let launch = try XCTUnwrap(model.installations.selectedAction)
        XCTAssertEqual(launch.kind, .launch)
        XCTAssertEqual(action.subtitle(for: launch), "\(GamePlatform.mac.name) · 1.4.5")
        XCTAssertEqual(model.versionName(for: receipt), "1.4.5")
        var outdated = receipt
        outdated.updateAvailable = true
        XCTAssertEqual(model.versionName(for: outdated), L10n.string("ui.game.build_installed"))
        let launchWidth = page.host.fittingSize.width
        XCTAssertEqual(launchWidth, 186, accuracy: 0.5, "Launch has no chevron")

        let sheet = try XCTUnwrap(GameVersionsModel(store: model, game: game))
        XCTAssertTrue(sheet.offersBoth)
        XCTAssertEqual(sheet.platform, .mac)
        await sheet.appear()
        let mac = try XCTUnwrap(sheet.listing)
        XCTAssertEqual(mac.versions.map(\.buildName), ["1.4.5"])
        XCTAssertEqual(mac.choices.local, [GameVersion()])
        sheet.selectPlatform(.windows)
        await sheet.appear()
        let windows = try XCTUnwrap(sheet.listing)
        XCTAssertEqual(windows.versions.map(\.buildName), ["1.5.2"])
        XCTAssertTrue(windows.choices.local.isEmpty)
        XCTAssertEqual(model.installations.selectedReceipt, receipt)
        XCTAssertTrue(backend.actions.isEmpty)
        try XCTUnwrap(windows.choices.install)(GameVersion())
        XCTAssertEqual(backend.actions, [.installBuild(game.product, .windows)])

        // The sheet selected Windows but no transfer is active. The Mac
        // installation must not hide the platform menu on Download.
        await page.prepare()
        XCTAssertEqual(model.installations.selectedAction?.kind, .download(.install))
        XCTAssertEqual(model.installations.selectedBuildChoice?.isLocked, false)
        let downloadWidth = page.host.fittingSize.width
        XCTAssertGreaterThan(downloadWidth, launchWidth, "Download keeps its chevron")
        try page.click(at: (launchWidth + downloadWidth) / 2)
        try await eventually { page.popover != nil }
        try page.clickPlatform(.mac)
        try await eventually { model.installations.selectedAction?.kind == .launch && page.popover == nil }
        await page.prepare()
        XCTAssertEqual(page.host.fittingSize.width, launchWidth, accuracy: 0.5)
        XCTAssertEqual(backend.actions, [.installBuild(game.product, .windows)])
    }

    @MainActor
    func testBuildMenuChecksTheChosenPlatformAndNamesEachVersion() {
        func options(chosen: GamePlatform, installed: Set<GamePlatform>) -> [StorefrontMenuOption] {
            GameBuildMenu(choice: GameBuildChoice(chosen: chosen, installed: installed),
                          choose: { _ in XCTFail("Opening the menu must not select a build") },
                          versionName: { $0 == .mac ? "1.4.5" : "1.5.2" }).options
        }
        let mac = options(chosen: .mac, installed: [])
        XCTAssertEqual(mac.map(\.title), ["\(GamePlatform.mac.name) · 1.4.5", "\(GamePlatform.windows.name) · 1.5.2"])
        XCTAssertEqual(mac.map(\.isSelected), [true, false])

        let windows = options(chosen: .windows, installed: [.mac])
        XCTAssertEqual(windows.first?.title, GamePlatform.mac.label(detail: L10n.string("ui.game.build_installed")))
        XCTAssertEqual(windows.map(\.isSelected), [false, true])
    }

    @MainActor
    func testDownloadMenuChangesTheVersionWithoutStartingTheDownload() async throws {
        var game = GogGames.game("1", title: "Game")
        game.macos = true
        let session = GogTestSession(credentials: GogGames.credentials("current"), games: [game])
        let backend = FakeInstallations<GogGames>()
        let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let model = GogModel(directory: directory, keychain: MemoryStore(GogGames.credentials("current")),
                             restore: { _ in session }, gameSessions: GameSessions(),
                             installations: GogModel.installations(backend))
        await model.start()
        defer { model.signOut() }
        await session.holdNextDetails()
        model.open(game)
        try await eventually { await session.detailsCalls.count == 1 }
        let page = GamePageAction(model: model, game: game)
        let fixture = ManagementButtonWindow(page)
        defer { fixture.close() }
        await fixture.prepare()
        let single = fixture.host.fittingSize

        await session.completeDetails(1, with: WebGameDetails(platform: .mac, bothBuilds: true,
                                                              installationBytes: 123, macosVersion: "1.4.5",
                                                              windowsVersion: "1.5.2"))
        try await eventually { !model.isLoadingGameDetails }
        await fixture.prepare()
        XCTAssertEqual(model.installations.selectedBuildChoice?.chosen, .mac)
        let mac = try XCTUnwrap(model.installations.selectedAction)
        XCTAssertEqual(page.subtitle(for: mac), "\(GamePlatform.mac.name) · 1.4.5")
        let split = fixture.host.fittingSize
        XCTAssertGreaterThan(split.width, single.width)
        XCTAssertEqual(split.height, single.height, accuracy: 0.5)
        XCTAssertGreaterThan(split.height, 44, "The platform sits below the capsule")

        try fixture.click(at: (single.width + split.width) / 2)
        try await eventually { fixture.popover != nil }
        XCTAssertEqual(model.installations.selectedBuildChoice?.chosen, .mac)
        XCTAssertTrue(backend.actions.isEmpty)
        try fixture.clickPlatform(.windows)
        try await eventually { model.installations.selectedBuildChoice?.chosen == .windows && fixture.popover == nil }
        await fixture.prepare()
        XCTAssertTrue(backend.actions.isEmpty)
        let windows = try XCTUnwrap(model.installations.selectedAction)
        XCTAssertEqual(page.subtitle(for: windows), "\(GamePlatform.windows.name) · 1.5.2")
        XCTAssertEqual(fixture.host.fittingSize, split)
        try fixture.click(at: single.width / 2)
        XCTAssertEqual(backend.actions, [.installBuild(game.product, .windows)])

        backend.publish {
            $0.downloading = true
            $0.transferGame = game.id
            $0.resumable = game.id
            $0.resumableBuild = .windows
            $0.resumableVersion = GameVersion()
            $0.gate = .transfer(game.id)
            $0.transfer = GameTransfer(game: game.id, state: .downloading, completedBytes: 80, totalBytes: 100,
                                       networkBytes: 80, contentBytes: 80, currentFile: "", message: "")
        }
        try await eventually { model.installations.selectedAction?.kind == .transferring(.files) }
        await fixture.prepare()
        let transfer = try XCTUnwrap(model.installations.selectedAction)
        XCTAssertEqual(page.subtitle(for: transfer), page.subtitle(for: windows))
        XCTAssertNil(page.buildMenu(for: transfer))
        XCTAssertEqual(fixture.host.fittingSize.height, split.height, accuracy: 0.5)
    }

    @MainActor
    func testManagementControlKeepsASquareFootprint() async {
        let fixture = ManagementButtonWindow(
            GameManagementButton(gameName: "Portal 2", canVerify: true, canRemove: true, verify: {}, remove: {}, directory: "/Applications")
        )
        defer { fixture.close() }
        await fixture.prepare()

        XCTAssertEqual(fixture.host.fittingSize.width, 36, accuracy: 0.5)
        XCTAssertEqual(fixture.host.fittingSize.height, 36, accuracy: 0.5)
    }

    @MainActor
    func testManagementAccessibilityNamesTheGameAndReflectsAvailability() async throws {
        for isAvailable in [true, false] {
            let fixture = ManagementButtonWindow(
                GameManagementButton(gameName: "Portal 2", canVerify: isAvailable, canRemove: isAvailable, verify: {}, remove: {}, directory: "/Applications")
            )
            defer { fixture.close() }
            await fixture.prepare()

            guard let element = accessibilityElement(in: fixture.host, identifier: "game-management-menu") else {
                throw XCTSkip("This macOS host does not expose the SwiftUI menu through in-process accessibility")
            }
            // A SwiftUI menu names itself in its title, as an attributed string.
            let names = ["accessibilityLabel", "accessibilityTitle"].compactMap { name in
                let value = attribute(name, of: element)
                return value as? String ?? (value as? NSAttributedString)?.string
            }
            XCTAssertTrue(names.contains(L10n.string("ui.game.manage_named", "Portal 2")))
            if let control = element as? NSControl {
                XCTAssertEqual(control.isEnabled, isAvailable)
            } else if let enabled = attribute("isAccessibilityEnabled", of: element) as? NSNumber {
                XCTAssertEqual(enabled.boolValue, isAvailable)
            } else {
                throw XCTSkip("The SwiftUI menu does not expose its enabled state through in-process accessibility")
            }
        }
    }

    @MainActor
    func testRenderManagementControlBesideLaunch() async throws {
        let fixture = ManagementButtonWindow(
            HStack(spacing: 10) {
                GameActionButton(
                    action: GameAction(kind: .launch, title: L10n.string("model.game.launch"), isAvailable: true,
                                       launches: true),
                    gameName: "Portal 2"
                )
                GameManagementButton(gameName: "Portal 2", canVerify: true, canRemove: true, verify: {}, remove: {}, directory: "/Applications")
            }
            .padding(18)
            .environment(\.colorScheme, .dark)
            .background(ObeliskPalette(colorScheme: .dark).background)
        )
        defer { fixture.close() }
        await fixture.prepare()

        try fixture.png().write(to: URL(fileURLWithPath: "/tmp/obelisk-game-management-preview.png"))
    }

    @MainActor
    func testTheLaunchRowShowsTheGameSNote() async throws {
        let metrics = GameMetrics(isInstalled: true, size: "33,4 Go", lastPlayed: nil, playtime: nil,
                                  achievements: GameAchievementsModel(storeID: "steam", describe: SteamModel.message))
        func row(_ note: String?) -> some View {
            GameLaunchRow(metrics: metrics, note: note) {
                GameActionButton(
                    action: GameAction(kind: .launch, title: L10n.string("model.game.launch"), isAvailable: true,
                                       launches: true),
                    gameName: "Team Fortress 2"
                )
            }
            .padding(18)
            .frame(width: 760)
            .environment(\.colorScheme, .dark)
            .background(ObeliskPalette(colorScheme: .dark).background)
        }
        let plain = ManagementButtonWindow(row(nil))
        defer { plain.close() }
        await plain.prepare()
        let noted = ManagementButtonWindow(row("Plays offline and on LAN servers that allow insecure players."))
        defer { noted.close() }
        await noted.prepare()

        // The note adds its caption and a line under the metrics.
        XCTAssertGreaterThan(noted.host.fittingSize.height, plain.host.fittingSize.height + 20)
    }

    @MainActor
    private func attribute(_ name: String, of element: NSObject) -> Any? {
        element.responds(to: NSSelectorFromString(name)) ? element.value(forKey: name) : nil
    }

    @MainActor
    private func accessibilityElement(in root: Any, identifier: String, depth: Int = 0) -> NSObject? {
        guard depth < 30, let element = root as? NSObject else { return nil }
        if attribute("accessibilityIdentifier", of: element) as? String == identifier { return element }
        let children = (attribute("accessibilityChildren", of: element) as? [Any] ?? [])
            + (attribute("accessibilityChildrenInNavigationOrder", of: element) as? [Any] ?? [])
            + ((root as? NSView)?.subviews ?? [])
        for child in children {
            if let match = accessibilityElement(in: child, identifier: identifier, depth: depth + 1) { return match }
        }
        return nil
    }
}

@MainActor
private final class ManagementButtonWindow {
    let host: NSView
    private let window: NSWindow
    var popover: NSWindow? { window.childWindows?.first(where: \.isVisible) }

    init<Content: View>(_ content: Content) {
        host = NSHostingView(rootView: content)
        let rect = NSRect(x: -20_000, y: -20_000, width: 300, height: 80)
        window = NSWindow(contentRect: rect, styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.sharingType = .none
        window.contentView = host
        window.setFrameOrigin(rect.origin)
        window.orderBack(nil)
    }

    func prepare() async {
        for _ in 0..<3 {
            await withCheckedContinuation { continuation in
                DispatchQueue.main.async { continuation.resume() }
            }
            host.layoutSubtreeIfNeeded()
            let size = host.fittingSize
            if size.width > 0 && size.height > 0 { window.setContentSize(size) }
            window.displayIfNeeded()
        }
    }

    func click(at x: CGFloat) throws {
        try click(in: window, at: host.convert(NSPoint(x: x, y: host.bounds.midY), to: nil))
    }

    func clickPlatform(_ platform: GamePlatform) throws {
        // AppKit measures y from the bottom. Mac is the top row.
        let window = try XCTUnwrap(popover)
        let bounds = window.contentLayoutRect
        let y = bounds.minY + bounds.height * (platform == .mac ? 0.75 : 0.25)
        try click(in: window, at: NSPoint(x: bounds.midX, y: y))
    }

    private func click(in window: NSWindow, at point: NSPoint) throws {
        let time = ProcessInfo.processInfo.systemUptime
        let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [],
                                                    timestamp: time, windowNumber: window.windowNumber,
                                                    context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        let up = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: point, modifierFlags: [],
                                                  timestamp: time + 0.001, windowNumber: window.windowNumber,
                                                  context: nil, eventNumber: 2, clickCount: 1, pressure: 0))
        NSApp.postEvent(up, atStart: true)
        window.sendEvent(down)
        if let release = NSApp.nextEvent(matching: .leftMouseUp, until: Date(), inMode: .default, dequeue: true) {
            window.sendEvent(release)
        }
    }

    func png() throws -> Data {
        let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: bitmap)
        return try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
    }

    func close() { window.close() }
}
