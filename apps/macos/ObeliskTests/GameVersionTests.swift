import Foundation
import XCTest
@testable import Obelisk

/// The versions of a game its page shows and installs beside each other,
/// over installations the test drives. Steam stands in for every storefront
/// that offers versions; Rust's own suite covers the rules behind them.
@MainActor
final class GameVersionTests: XCTestCase {
    private let beta = GameVersion(branch: "beta")

    private func betaReceipt(_ fixture: InstallationsFixture) -> InstallationReceipt<UInt32> {
        InstallationReceipt(id: "620-macos@beta", gameID: 620, name: fixture.receipt.name,
                            directory: "/fixture/Games/Steam/steam-620-macos-beta", platform: .mac, totalBytes: 120,
                            version: beta)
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
}
