import Foundation
import XCTest
@testable import Obelisk

/// Installations as Swift forwards their settings and actions, and the running
/// game's Quit, over installations and Game sessions the test drives. Steam
/// stands in for every storefront; Rust's own suite covers the rules behind them.
@MainActor
final class GameInstallationsTests: XCTestCase {
    func testTheAutomaticUpdatesSettingReachesEachConnectionBeforeItsFirstCheck() throws {
        let fixture = InstallationsFixture()
        let installations = fixture.connect()
        installations.updatesAutomatically = true
        XCTAssertEqual(fixture.backend.calls.last, .automaticUpdates(true))

        _ = fixture.connect()
        let calls = fixture.backend.calls
        let setting = try XCTUnwrap(calls.firstIndex(of: .automaticUpdates(true)))
        XCTAssertLessThan(setting, try XCTUnwrap(calls.firstIndex(of: .checkUpdates)))
    }

    func testVerifyingAnInstallationRunsItsTransferInPlace() async throws {
        let fixture = InstallationsFixture()
        let installations = fixture.connect()

        installations.verify(fixture.receipt)

        XCTAssertEqual(fixture.backend.actions, [.update(fixture.receipt)], "Rust repairs or updates the installed build")
    }

    func testRatingProfileStaysWithTheSelectedWindowsInstallationAndAccount() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect(platform: .windows)
        XCTAssertNil(installations.ratingInstallation(for: 620))
        let receipt = InstallationReceipt<UInt32>.steam(appId: 620, name: "Portal 2", directory: "/fixture/windows",
                                                        platform: .windows)
        fixture.backend.publish { $0.receipts = [receipt] }
        try await eventually { installations.selectedReceipt == receipt }
        XCTAssertNil(installations.ratingInstallation(for: 999))
        let target = try XCTUnwrap(installations.ratingInstallation(for: 620))
        let choices = LaunchChoices(engine: .linux)
        _ = try await target.load()
        _ = try await target.save(choices)
        XCTAssertEqual(fixture.backend.actions, [.launchSettings(receipt), .setLaunchSettings(receipt, choices)])

        let other = fixture.selection(999, platform: .windows)
        installations.selection = { other }
        _ = try await target.save(choices)
        XCTAssertEqual(fixture.backend.actions.count, 2)

