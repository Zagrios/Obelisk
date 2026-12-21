import SwiftUI
import XCTest
@testable import Obelisk

@MainActor
final class CompatibilityRatingsTests: XCTestCase {
    private var directory: URL!

    override func setUp() async throws {
        directory = FileManager.default.temporaryDirectory
            .appending(path: "ObeliskCompatibilityRatings-\(UUID().uuidString)", directoryHint: .isDirectory)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: directory)
    }

    private static let windows = GamePlayed(
        launchOptions: LaunchChoices(arguments: "-token secret", engine: .linux, graphics: .d3dMetal, rayTracing: false,
                                     renderPercent: 75, lowLatency: true, scrollPercent: 100, gameMode: true, frameCap: 60),
        voile: "v26.3.0-13"
    )

    #if DEBUG
    private func profileConfiguration(_ choices: LaunchChoices? = nil,
                                      arguments: [String] = []) -> RatingConfiguration {
        var config = choices ?? Self.windows.launchOptions
        config.graphics = .dxmt
        let options = RatingOptions(config, profileArguments: ["-dx12"], customArguments: arguments)
        return RatingConfiguration(chip: "Apple M5 Max", launchOptions: options, macosVersion: "27.0",
                                   obeliskVersion: "1.0", voileVersion: "v26")
    }

    func testArgumentImportOnlyAcceptsKnownSwitchesAndBoundedNumbers() {
        let arguments = RatingArgumentImport(["-DX12", "-novid", "-ResX=1920", "-h", "1080", "+fps_max", "120"])
        XCTAssertEqual(arguments.line, "-DX12 -novid -ResX=1920 -h 1080 +fps_max 120")
        XCTAssertFalse(arguments.skipped)
        let unsafe = RatingArgumentImport(["", "-exec", "settings.cfg", "+exec=cfg", "-dx12;quit", "-dx11 +exec",
                                           "-novid\n", "-DX11=1", "-w", "-1", "-h=9999", "-fps=1001",
                                           "-w=1=2", "-foo", "-connect", "localhost", "-mod", "My Mod",
                                           "-novid\" -exec", "-width", "01234", "-dx12\u{202e}", "-windowed"])
        XCTAssertEqual(unsafe.line, "-windowed")
        XCTAssertTrue(unsafe.skipped)
        XCTAssertNil(RatingArgumentImport(Array(repeating: "-novid", count: 100)).line)
        XCTAssertFalse(RatingArgumentImport([]).skipped)
    }

    func testCurrentSettingsBadgeFollowsTheAppliedConfigurationAcrossReviews() async {
        var local = Self.windows.launchOptions
        local.graphics = .dxmt
        local.arguments = "-dx11"
        var settings = DeveloperModals.launchSettings(local)
        let first = profileConfiguration(arguments: ["-dx11"])
        let second = profileConfiguration(arguments: ["-windowed"])
        let otherMac = RatingConfiguration(chip: "Apple M2", launchOptions: second.launchOptions,
                                           macosVersion: "15.0", obeliskVersion: "0.6", voileVersion: nil)
        let target = RatingInstallation(load: { settings }, save: {
            settings = DeveloperModals.launchSettings($0)
            return settings
        })
        XCTAssertTrue(RatingProfile.matches(first, current: settings))
        XCTAssertFalse(RatingProfile.matches(second, current: settings))
        let profile = RatingProfile(configuration: second, installation: target)
        await profile.preview()
        await profile.apply()
        XCTAssertFalse(RatingProfile.matches(first, current: settings))
        XCTAssertTrue(RatingProfile.matches(second, current: settings))
        XCTAssertTrue(RatingProfile.matches(otherMac, current: settings))
        settings.performanceHud.toggle()
        XCTAssertFalse(RatingProfile.matches(second, current: settings))
    }

    func testReviewCanImportOnlyTheDisplayedArgumentsWithNoOtherChanges() async {
        var local = Self.windows.launchOptions
        local.graphics = .dxmt
        local.arguments = "-local"
        var current = DeveloperModals.launchSettings(local)
        var writes = 0
        let target = RatingInstallation(load: { current }, save: {
            writes += 1
            current = DeveloperModals.launchSettings($0)
            return current
        })
        let config = profileConfiguration(arguments: ["-exec", "private.cfg", "-novid", "-w", "1920"])
        let profile = RatingProfile(configuration: config, installation: target)
        await profile.preview()
        XCTAssertEqual(profile.changes.map(\.id), ["ui.launch_settings.arguments"])
        XCTAssertEqual(profile.changes.first?.before, "-local")
        XCTAssertEqual(profile.changes.first?.after, "-novid -w 1920")
        XCTAssertTrue(profile.skippedArguments)
        XCTAssertEqual(writes, 0)
        await profile.apply()
        XCTAssertEqual(profile.phase, .saved)
        XCTAssertEqual(writes, 1)
        XCTAssertEqual(current.choices.arguments, "-novid -w 1920")
        let same = RatingProfile(configuration: config, installation: target)
        await same.preview()
        XCTAssertTrue(same.changes.isEmpty)
        await same.apply()
        XCTAssertEqual(writes, 1)
    }

    func testLaunchArgumentsRefreshAndApplyWithTheOtherProfileSettings() async {
        var current = DeveloperModals.launchSettings()
        let target = RatingInstallation(load: { current }, save: {
            current = DeveloperModals.launchSettings($0)
            return current
        })
        let profile = RatingProfile(configuration: profileConfiguration(arguments: ["-dx12"]), installation: target)
        await profile.preview()
        XCTAssertEqual(profile.changes.last?.id, "ui.launch_settings.arguments")
        XCTAssertEqual(profile.changes.last?.before, "—")
        XCTAssertEqual(profile.changes.last?.after, "-dx12")
        current = DeveloperModals.launchSettings(LaunchChoices(arguments: "-mod \"My Mod\""))
        await profile.apply()
        XCTAssertEqual(profile.phase, .ready)
        XCTAssertEqual(profile.changes.last?.before, current.choices.arguments)
        XCTAssertEqual(profile.changes.last?.after, "-dx12")
        await profile.apply()
        XCTAssertEqual(profile.phase, .saved)
        XCTAssertEqual(current.choices.arguments, "-dx12")
        XCTAssertEqual(current.engine, .linux)
    }

    func testReviewProfilePreviewsBeforeSavingAndKeepsLocalArguments() async {
        var saved: [LaunchChoices] = []
        let local = LaunchChoices(arguments: "-myLocalFlag", performanceHud: true)
        let installation = RatingInstallation(load: { DeveloperModals.launchSettings(local) }, save: {
            saved.append($0)
            return DeveloperModals.launchSettings($0)
        })
        let config = profileConfiguration(arguments: ["-exec", "untrusted.cfg"])
        let profile = RatingProfile(configuration: config, installation: installation)
        await profile.preview()
        XCTAssertTrue(saved.isEmpty)
        XCTAssertTrue(profile.skippedArguments)
        XCTAssertEqual(profile.phase, .ready)
        XCTAssertEqual(Set(profile.changes.map(\.id)), ["ui.launch_settings.engine", "ui.launch_settings.backend",
            "ui.launch_settings.render_percent", "ui.launch_settings.low_latency", "ui.launch_settings.frame_cap",
            "ui.launch_settings.performance_hud"])
        await profile.apply()
        await profile.apply()
        XCTAssertEqual(profile.phase, .saved)
        XCTAssertEqual(saved, [LaunchChoices(arguments: local.arguments, engine: .linux, graphics: .dxmt,
                                             renderPercent: 75, lowLatency: true, scrollPercent: 100,
                                             gameMode: true, frameCap: 60)])
    }

    func testReviewProfileOnlyAppliesAfterConfirmingTheLatestSettings() async {
        var current = DeveloperModals.launchSettings()
        var writes = 0
        let installation = RatingInstallation(load: { current }, save: {
            writes += 1
            current = DeveloperModals.launchSettings($0)
            return current
        })
        let profile = RatingProfile(configuration: profileConfiguration(), installation: installation)
        await profile.preview()
        current = DeveloperModals.launchSettings(LaunchChoices(arguments: "-new", gameMode: false))
        await profile.apply()
        XCTAssertEqual(writes, 0)
        XCTAssertTrue(profile.changes.contains { $0.id == "ui.launch_settings.game_mode" })
        await profile.apply()
        XCTAssertEqual(writes, 1)
        XCTAssertEqual(current.choices.arguments, "-new")
        let same = RatingProfile(configuration: profileConfiguration(), installation: installation)
        await same.preview()
        XCTAssertTrue(same.changes.isEmpty)
        await same.apply()
        XCTAssertEqual(writes, 1)
    }

    func testReviewProfileDoesNotReportSuccessWhenOnlyPartOfTheProfileWasSaved() async {
        let installation = RatingInstallation(load: { DeveloperModals.launchSettings() }, save: { choices in
            var applied = choices
            applied.lowLatency = false
            return DeveloperModals.launchSettings(applied)
        })
        let profile = RatingProfile(configuration: profileConfiguration(), installation: installation)
        await profile.preview()
        XCTAssertTrue(profile.changes.contains { $0.id == "ui.launch_settings.low_latency" })
        await profile.apply()
        XCTAssertEqual(profile.phase, .unavailable)
    }

    func testReviewProfileAccountsForTheLocalDisplayRate() async {
        var current = DeveloperModals.launchSettings()
        let installation = RatingInstallation(load: { current }, save: {
            current = DeveloperModals.launchSettings($0)
            current.frameCap = 50
            return current
        })
        let profile = RatingProfile(configuration: profileConfiguration(), installation: installation)
        await profile.preview()
        await profile.apply()
        XCTAssertEqual(profile.phase, .saved)
        XCTAssertEqual(profile.fittedFrameCap, 50)
        let same = RatingProfile(configuration: profileConfiguration(), installation: installation)
        await same.preview()
        XCTAssertTrue(same.changes.isEmpty)
        XCTAssertEqual(same.fittedFrameCap, 50)
        XCTAssertTrue(RatingProfile.matches(profileConfiguration(), current: current))
    }

    func testReviewProfileCannotApplyAnUnavailableEngineOrMissingInstallation() async {
        var unsupported = Self.windows.launchOptions
        unsupported.engine = .arm64
        let unavailable = RatingInstallation(load: { DeveloperModals.launchSettings() }, save: { _ in
            XCTFail("Engine not installed")
            return nil
        })
        let profile = RatingProfile(configuration: profileConfiguration(unsupported), installation: unavailable)
        await profile.preview()
        await profile.apply()
        XCTAssertEqual(profile.phase, .unavailable)
        XCTAssertFalse(RatingProfile.matches(profileConfiguration(unsupported), current: DeveloperModals.launchSettings()))

        var installed = true
        let target = RatingInstallation(load: { installed ? DeveloperModals.launchSettings() : nil }, save: { _ in
            XCTFail("Installation removed")
            return nil
        })
        let removed = RatingProfile(configuration: profileConfiguration(), installation: target)
        await removed.preview()
        installed = false
        await removed.apply()
        XCTAssertEqual(removed.phase, .unavailable)
    }

    func testCachedReviewsUseOnlyTheInstallationThatOpenedTheSheet() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let game = RatedGame(store: .steam, id: "620", platform: .windows)
        let ratings = CompatibilityRatings(defaults: fixture.defaults, load: { [] },
            loadReviews: { _, _ in RatingPage(reviews: [], next: nil) })
        let target = RatingInstallation(load: { DeveloperModals.launchSettings() }, save: { _ in nil })
        ratings.showReviews(game, name: "Portal 2", installation: target)
        let list = try XCTUnwrap(ratings.browsing)
        await list.fetchNext()
        XCTAssertNotNil(list.installation)
        ratings.browsing = nil
        ratings.showReviews(game, name: "Portal 2")
        XCTAssertTrue(ratings.browsing === list)
        XCTAssertNil(list.installation)
        ratings.browsing = nil
        ratings.showReviews(RatedGame(store: .steam, id: "620", platform: .mac), name: "Portal 2", installation: target)
        XCTAssertNil(ratings.browsing?.installation)
    }
    #endif

    func testTheSupervisorOnlyOffersTheFinishedRunOnce() async throws {
        let core = FakeSessions()
        let sessions = EpicGameSessions(core, history: LaunchHistory(cache: LibraryCache(directory: directory.path)))
        var reported: [(String, GamePlayed)] = []
        sessions.didPlay = { reported.append(($0, $1)) }
        let launch = GameSessionState.epic(account: "epic-a", appName: "Sugar", phase: .running)
        core.show(launch)
        try await eventually { sessions.active?.running == true }
        XCTAssertTrue(reported.isEmpty, "a running game has played nothing yet")

        var finalizing = launch
        finalizing.phase = .finalizing
        finalizing.played = Self.windows
        core.show(finalizing)
        try await eventually { sessions.active?.phase == .finalizing }
        XCTAssertTrue(reported.isEmpty, "let Cloud finish before presenting a rating")
        var finished = finalizing
        finished.phase = .finished
        core.publish { state in
            state.active = nil
            state.last = finished
        }
        try await eventually { sessions.active == nil }
        XCTAssertEqual(reported.map(\.0), ["namespace:Sugar"], "the session's later states report nothing more")
        XCTAssertEqual(reported.first?.1, Self.windows)
    }

    func testTheMacsHardwareReadsAsAnAppleChip() {
        let mac = MacHardware.current
        XCTAssertTrue(mac.chip.hasPrefix("Apple M"), mac.chip)
        XCTAssertTrue(mac.model.hasPrefix("Mac"), mac.model)
        XCTAssertFalse(mac.macOSVersion.isEmpty)
    }

    func testAfterExitTheWindowOffersTheRatingAndDismissalSendsNothing() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        fixture.app.selection = .settings
        let ratings = fixture.app.ratings
        let host = NSHostingView(rootView: RootView(model: fixture.app))
        let window = NSWindow(contentRect: NSRect(x: -20_000, y: -20_000, width: 860, height: 600),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderFront(nil)
        defer { window.close() }
        await drainMainQueue(times: 5)
        ratings.finished(Self.windows, id: "620", title: "Portal 2", store: .steam)
        try await eventually { window.sheets.count == 1 }
        let draft = try XCTUnwrap(ratings.draft)
        XCTAssertFalse(draft.canSend)
        draft.rating = 4
        XCTAssertTrue(draft.canSend)
        ratings.draft = nil
        try await eventually { window.sheets.isEmpty }
        let sent = await fixture.sent.reports
        XCTAssertTrue(sent.isEmpty)
    }

    func testClickingNoRatingsOpensTheListEvenBeforePlaying() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let ratings = fixture.app.ratings
        let game = RatedGame(store: .steam, id: "620", platform: .windows)
        let host = NSHostingView(rootView: GameCompatibilityButton(game: game, name: "Portal 2", ratings: ratings))
        let window = NSWindow(contentRect: NSRect(x: -20_000, y: -20_000, width: 250, height: 100),
                              styleMask: .titled, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        await drainMainQueue(times: 5)
        host.layoutSubtreeIfNeeded()
        let center = host.convert(NSPoint(x: host.bounds.midX, y: host.bounds.midY), to: nil)
        try click(center, in: window)
        try await eventually { ratings.browsing != nil }
        let list = try XCTUnwrap(ratings.browsing)
        XCTAssertEqual(list.game, game)
        XCTAssertNil(ratings.draft)

        let panel = NSHostingView(rootView: RatingListSheet(ratings: ratings, list: list))
        window.contentView = panel
        window.setContentSize(panel.fittingSize)
        await drainMainQueue(times: 5)
        panel.layoutSubtreeIfNeeded()
        // The 36-point close button stays 24 points from the top and right,
        // even when the list only has a short empty-state message.
        let size = panel.bounds.size
        try click(NSPoint(x: size.width - 42, y: size.height - 42), in: window)
        try await eventually { ratings.browsing == nil }
    }

    private func click(_ point: NSPoint, in window: NSWindow) throws {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                                                         timestamp: ProcessInfo.processInfo.systemUptime,
                                                         windowNumber: window.windowNumber, context: nil,
                                                         eventNumber: 1, clickCount: 1, pressure: 1))
            window.sendEvent(event)
        }
    }

    func testRatingFromTheListWaitsForDismissalEvenWithPromptsOff() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        fixture.app.selection = .settings
        let ratings = fixture.app.ratings
        ratings.promptsEnabled = false
        let game = RatedGame(store: .steam, id: "620", platform: .windows)
        ratings.finished(Self.windows, id: game.id, title: "Portal 2", store: .steam)
        let window = NSWindow(contentRect: NSRect(x: -20_000, y: -20_000, width: 860, height: 640),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: RootView(model: fixture.app))
        window.orderFront(nil)
        defer { window.close() }
        await drainMainQueue(times: 5)
        ratings.showReviews(game, name: "Portal 2")
        try await eventually { window.sheets.count == 1 }
        let list = try XCTUnwrap(ratings.browsing)
        let sheet = try XCTUnwrap(window.sheets.first)
        XCTAssertNil(list.fetchedAt)
        XCTAssertNil(ratings.draft)
        ratings.present(game)
        try await eventually { ratings.draft != nil && window.sheets.count == 1 && window.sheets.first !== sheet }
        XCTAssertNil(ratings.browsing)
        XCTAssertEqual(ratings.draft?.run.game, game)
        ratings.draft = nil
        try await eventually { window.sheets.isEmpty }
    }

    func testRatingsPreserveTheWindowsEngineWhenSendingAndReadingReviews() throws {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        for (engine, name) in [(LaunchEngine.rosetta, "rosetta"), (.linux, "linux"), (.arm64, "arm64")] {
            var choices = Self.windows.launchOptions
            choices.engine = engine
            choices.graphics = .dxmt
            let options = try XCTUnwrap(RatingOptions(choices))
            let data = try encoder.encode(options)
            let json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
            XCTAssertEqual(json["engine"] as? String, name)
            XCTAssertEqual(try decoder.decode(RatingOptions.self, from: data).launchEngine, engine)
        }
    }

    func testReviewPagesDecodeLaunchOptionsAndOptionalComments() throws {
        let game = RatedGame(store: .epic, id: "A+B&C", platform: .windows)
        let request = CompatibilityAPI.reviewsRequest(game, before: "9-21")
        XCTAssertEqual(request.httpMethod, "GET")
        XCTAssertEqual(request.url?.path, "/api/compatibility/reviews")
        XCTAssertEqual(request.url?.query, "store=epic&id=A%2BB%26C&platform=windows&before=9-21")
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let page = try decoder.decode(RatingPage.self, from: Data("""
        {"reviews":[{"rating":4,"comment":"Smooth","received_at":100,
          "configuration":{"chip":"Apple M1","macos_version":"27.0","obelisk_version":"1.0","voile_version":"v26",
            "launch_options":{"engine":"linux","graphics":"d3dmetal","ray_tracing":false,"compatibility":false,
             "render_percent":75,"metalfx_spatial":false,"low_latency":true,"emulate_modes":false,
             "scroll_percent":100,"performance_hud":false,"game_mode":true,"frame_cap":60}}}],"next":"9-21"}
        """.utf8))
        XCTAssertEqual(page.next, "9-21")
        XCTAssertEqual(page.reviews.first?.configuration.launchOptions, RatingOptions(Self.windows.launchOptions))
        XCTAssertEqual(page.reviews.first?.receivedAt, 100)
        XCTAssertEqual(page.reviews.first?.comment, "Smooth")
        let native = try decoder.decode(PlayerRating.self, from: Data("""
        {"rating":2,"comment":null,"received_at":99,
         "configuration":{"chip":"Apple M2","macos_version":"27.0","obelisk_version":"1.0",
                          "voile_version":null,"launch_options":null}}
        """.utf8))
        XCTAssertNil(native.comment)
        XCTAssertEqual(native.configuration.chip, "Apple M2")
        XCTAssertNil(native.configuration.launchOptions)
    }

    private static let configuration = RatingConfiguration(chip: "Apple M2", launchOptions: RatingOptions(windows.launchOptions),
                                                           macosVersion: "27.0", obeliskVersion: "1.0", voileVersion: windows.voile)

    func testListRetriesOnlyTheFailedPageAndIsInvalidatedAfterVoting() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let game = RatedGame(store: .steam, id: "620", platform: .windows)
        let calls = Calls()
        let sent = fixture.sent
        let configuration = Self.configuration
        let ratings = CompatibilityRatings(defaults: fixture.defaults, load: { [] }, loadReviews: { request, before in
            XCTAssertEqual(request, game)
            let call = await calls.increment()
            XCTAssertEqual(before, call == 1 ? nil : "9-21")
            if call == 2 { throw URLError(.notConnectedToInternet) }
            return RatingPage(reviews: [PlayerRating(rating: call, comment: nil, receivedAt: 100, configuration: configuration)],
                              next: before == nil ? "9-21" : nil)
        }, submit: { await sent.add($0) })
        ratings.showReviews(game, name: "Portal 2")
        let list = try XCTUnwrap(ratings.browsing)
        await list.fetchNext()
        await list.fetchNext()
        XCTAssertTrue(list.failed)
        XCTAssertEqual(list.reviews.map(\.rating), [1])
        await list.fetchNext()
        XCTAssertFalse(list.failed)
        await list.fetchNext()
        XCTAssertEqual(list.reviews.map(\.rating), [1, 3])
        ratings.browsing = nil
        ratings.showReviews(game, name: "Portal 2")
        XCTAssertTrue(list === ratings.browsing)
        ratings.browsing = nil
        ratings.finished(Self.windows, id: game.id, title: "Portal 2", store: .steam)
        let draft = try XCTUnwrap(ratings.draft)
        draft.rating = 5
        await ratings.send(draft)
        ratings.showReviews(game, name: "Portal 2")
        XCTAssertFalse(list === ratings.browsing)
    }

    func testOneStarOffersSOSOnlyForTheRatedGame() throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let ratings = fixture.app.ratings
        for store in [SessionStorefront.steam, .epic, .gog, .xbox] {
            ratings.finished(Self.windows, id: "620", title: "Portal 2", store: store)
            let draft = try XCTUnwrap(ratings.draft)
            XCTAssertNil(draft.reportSubject)
            draft.rating = 1
            XCTAssertEqual(draft.reportSubject, .game(store: store, id: "620", name: "Portal 2"))
            for rating in 2...5 {
                draft.rating = rating
                XCTAssertNil(draft.reportSubject)
            }
            ratings.draft = nil
        }
    }

    func testCommentLimitCountsCharactersAndRejectsOversizeSubmissions() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let ratings = fixture.app.ratings
        ratings.finished(Self.windows, id: "620", title: "Portal 2", store: .steam)
        let draft = try XCTUnwrap(ratings.draft)
        draft.rating = 1
        for unit in ["a", "🍎", "👩‍💻", "e\u{301}"] {
            draft.comment = String(repeating: unit, count: 400)
            XCTAssertTrue(draft.canSend)
            draft.comment += unit
            XCTAssertFalse(draft.canSend)
            await ratings.send(draft)
        }
        let sent = await fixture.sent.reports
        XCTAssertTrue(sent.isEmpty)
    }

    #if DEBUG
    func testOpeningSOSKeepsTheRatingDraftAndDoesNotSendEitherForm() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let ratings = fixture.app.ratings
        var opened: BugReportModel?
        let root = Color.clear.sheet(item: Bindable(ratings).draft) { draft in
            CompatibilitySheet(ratings: ratings, draft: draft, makeReport: { subject in
                let model = DeveloperModals.makeReport(subject, answer: 201)
                opened = model
                return model
            })
        }
        let window = NSWindow(contentRect: NSRect(x: -20_000, y: -20_000, width: 900, height: 750),
                              styleMask: .titled, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: root)
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        await drainMainQueue(times: 5)
        ratings.finished(Self.windows, id: "620", title: "Portal 2", store: .steam)
        let draft = try XCTUnwrap(ratings.draft)
        try await eventually { window.sheets.count == 1 }
        let sheet = try XCTUnwrap(window.sheets.first)
        draft.comment = String(repeating: "👩‍💻", count: 401)
        try await eventually { draft.comment.count == 400 }
        draft.comment = "  Black screen  "
        draft.rating = 1
        // The SOS row expands the sheet after selecting a single star.
        try await eventually { sheet.frame.height >= 498 }
        XCTAssertNil(opened)
        try click(NSPoint(x: sheet.frame.width - 60, y: sheet.frame.height - 325), in: sheet)
        try await eventually { opened != nil && sheet.sheets.count == 1 }
        let report = try XCTUnwrap(opened)
        XCTAssertEqual(report.subject, .game(store: .steam, id: "620", name: "Portal 2"))
        XCTAssertEqual(report.description, "Black screen")
        XCTAssertTrue(report.attachesLogs)
        XCTAssertEqual(report.phase, .editing)
        let sos = try XCTUnwrap(sheet.sheets.first)
        try await eventually { !report.files.isEmpty }
        // The sheet resizes when the log list arrives. Let its buttons settle.
        try await Task.sleep(for: .milliseconds(500))
        try click(NSPoint(x: sos.frame.width - 180, y: 42), in: sos)
        try await eventually { sheet.sheets.isEmpty }
        XCTAssertTrue(ratings.draft === draft)
        XCTAssertEqual(draft.rating, 1)
        XCTAssertEqual(draft.comment, "  Black screen  ")
        let sent = await fixture.sent.reports
        XCTAssertTrue(sent.isEmpty)
        ratings.draft = nil
        try await eventually { window.sheets.isEmpty }
    }
    #endif

    func testOnlyAnExplicitValidRatingSendsTheLastRunsSafeOptions() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let ratings = fixture.app.ratings
        ratings.finished(Self.windows, id: "620", title: "Portal 2", store: .steam)
        let draft = try XCTUnwrap(ratings.draft)
        for invalid in [0, -1, 6] {
            draft.rating = invalid
            await ratings.send(draft)
        }
        draft.rating = 5
        draft.comment = "  Smooth \n "
        await ratings.send(draft)
        await ratings.send(draft)
        let reports = await fixture.sent.reports
        XCTAssertEqual(reports.count, 1)
        let review = try XCTUnwrap(reports.first)
        let request = try CompatibilityAPI.request(review)
        XCTAssertEqual(request.httpMethod, "POST")
        XCTAssertEqual(request.url?.path, "/api/compatibility")
        let data = try XCTUnwrap(request.httpBody)
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(Set(json.keys), ["game", "name", "review_id", "rating", "comment", "launch_options", "chip",
                                        "macos_version", "obelisk_version", "voile_version"])
        XCTAssertEqual(json["comment"] as? String, "Smooth")
        XCTAssertEqual(json["rating"] as? Int, 5)
        let options = try XCTUnwrap(json["launch_options"] as? [String: Any])
        XCTAssertEqual(options["graphics"] as? String, "d3dmetal")
        XCTAssertEqual(options["engine"] as? String, "linux")
        XCTAssertEqual(options["render_percent"] as? Int, 75)
        XCTAssertEqual(options["frame_cap"] as? Int, 60)
        XCTAssertEqual(options["low_latency"] as? Bool, true)
        XCTAssertEqual(Set(options.keys), ["engine", "graphics", "compatibility", "ray_tracing", "render_percent",
                                           "metalfx_spatial", "low_latency", "emulate_modes", "scroll_percent",
                                           "performance_hud", "game_mode", "frame_cap"])
        XCTAssertFalse(String(decoding: data, as: UTF8.self).contains("secret"))
        XCTAssertNil(ratings.draft)
        XCTAssertEqual(ratings.scores[review.game]?.rating, 5)
        ratings.present(review.game)
        let edit = try XCTUnwrap(ratings.draft)
        XCTAssertFalse(edit.canSend)
        edit.rating = 3
        edit.comment = " \n"
        await ratings.send(edit)
        let updated = await fixture.sent.reports.last
        XCTAssertEqual(updated?.reviewId, review.reviewId)
        XCTAssertNil(updated?.comment)
    }

    func testFilteredArgumentsAreIncludedInEverySubmissionAndChangesPromptAgain() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let ratings = fixture.app.ratings
        var played = Self.windows
        played.profileArguments = ["-dxlevel", "95"]
        played.customArguments = ["-customFix", "-quality", "ultra", "-mod", "My Mod"]
        ratings.finished(played, id: "620", title: "Portal 2", store: .steam)
        let draft = try XCTUnwrap(ratings.draft)
        XCTAssertEqual(draft.run.configuration.launchOptions?.customArguments, played.customArguments)
        draft.rating = 4
        await ratings.send(draft)

        ratings.present(draft.run.game)
        let edit = try XCTUnwrap(ratings.draft)
        XCTAssertFalse(edit.canSend)
        edit.comment = "Works well"
        XCTAssertTrue(edit.canSend)
        await ratings.send(edit)
        let reports = await fixture.sent.reports
        XCTAssertEqual(reports.count, 2)
        XCTAssertEqual(reports.first?.reviewId, reports.last?.reviewId)
        for review in reports {
            let request = try CompatibilityAPI.request(review)
            let data = try XCTUnwrap(request.httpBody)
            let json = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
            let options = try XCTUnwrap(json["launch_options"] as? [String: Any])
            XCTAssertEqual(options["profile_arguments"] as? [String], played.profileArguments)
            XCTAssertEqual(options["custom_arguments"] as? [String], played.customArguments)
            XCTAssertFalse(String(decoding: data, as: UTF8.self).contains("secret"))
        }

        let restored = CompatibilityRatings(defaults: fixture.defaults)
        restored.finished(played, id: "620", title: "Portal 2", store: .steam)
        XCTAssertNil(restored.draft)
        restored.present(draft.run.game)
        let reopened = try XCTUnwrap(restored.draft)
        XCTAssertEqual(reopened.run.options?.customArguments, played.customArguments)
        XCTAssertFalse(reopened.canSend)
        restored.draft = nil
        played.customArguments = ["-novid"]
        restored.finished(played, id: "620", title: "Portal 2", store: .steam)
        XCTAssertEqual(restored.draft?.rating, 0)
        XCTAssertEqual(restored.draft?.run.options?.customArguments, ["-novid"])
    }

    func testSkippingPersistsAcrossRestartsAndNewOptionsPromptAgain() throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let ratings = fixture.app.ratings
        ratings.finished(Self.windows, id: "one", title: "Game", store: .epic)
        let first = try XCTUnwrap(ratings.draft).run
        ratings.draft = nil
        let reopened = CompatibilityRatings(defaults: fixture.defaults)
        reopened.finished(Self.windows, id: "one", title: "Game", store: .epic)
        XCTAssertNil(reopened.draft)
        var changed = Self.windows
        changed.launchOptions.renderPercent = 100
        reopened.finished(changed, id: "one", title: "Game", store: .epic)
        XCTAssertEqual(reopened.draft?.run.reviewId, first.reviewId)
        XCTAssertEqual(reopened.draft?.run.options?.renderPercent, 100)
        XCTAssertEqual(reopened.draft?.rating, 0)
        reopened.draft = nil
        reopened.finished(changed, id: "one", title: "Game", store: .epic)
        XCTAssertNil(reopened.draft)
    }

    func testVoileChangePromptsOnceEvenAfterFiveStars() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let ratings = fixture.app.ratings
        ratings.finished(Self.windows, id: "620", title: "Portal 2", store: .steam)
        let first = try XCTUnwrap(ratings.draft)
        first.rating = 5
        first.comment = "Smooth"
        await ratings.send(first)

        var updated = Self.windows
        updated.voile = "v26.3.0-14"
        ratings.finished(updated, id: "620", title: "Portal 2", store: .steam)
        let draft = try XCTUnwrap(ratings.draft)
        XCTAssertEqual(draft.run.reviewId, first.run.reviewId)
        XCTAssertEqual(draft.run.voile, updated.voile)
        XCTAssertEqual(draft.rating, 0)
        XCTAssertEqual(draft.comment, "")
        ratings.draft = nil
        let reopened = CompatibilityRatings(defaults: fixture.defaults)
        reopened.finished(updated, id: "620", title: "Portal 2", store: .steam)
        XCTAssertNil(reopened.draft)
    }

    func testObeliskChangePromptsOnlyAfterOneStar() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let sent = fixture.sent
        let original = CompatibilityRatings(defaults: fixture.defaults, obeliskVersion: "1.0", submit: { await sent.add($0) })
        let updated = CompatibilityRatings(defaults: fixture.defaults, obeliskVersion: "1.1")
        for rating in 0...5 {
            let id = String(rating)
            original.finished(Self.windows, id: id, title: "Game", store: .steam)
            let first = try XCTUnwrap(original.draft)
            if rating == 0 {
                original.draft = nil
            } else {
                first.rating = rating
                first.comment = "Old review"
                await original.send(first)
            }

            updated.finished(Self.windows, id: id, title: "Game", store: .steam)
            let run = try XCTUnwrap(updated.lastRun(first.run.game))
            XCTAssertEqual(run.obeliskVersion, "1.1")
            XCTAssertEqual(run.reviewId, first.run.reviewId)
            XCTAssertEqual(updated.draft != nil, rating == 1, "Previous rating: \(rating)")
            XCTAssertEqual(run.rating, rating == 1 ? 0 : rating)
            XCTAssertEqual(run.comment, rating >= 2 ? "Old review" : nil)
            updated.draft = nil
            updated.finished(Self.windows, id: id, title: "Game", store: .steam)
            XCTAssertNil(updated.draft)
        }
    }

    func testSkippingNewSettingsKeepsTheLastVoteForTheNextObeliskVersion() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let sent = fixture.sent
        let ratings = CompatibilityRatings(defaults: fixture.defaults, obeliskVersion: "1.0", submit: { await sent.add($0) })
        ratings.finished(Self.windows, id: "620", title: "Portal 2", store: .steam)
        let first = try XCTUnwrap(ratings.draft)
        first.rating = 1
        await ratings.send(first)
        var changed = Self.windows
        changed.launchOptions.renderPercent = 100
        ratings.finished(changed, id: "620", title: "Portal 2", store: .steam)
        ratings.draft = nil

        let reopened = CompatibilityRatings(defaults: fixture.defaults, obeliskVersion: "1.0")
        reopened.finished(changed, id: "620", title: "Portal 2", store: .steam)
        XCTAssertNil(reopened.draft)

        let updated = CompatibilityRatings(defaults: fixture.defaults, obeliskVersion: "2.0", submit: { await sent.add($0) })
        updated.finished(changed, id: "620", title: "Portal 2", store: .steam)
        let draft = try XCTUnwrap(updated.draft)
        XCTAssertEqual(draft.rating, 0)
        draft.rating = 2
        await updated.send(draft)
        let next = CompatibilityRatings(defaults: fixture.defaults, obeliskVersion: "3.0")
        next.finished(changed, id: "620", title: "Portal 2", store: .steam)
        XCTAssertNil(next.draft)
        XCTAssertEqual(next.lastRun(first.run.game)?.rating, 2)
    }

    func testOptOutStillAllowsManualNativeRatingsAndNeverOffersAddedGames() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        fixture.defaults.set(false, forKey: "obelisk.games.sharePerformance")
        let sent = fixture.sent
        let ratings = CompatibilityRatings(defaults: fixture.defaults, submit: { await sent.add($0) })
        XCTAssertFalse(ratings.promptsEnabled)
        let native = GamePlayed(launchOptions: LaunchChoices(), voile: nil)
        ratings.finished(native, id: "620", title: "Portal 2", store: .steam)
        XCTAssertNil(ratings.draft)
        ratings.promptsEnabled = true
        XCTAssertTrue(CompatibilityRatings(defaults: fixture.defaults).promptsEnabled)
        XCTAssertFalse(fixture.defaults.bool(forKey: "obelisk.games.sharePerformance"))
        ratings.finished(native, id: "mine", title: "Private", store: .added)
        XCTAssertNil(ratings.draft)
        ratings.present(RatedGame(store: .steam, id: "620", platform: .mac))
        let draft = try XCTUnwrap(ratings.draft)
        draft.rating = 1
        await ratings.send(draft)
        let reports = await sent.reports
        XCTAssertEqual(reports.first?.game.platform, "macos")
        XCTAssertNil(reports.first?.launchOptions)
        XCTAssertNil(reports.first?.comment)
        let request = try CompatibilityAPI.request(XCTUnwrap(reports.first))
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(request.httpBody)) as? [String: Any])
        XCTAssertNil(json["launch_options"])
        XCTAssertNil(json["comment"])
        XCTAssertNil(json["voile_version"])
    }

    func testFailureKeepsTheDraftForExplicitRetry() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let sent = fixture.sent
        let ratings = CompatibilityRatings(defaults: fixture.defaults, submit: { review in
            let score = await sent.add(review)
            if await sent.reports.count == 1 { throw CompatibilityAPI.Failure.tooMany }
            return score
        })
        ratings.finished(Self.windows, id: "id", title: "Game", store: .gog)
        let draft = try XCTUnwrap(ratings.draft)
        draft.rating = 2
        draft.comment = "Levels fail to load"
        await ratings.send(draft)
        XCTAssertEqual(draft.phase, .failed(tooMany: true))
        XCTAssertTrue(ratings.draft === draft)
        XCTAssertTrue(draft.canSend)
        XCTAssertTrue(ratings.scores.isEmpty)
        await ratings.send(draft)
        let reports = await sent.reports
        XCTAssertEqual(reports.count, 2)
        XCTAssertEqual(reports.first, reports.last)
        XCTAssertNil(ratings.draft)
    }

    func testOfflineIsNotAnEmptyTableAndAnExplicitRetryLoadsTheOpenList() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let game = RatedGame(store: .steam, id: "620", platform: .windows)
        let calls = Calls()
        let configuration = Self.configuration
        let ratings = CompatibilityRatings(defaults: fixture.defaults, load: {
            if await calls.increment() == 1 { throw URLError(.notConnectedToInternet) }
            return [CompatibilityScore(game: game, slug: "portal-2", rating: 4, count: 1)]
        }, loadReviews: { requested, _ in
            XCTAssertEqual(requested, game)
            return RatingPage(reviews: [PlayerRating(rating: 4, comment: nil, receivedAt: 100, configuration: configuration)], next: nil)
        })
        ratings.refresh()
        try await eventually { ratings.tableState == .failed }
        ratings.showReviews(game, name: "Portal 2")
        let list = try XCTUnwrap(ratings.browsing)
        let host = NSHostingView(rootView: RatingListSheet(ratings: ratings, list: list))
        let window = NSWindow(contentRect: NSRect(x: -20_000, y: -20_000, width: 560, height: 520),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderFront(nil)
        defer { window.close() }
        await drainMainQueue(times: 5)
        XCTAssertEqual(ratings.tableState, .failed)
        XCTAssertNil(list.fetchedAt)
        ratings.retryRefresh()
        ratings.retryRefresh()
        try await eventually { list.reviews.first?.rating == 4 }
        XCTAssertEqual(ratings.tableState, .available)
        let attempts = await calls.count
        XCTAssertEqual(attempts, 2)
    }

    func testAConfirmedVoteSurvivesAStaleSummaryUntilTheNextRefresh() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let game = RatedGame(store: .steam, id: "620", platform: .windows)
        let sent = fixture.sent
        let calls = Calls()
        let ratings = CompatibilityRatings(defaults: fixture.defaults, load: {
            if await calls.increment() == 1 { return [] }
            return [CompatibilityScore(game: game, slug: "portal-2", rating: 3, count: 2)]
        }, submit: { await sent.add($0) })
        ratings.finished(Self.windows, id: game.id, title: "Portal 2", store: .steam)
        let draft = try XCTUnwrap(ratings.draft)
        draft.rating = 5
        await ratings.send(draft)
        let start = Date.now
        ratings.refresh(now: start)
        try await eventually { ratings.tableState == .available }
        XCTAssertEqual(ratings.scores[game]?.rating, 5)
        ratings.refresh(now: start.addingTimeInterval(3600))
        try await eventually { ratings.scores[game]?.count == 2 }
        XCTAssertEqual(ratings.scores[game]?.rating, 3)
    }

    func testScoresUseThePlatformAndStoreAndRefreshOnceAnHourEvenOnFailure() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        let score = try JSONDecoder().decode(CompatibilityScore.self, from: Data("""
        {"game":{"store":"steam","id":"620","platform":"windows"},"rating":4.3,"count":3,"slug":"portal-2"}
        """.utf8))
        let calls = Calls()
        let ratings = CompatibilityRatings(defaults: fixture.defaults, load: {
            if await calls.increment() > 1 { throw URLError(.notConnectedToInternet) }
            return [score]
        })
        let start = Date.now
        ratings.refresh(now: start)
        ratings.refresh(now: start)
        try await eventually { ratings.scores[score.game] != nil }
        XCTAssertNil(ratings.scores[RatedGame(store: .gog, id: "620", platform: .windows)])
        XCTAssertNil(ratings.scores[RatedGame(store: .steam, id: "620", platform: .mac)])
        XCTAssertEqual(score.page.absoluteString, "https://getobelisk.app/games/portal-2")
        ratings.refresh(now: start.addingTimeInterval(60))
        let count = await calls.count
        XCTAssertEqual(count, 1)
        ratings.refresh(now: start.addingTimeInterval(3600))
        try await eventually { await calls.count == 2 }
        XCTAssertEqual(ratings.scores[score.game], score)
    }
}

private actor Calls {
    private(set) var count = 0
    func increment() -> Int { count += 1; return count }
}
