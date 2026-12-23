import Foundation
import XCTest
@testable import Obelisk

/// The versions of a game its page shows and installs beside each other,
/// over installations the test drives. Steam stands in for every storefront
/// that offers versions; Rust's own suite covers the rules behind them.
@MainActor
final class GameVersionTests: XCTestCase {
    private let beta = GameVersion(branch: "beta")

    func testSwitchingPlatformsIgnoresALateCatalogAndKeepsLocalVersionsOffline() async throws {
        let mac = GameSessionGate<[OfferedVersion]>()
        let windows = OfferedVersion(version: GameVersion(), buildName: "1.5.2", description: nil,
                                     buildId: nil, updatedAt: nil, sizeBytes: nil)
        let sheet = GameVersionsModel(
            platform: .mac,
            choices: { platform in
                GameVersionChoices(offersBoth: true, local: platform == .mac ? [self.beta] : [],
                                   show: { _ in XCTFail("Browsing must not change the page") },
                                   install: { _ in XCTFail("Browsing must not download") })
            },
            describe: { _ in "Offline" },
            load: { platform in
                if platform == .mac { return try await mac.wait() }
                return [windows]
            }
        )
        let first = Task { await sheet.appear() }
        try await eventually { await mac.requests == 1 }
        sheet.selectPlatform(.windows)
        await sheet.appear()
        await mac.fail(WebAccountError.Network)
        await first.value
        let loaded = try XCTUnwrap(sheet.listing)
        XCTAssertNil(loaded.error)
        XCTAssertEqual(loaded.versions, [windows])

        sheet.selectPlatform(.mac)
        XCTAssertNil(sheet.listing)
        await sheet.appear()
        let offline = try XCTUnwrap(sheet.listing)
        XCTAssertEqual(offline.error, "Offline")
        XCTAssertEqual(offline.versions.map(\.version), [beta])
    }

    private func betaReceipt(_ fixture: InstallationsFixture) -> InstallationReceipt<UInt32> {
        InstallationReceipt(id: "620-macos@beta", gameID: 620, name: fixture.receipt.name,
                            directory: "/fixture/Games/Steam/steam-620-macos-beta", platform: .mac, totalBytes: 120,
                            version: beta)
    }

    private func windowsReceipt(_ fixture: InstallationsFixture) -> InstallationReceipt<UInt32> {
        .steam(appId: 620, name: fixture.receipt.name, directory: "/fixture/Games/Steam/steam-620-windows",
               platform: .windows)
    }

    private func offerBothBuilds(_ fixture: InstallationsFixture) {
        var both = fixture.selection(620)
        both.bothBuilds = true
        fixture.installations.selection = { both }
    }

    func testAnInterruptedWindowsDownloadCanBeShownWithoutRestartingIt() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        offerBothBuilds(fixture)
        let interrupted = windowsReceipt(fixture)
        fixture.backend.publish { $0.incomplete = [interrupted] }
        try await eventually { installations.incompleteReceipts == [interrupted] }
        XCTAssertEqual(installations.selectedReceipt, fixture.receipt)
        XCTAssertNil(installations.downloadBuildChoice)

        let choices = installations.versionChoices(of: 620, platform: .windows)
        XCTAssertEqual(choices.local, [interrupted.version])
        try XCTUnwrap(choices.show)(interrupted.version)