        _ = fixture.connect(platform: .windows)
        fixture.backend.publish { $0.receipts = [receipt] }
        try await eventually { installations.selectedReceipt == receipt }
        _ = try await target.load()
        _ = try await target.save(choices)
        XCTAssertTrue(fixture.backend.actions.isEmpty)
    }

    func testFailedLaunchFollowsOnlyTheAccountAndVersionThatPlayed() async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect(platform: .windows)
        let selection = fixture.selection(252950, platform: .windows)
        installations.selection = { selection }
        let receipt = InstallationReceipt<UInt32>.steam(appId: 252950, name: "Rocket League", directory: "/fixture/rl",
                                                        platform: .windows)
        fixture.backend.publish { $0.receipts = [receipt] }
        try await eventually { installations.selectedReceipt == receipt }

        func end(account: UInt64 = 42, installation: String, failed: Bool = true) -> GamePlayed {
            var session = GameSessionState.steam(appID: 252950, accountID: account, phase: .finished)
            let played = GamePlayed(launchOptions: LaunchChoices(engine: .rosetta, graphics: .dxmt, rayTracing: false,
                                                                renderPercent: 100, scrollPercent: 100, gameMode: true),
                                    voile: nil, installation: installation, failure: failed ? .startup : nil)
            session.played = played
            fixture.sessions.fake.publish { $0.last = session }
            fixture.sessions.refresh()
            return played
        }

        _ = end(account: 17, installation: receipt.id)
        XCTAssertNil(installations.failedLaunch(for: 252950, ratings: nil))
        _ = end(installation: receipt.id + "@beta")
        XCTAssertNil(installations.failedLaunch(for: 252950, ratings: nil))
        _ = end(installation: receipt.id)
        let failed = try XCTUnwrap(installations.failedLaunch(for: 252950, ratings: nil))
        let target = try XCTUnwrap(installations.ratingInstallation(for: 252950, after: failed.id))
        let played = end(installation: receipt.id, failed: false)
        XCTAssertNil(installations.failedLaunch(for: 252950, ratings: nil))
        _ = try await target.save(LaunchChoices())
        XCTAssertTrue(fixture.backend.actions.isEmpty)

        // A launcher can exit with status zero even when the game never opened.
        let suite = "ObeliskTests.Recommendation.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let ratings = CompatibilityRatings(defaults: defaults, loadReviews: { _, _ in
            XCTFail("Use the available built-in profile before fetching reviews")
            return RatingPage(reviews: [], next: nil)
        }, submit: { review in
            CompatibilityScore(game: review.game, slug: "rl", rating: 1, count: 1)
        })
        ratings.finished(played, id: "252950", title: receipt.name, store: .steam)
        XCTAssertNil(installations.failedLaunch(for: 252950, ratings: ratings))
        let draft = try XCTUnwrap(ratings.draft)
        draft.rating = 1
        await ratings.send(draft)
        let reported = try XCTUnwrap(installations.failedLaunch(for: 252950, ratings: ratings))
        #if DEBUG
        var current = DeveloperModals.launchSettings(played.launchOptions)
        current.defaultEngine = .linux
        current.recommended = LaunchChoices(engine: .linux, graphics: .dxmt, renderPercent: 100, gameMode: true)
        fixture.backend.settings = current
        let offer = await installations.recommendation(for: 252950, session: reported.id, ratings: ratings)
        guard case .profile(let prompt) = offer else { return XCTFail("Missing built-in profile") }
        XCTAssertEqual(prompt.recommendation.proposed.engine, .linux)
        XCTAssertNil(prompt.recommendation.community)
        let reopened = await installations.recommendation(for: 252950, session: reported.id, ratings: ratings)
        XCTAssertNil(reopened, "Reopening the game page must not present a dismissed sheet again")
        XCTAssertEqual(fixture.backend.actions, [.launchSettings(receipt)])
        #endif
    }

    #if DEBUG
    func testBuiltInFailureUsesTheBestRemainingProfileThenOffersOnlySOS() async throws {
        try await checkRecovery(game: 252950, hasProfile: true)
    }

    func testUnlistedGameGoesStraightToCommunityAndNeverOffersAFailedProfile() async throws {
        try await checkRecovery(game: 42, hasProfile: false)
    }

    private func checkRecovery(game: UInt32, hasProfile: Bool) async throws {
        let fixture = InstallationsFixture()
        defer { fixture.finish() }
        let installations = fixture.connect(platform: .windows)
        let selection = fixture.selection(game, platform: .windows)
        installations.selection = { selection }
        let receipt = InstallationReceipt<UInt32>.steam(appId: game, name: "Game", directory: "/fixture/game",
                                                        platform: .windows)
        fixture.backend.publish { $0.receipts = [receipt] }
        try await eventually { installations.selectedReceipt == receipt }

        let initial = LaunchChoices(engine: .linux, graphics: .dxmt, rayTracing: false, renderPercent: 100,
                                    scrollPercent: 100, gameMode: true)
        var alternative = initial
        alternative.engine = .rosetta
        let reviews = [initial, alternative].enumerated().map { index, controls in
            PlayerRating(rating: 5 - index, comment: nil, receivedAt: 0, configuration: RatingConfiguration(
                chip: "M5", launchOptions: RatingOptions(controls), macosVersion: "27",
                obeliskVersion: "1.0", voileVersion: "v26"))
        }
        let suite = "ObeliskTests.Recovery.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let ratings = CompatibilityRatings(defaults: defaults, loadReviews: { request, _ in
            XCTAssertEqual(request, RatedGame(store: .steam, id: String(game), platform: .windows))
            return RatingPage(reviews: reviews, next: nil)
        })

        func crash(_ controls: LaunchChoices, recommended: LaunchChoices?) async -> LaunchRecovery? {
            var current = DeveloperModals.launchSettings(controls)
            current.defaultEngine = hasProfile ? .linux : .rosetta
            current.recommended = recommended
            fixture.backend.settings = current
            var session = GameSessionState.steam(appID: game, phase: .finished)
            session.played = GamePlayed(launchOptions: controls, voile: "v26", installation: receipt.id, failure: .startup)
            fixture.sessions.fake.publish { $0.last = session }
            fixture.sessions.refresh()
            return await installations.recommendation(for: game, session: session.id, ratings: ratings)
        }

        let first = await crash(initial, recommended: nil)
        guard case .profile(let prompt) = first else { return XCTFail("Missing alternative") }
        XCTAssertEqual(prompt.recommendation.community?.rating, 4)
        XCTAssertEqual(prompt.recommendation.community?.count, 1)
        XCTAssertEqual(prompt.recommendation.proposed.key, LaunchProfileKey(alternative))
        // When the game has a table entry, restoring it would repeat the first failure.
        let second = await crash(alternative, recommended: hasProfile ? initial : nil)
        guard case .report = second else { return XCTFail("Both profiles failed") }
        let applied = try await prompt.apply()
        XCTAssertFalse(applied)
        XCTAssertFalse(fixture.backend.actions.contains { if case .setLaunchSettings = $0 { return true }; return false })
    }
    #endif

    // MARK: Quitting the running game

    func testForceQuitIsOfferedForAWhileThenTheGameMayBeAskedToQuitAgain() async throws {
        let quitting = FakeQuitting()
        let sessions = SteamGameSessions(quitting: quitting.quitting)
        let running = GameSessionState.steam(appID: 620)
        sessions.fake.show(running)
        try await eventually { sessions.quitStage == .quit }
        await sessions.quit()
        try await eventually { quitting.waiting == 1 }
        quitting.wake()
        try await eventually { sessions.quitStage == .forceQuit && quitting.waiting == 1 }
        XCTAssertEqual(quitting.delays, [.seconds(10), .seconds(60)])

        // The game asked its player to save first, and plays on.
        quitting.wake()
        try await eventually { sessions.quitStage == .quit }
        XCTAssertNil(sessions.quitRequest)
        await sessions.quit()
        XCTAssertEqual(sessions.quitStage, .closing)
        XCTAssertEqual(sessions.fake.quits, [running.id, running.id])
        XCTAssertEqual(sessions.fake.forceQuits, [])
    }

    func testTheQuitRequestLivesInTheModelForItsSessionOnly() async throws {
        let sessions = SteamGameSessions(quitting: GameQuitting(delay: .seconds(60), quitMacApps: { _ in false }))
        let first = GameSessionState.steam(appID: 620)
        sessions.fake.show(first)
        try await eventually { sessions.quitStage == .quit }
        await sessions.forceQuit()
        XCTAssertEqual(sessions.fake.forceQuits, [], "A game is asked to quit first")

        await sessions.quit()
        // Any page shown later reads the same stage, whatever it showed before.
        XCTAssertEqual(sessions.quitStage, .closing)
        XCTAssertEqual(sessions.quitRequest?.session, first.id)
        await sessions.quit()
        await sessions.forceQuit()
        XCTAssertEqual(sessions.fake.quits, [first.id])
        XCTAssertEqual(sessions.fake.forceQuits, [], "Not before the game had its time")

        let second = GameSessionState.steam(appID: 620)
        sessions.fake.show(second)
        try await eventually { sessions.active?.id == second.id }
        XCTAssertNil(sessions.quitRequest)
        XCTAssertEqual(sessions.quitStage, .quit)
        var reconnecting = second
        reconnecting.reconnecting = true
        sessions.fake.show(reconnecting)
        try await eventually { sessions.active?.reconnecting == true }
        XCTAssertNil(sessions.quitStage, "A session reconnecting to its supervisor is asked nothing")
    }

    func testAGameGetsTenSecondsToCloseThenAMinuteToBeForced() {
        XCTAssertEqual(GameQuitting().delay, .seconds(10))
        XCTAssertEqual(GameQuitting().window, .seconds(60))
    }

    func testOnlyAMacAppRunningFromTheGameIsAskedToQuit() {
        XCTAssertFalse(GameQuitting.quitApps(in: []))
        XCTAssertFalse(GameQuitting.quitApps(in: ["/nonexistent/obelisk-test-installation"]))
    }
}