        XCTAssertEqual(installations.selectedIncompleteReceipt, interrupted)
        XCTAssertEqual(installations.selectedAction?.kind, .download(.resume))
        XCTAssertTrue(installations.canDiscardSelectedGame)
        XCTAssertEqual(ShownVersions(installations)?.others, [fixture.receipt])
        XCTAssertTrue(fixture.backend.actions.isEmpty)
    }

    func testOldSheetActionsCannotChangeAnotherGame() throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        offerBothBuilds(fixture)
        let choices = installations.versionChoices(of: 620, platform: .windows)
        let another = InstallationSelection<SteamGames>(
            game: 730, platform: .windows, offer: .steam(appId: 730, name: "Another game", language: "english")
        )
        installations.selection = { another }

        try XCTUnwrap(choices.install)(beta)
        XCTAssertEqual(installations.shownSelection()?.game, 730)
        XCTAssertEqual(installations.shownSelection()?.version, GameVersion())
        XCTAssertTrue(fixture.backend.actions.isEmpty)
    }

    func testTheMenuMarksOnlyTheVersionEachPlatformWillShowAsInstalled() async throws {
        let fixture = InstallationsFixture(installed: false)
        defer { fixture.finish() }
        let installations = fixture.connect()
        offerBothBuilds(fixture)
        var branch = windowsReceipt(fixture)
        branch.version = beta
        fixture.backend.publish { $0.receipts = [branch] }
        try await eventually { installations.selectedReceipt == branch }
        XCTAssertNil(installations.downloadBuildChoice)

        installations.chooseVersion(GameVersion(), platform: .windows)
        XCTAssertEqual(installations.downloadBuildChoice, GameBuildChoice(chosen: .windows, installed: []))
        installations.chooseVersion(GameVersion(), platform: .mac)
        XCTAssertEqual(installations.downloadBuildChoice, GameBuildChoice(chosen: .mac, installed: [.windows]))
        XCTAssertEqual(ShownVersions(installations)?.others, [branch])
        XCTAssertTrue(fixture.backend.actions.isEmpty)
    }

    func testTheWindowsBetaInstallsBesideTheMacGame() {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        offerBothBuilds(fixture)
        XCTAssertEqual(installations.selectedReceipt, fixture.receipt)

        installations.installVersion(beta, platform: .windows)

        XCTAssertEqual(fixture.backend.actions, [.installVersion(fixture.offer(), .windows, beta)])
        XCTAssertEqual(installations.shownSelection()?.platform, .windows)
        XCTAssertEqual(installations.shownSelection()?.version, beta)
        XCTAssertNil(installations.selectedReceipt)
        XCTAssertEqual(ShownVersions(installations)?.others, [fixture.receipt])
    }

    func testShowingAnInstalledVersionSelectsItsPlatformWithoutDownloading() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        let macBeta = betaReceipt(fixture)
        let windows = windowsReceipt(fixture)
        fixture.backend.publish { $0.receipts = [fixture.receipt, macBeta, windows] }
        try await eventually { installations.receipts.count == 3 }

        let choices = installations.versionChoices(of: 620, platform: .windows)
        try XCTUnwrap(choices.show)(GameVersion())
        XCTAssertEqual(installations.selectedReceipt, windows)
        XCTAssertEqual(ShownVersions(installations)?.others, [fixture.receipt, macBeta])
        let mac = installations.versionChoices(of: 620, platform: .mac)
        try XCTUnwrap(mac.show)(beta)
        XCTAssertEqual(installations.selectedReceipt, macBeta)
        XCTAssertEqual(ShownVersions(installations)?.others, [fixture.receipt, windows])
        XCTAssertTrue(fixture.backend.actions.isEmpty)
    }

    func testSwitchingInstallationsExchangesOnlyTheCoverAndTheChosenSlot() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        let alternate = betaReceipt(fixture)
        let windows = windowsReceipt(fixture)
        fixture.backend.publish { $0.receipts = [fixture.receipt, alternate, windows] }
        try await eventually { installations.receipts.count == 3 }

        let initial = try XCTUnwrap(ShownVersions(installations))
        XCTAssertEqual(initial.shown, fixture.receipt)
        XCTAssertFalse(initial.layout.exchangesCover(with: nil, reduceMotion: false))
        XCTAssertEqual(initial.others, [alternate, windows])

        // Both platforms have the current version. Only the second slot changes.
        installations.chooseVersion(windows.version, platform: windows.platform)
        let switched = try XCTUnwrap(ShownVersions(installations, previous: initial.layout))
        XCTAssertEqual(switched.shown, windows)
        XCTAssertEqual(switched.others, [alternate, fixture.receipt])
        XCTAssertTrue(switched.layout.exchangesCover(with: initial.layout, reduceMotion: false))
        XCTAssertFalse(switched.layout.exchangesCover(with: initial.layout, reduceMotion: true))

        installations.chooseVersion(alternate.version, platform: alternate.platform)
        let branch = try XCTUnwrap(ShownVersions(installations, previous: switched.layout))
        XCTAssertEqual(branch.shown, alternate)
        XCTAssertEqual(branch.others, [windows, fixture.receipt])
        XCTAssertTrue(branch.layout.exchangesCover(with: switched.layout, reduceMotion: false))
        XCTAssertTrue(fixture.backend.actions.isEmpty)
    }

    func testAnUnavailableOrLockedPlatformNeverInstallsTheVersionOnAnotherBuild() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        installations.installVersion(beta, platform: .windows)
        XCTAssertEqual(installations.selectedReceipt, fixture.receipt)
        XCTAssertTrue(fixture.backend.actions.isEmpty)

        offerBothBuilds(fixture)
        fixture.backend.publish {
            $0.downloading = true
            $0.transferGame = 620
            $0.gate = .transfer(620)
        }
        try await eventually { installations.selectedBuildChoice?.isLocked == true }
        installations.installVersion(beta, platform: .windows)
        XCTAssertEqual(installations.selectedReceipt, fixture.receipt)
        XCTAssertTrue(fixture.backend.actions.isEmpty)
    }

    func testSwitchingPlatformsDoesNotInstallTheOtherPlatformsVersion() {
        let fixture = InstallationsFixture(installed: false)
        defer { fixture.finish() }
        let installations = fixture.connect()
        offerBothBuilds(fixture)
        installations.chooseVersion(beta)

        installations.chooseBuild(.windows)
        XCTAssertEqual(installations.shownSelection()?.version, GameVersion())
        XCTAssertTrue(fixture.backend.actions.isEmpty, "Choosing a platform never starts the download")
        installations.selectedAction?.perform()
        XCTAssertEqual(fixture.backend.actions, [.installBuild(fixture.offer(), .windows)])

        installations.chooseBuild(.mac)
        XCTAssertEqual(installations.shownSelection()?.version, beta)
        installations.selectedAction?.perform()
        XCTAssertEqual(fixture.backend.actions.last, .installVersion(fixture.offer(), .mac, beta))
    }

    func testAVersionInstallsBesideTheCurrentOneAndThePageShowsIt() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        XCTAssertEqual(installations.shownSelection()?.version, GameVersion())
        XCTAssertEqual(installations.receipts(of: 620, platform: .mac), [fixture.receipt])

        installations.installVersion(beta)
        XCTAssertEqual(fixture.backend.actions, [.installVersion(fixture.offer(), .mac, beta)],
                       "A version installs the build the page shows")
        XCTAssertEqual(installations.shownSelection()?.version, beta, "The page follows the version downloading")
        XCTAssertNil(installations.selectedReceipt)

        let beta = betaReceipt(fixture)
        fixture.backend.publish { $0.receipts = [fixture.receipt, beta] }
        try await eventually { installations.receipts.count == 2 }
        XCTAssertEqual(installations.selectedReceipt, beta)
        XCTAssertEqual(installations.receipts(of: 620, platform: .mac), [fixture.receipt, beta])
        installations.selectedAction?.perform()
        XCTAssertEqual(fixture.backend.actions.last, .launch(beta))

        installations.chooseVersion(GameVersion())
        XCTAssertEqual(installations.selectedReceipt, fixture.receipt)
        installations.selectedAction?.perform()
        XCTAssertEqual(fixture.backend.actions.last, .launch(fixture.receipt))
    }

    func testThePageOfAnUninstalledVersionShowsTheOthers() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        let beta = betaReceipt(fixture)
        fixture.backend.publish { $0.receipts = [fixture.receipt, beta] }
        try await eventually { installations.receipts.count == 2 }
        installations.chooseVersion(self.beta)
        XCTAssertEqual(installations.selectedReceipt, beta)

        installations.uninstall(beta)
        XCTAssertEqual(fixture.backend.actions.last, .uninstall(beta))
        fixture.backend.publish { $0.receipts = [fixture.receipt] }
        try await eventually { installations.receipts.count == 1 }
        XCTAssertEqual(installations.selectedReceipt, fixture.receipt)
    }

    func testAnInstalledVersionAskedAgainIsShownNotDownloaded() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        fixture.backend.publish { $0.receipts = [fixture.receipt, self.betaReceipt(fixture)] }
        try await eventually { installations.receipts.count == 2 }

        installations.installVersion(beta)

        XCTAssertEqual(fixture.backend.actions, [])
        XCTAssertEqual(installations.selectedReceipt?.version, beta)
    }

    func testTheLibraryPlaysTheVersionLastPlayed() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        let beta = betaReceipt(fixture)
        fixture.backend.publish { $0.receipts = [beta, fixture.receipt] }
        try await eventually { installations.receipts.count == 2 }
        let library = { GameActions(installations, in: .library)(fixture.selection(620)) }

        // Never played, the current version plays.
        XCTAssertEqual(installations.receiptToLaunch(for: 620, preferring: .mac), fixture.receipt)
        library().perform()
        XCTAssertEqual(fixture.backend.actions.last, .launch(fixture.receipt))

        installations.chooseVersion(self.beta)
        installations.selectedAction?.perform()
        XCTAssertEqual(fixture.backend.actions.last, .launch(beta))
        XCTAssertEqual(installations.receiptToLaunch(for: 620, preferring: .mac), beta)
        library().perform()
        XCTAssertEqual(fixture.backend.actions.last, .launch(beta))
    }

    func testAStoppedDownloadResumesOnlyOnItsOwnVersionsPage() async throws {
        let fixture = InstallationsFixture(installed: false)
        defer { fixture.finish() }
        let installations = fixture.connect()
        let stopped = InstallationReceipt<UInt32>(id: "620-macos@beta", gameID: 620, name: fixture.receipt.name,
                                                  directory: "/fixture/Games/Steam/steam-620-macos-beta",
                                                  platform: .mac, totalBytes: 0, needsVerification: true,
                                                  version: beta)
        fixture.backend.publish {
            $0.incomplete = [stopped]
            $0.resumable = 620
            $0.resumableBuild = .mac
            $0.resumableVersion = self.beta
        }
        try await eventually { !installations.incompleteReceipts.isEmpty }
        // The page opens on the version whose download stopped.
        XCTAssertEqual(installations.shownSelection()?.version, beta)
        XCTAssertEqual(installations.selectedAction?.kind, .download(.resume))

        installations.chooseVersion(GameVersion())
        XCTAssertEqual(installations.selectedAction?.kind, .download(.install),
                       "The current version starts its own download")
        installations.selectedAction?.perform()
        XCTAssertEqual(fixture.backend.actions, [.install(fixture.offer())])
    }

    func testAQueuedVersionLeavesTheOthersFreeToLaunch() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect()
        fixture.backend.publish {
            $0.queued = [620]
            $0.queuedBuilds = [620: .mac]
            $0.queuedVersions = [620: self.beta]
        }
        try await eventually { installations.isQueued(620) }

        XCTAssertEqual(installations.selectedAction?.kind, .launch)
        installations.chooseVersion(beta)
        XCTAssertEqual(installations.selectedAction?.kind, .queued)
    }

    func testAVersionIsNamedByItsBuildElseItsBranch() {
        XCTAssertEqual(GameVersion().title, L10n.string("ui.game.version_current"))
        XCTAssertEqual(beta.title, "beta")
        let past = GameVersion(branch: nil, build: GamePastBuild(id: "58989493373906337", name: "2.31a"))
        XCTAssertEqual(past.title, "2.31a")
        XCTAssertTrue(past.isPinned)
        XCTAssertEqual(GameVersion(build: GamePastBuild(id: "3161", name: "")).title, "3161")
    }

    func testAnInstalledBranchShowsItsBuildSwitchAfterRestartWithoutTheVersionsSheet() async throws {
        let branch = GameVersion(branch: "x86-64")
        let game = SteamGame(appId: 4000, name: "Garry's Mod", iconHash: "", lastPlayed: 0, playtimeMinutes: 0)
        let receipt = InstallationReceipt<UInt32>(
            id: "4000-macos@x86-64", gameID: game.appId, name: game.name,
            directory: "/fixture/Games/Steam/steam-4000-macos-x86-64", platform: .mac,
            totalBytes: 7_000_000_000, version: branch
        )
        let session = VersionFixtureSession(
            games: [game],
            details: SteamGameDetails(appId: game.appId, name: game.name, platform: .windows,
                                      windowsBytes: 6_000_000_000, macosBytes: 0),
            versions: [[OfferedVersion(version: branch, buildName: "", description: nil, buildId: nil,
                                       updatedAt: nil, sizeBytes: 7_000_000_000,
                                       windowsBytes: 6_000_000_000, macosBytes: 7_000_000_000)]]
        )
        let model = versionFixtureModel(session: session, receipts: [receipt])
        await model.start()
        model.open(game)

        try await eventually { model.versionBytes[branch] != nil && model.details != nil }

        XCTAssertEqual(model.platform, .windows, "The public Steam page names Windows")
        XCTAssertEqual(model.versionBytes[branch]?[.mac], 7_000_000_000)
        XCTAssertEqual(model.versionBytes[branch]?[.windows], 6_000_000_000)
        XCTAssertEqual(session.requestedPlatforms, [.mac], "The installed branch's build is read on open")
        XCTAssertEqual(model.installations.shownSelection()?.version, branch)
        XCTAssertEqual(model.installations.selectedBuildChoice, GameBuildChoice(chosen: .mac, installed: [.mac]))
    }

    func testVersionBytesReplaceAFormerBuildForTheSameVersion() async throws {
        let branch = GameVersion(branch: "beta")
        let game = SteamGame(appId: 620, name: "Portal 2", iconHash: "", lastPlayed: 0, playtimeMinutes: 0)
        let first = OfferedVersion(version: branch, buildName: "", description: nil, buildId: nil,
                                   updatedAt: nil, sizeBytes: 120, windowsBytes: 100, macosBytes: 120)
        let second = OfferedVersion(version: branch, buildName: "", description: nil, buildId: nil,
                                    updatedAt: nil, sizeBytes: 90, windowsBytes: 90, macosBytes: nil)
        let session = VersionFixtureSession(
            games: [game],
            details: SteamGameDetails(appId: game.appId, name: game.name, platform: .mac,
                                      windowsBytes: 12_000, macosBytes: 11_000),
            versions: [[first], [second]]
        )
        let model = versionFixtureModel(session: session, receipts: [])
        await model.start()
        model.open(game)

        _ = try await model.versions(of: game, platform: .mac)
        XCTAssertEqual(model.versionBytes[branch]?[.mac], 120)
        XCTAssertEqual(model.versionBytes[branch]?[.windows], 100)
        _ = try await model.versions(of: game, platform: .mac)
        XCTAssertNil(model.versionBytes[branch]?[.mac], "A build the branch no longer offers is gone")
        XCTAssertEqual(model.versionBytes[branch]?[.windows], 90)
    }

    func testANonCurrentVersionSizeNeverFallsBackToPublicDetailsBytes() {
        let branch = GameVersion(branch: "beta")
        var selection = InstallationSelection<SteamGames>(game: 620, platform: .mac, offer: nil)
        selection.version = branch
        let details = SteamGameDetails(appId: 620, name: "Portal 2", platform: .mac,
                                       windowsBytes: 12_000, macosBytes: 11_000)

        XCTAssertEqual(SteamGameDetailView.estimatedBytes(for: selection, platform: .mac, details: details), 0)
        selection.versionBytes[branch] = [.mac: 7_000]
        XCTAssertEqual(SteamGameDetailView.estimatedBytes(for: selection, platform: .mac, details: details), 7_000)
        selection.versionBytes[branch] = [.mac: 0, .windows: 9_000]
        XCTAssertEqual(SteamGameDetailView.estimatedBytes(for: selection, platform: .mac, details: details), 0)

        selection.version = GameVersion()
        XCTAssertEqual(SteamGameDetailView.estimatedBytes(for: selection, platform: .mac, details: details), 11_000)
        XCTAssertEqual(SteamGameDetailView.estimatedBytes(for: selection, platform: .windows, details: details), 12_000)
    }
}

/// A signed-in Steam model for the version tests, over a session whose
/// `versions` calls return the queued answers.
@MainActor
private func versionFixtureModel(session: VersionFixtureSession,
                                 receipts: [InstallationReceipt<UInt32>]) -> SteamModel {
    SteamModel(
        directory: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString),
        keychain: MemoryStore<SteamCredentials>(SteamCredentials(accountName: "Fixture", steamId: 42,
                                                                  refreshToken: "test-only")),
        connect: { _ in session },
        news: { _ in [] },
        localeIdentifier: "en-US",
        gameSessions: SteamGameSessions(),
        installations: SteamModel.installations(FakeInstallations(receipts: receipts))
    )
}

private final class VersionFixtureSession: SteamSessionProtocol, @unchecked Sendable {
    private let lock = NSLock()
    private let library: [SteamGame]
    private let gameDetails: SteamGameDetails
    private var responses: [[OfferedVersion]]
    private var requested: [GamePlatform] = []

    init(games: [SteamGame], details: SteamGameDetails, versions: [[OfferedVersion]] = []) {
        library = games
        gameDetails = details
        responses = versions
    }

    func games() async throws -> [SteamGame] { library }
    func platforms(appIds: [UInt32], language: String) async throws -> [SteamGamePlatforms] { [] }
    func profile() async throws -> SteamProfile { SteamProfile(displayName: nil, avatarUrl: nil) }
    func details(appId: UInt32, language: String) async throws -> SteamGameDetails { gameDetails }

    func versions(appId: UInt32, language: String, platform: GamePlatform) async throws -> [OfferedVersion] {
        lock.withLock {
            requested.append(platform)
            return responses.isEmpty ? [] : responses.removeFirst()
        }
    }

    var requestedPlatforms: [GamePlatform] {
        lock.withLock { requested }
    }
}
