import Foundation
import XCTest
@testable import Obelisk

/// The Added programs as the Other section shows them, over a catalog and
/// Game sessions the test publishes. Rust's own suite covers the rules
/// behind them.
@MainActor
final class AddedProgramsModelTests: XCTestCase {
    func testTheLibraryListsProgramsByTitleAndAnInstallerOffersToInstall() async throws {
        let fixture = AddedFixture()
        fixture.core.publish {
            $0.programs = [.make(id: "b", title: "osu!"), .make(id: "a", title: "Among Trees", kind: .installer)]
        }
        try await eventually { fixture.model.programs.count == 2 }

        XCTAssertEqual(fixture.model.programs.map(\.title), ["Among Trees", "osu!"])
        let installer = try XCTUnwrap(fixture.model.program("a"))
        let game = try XCTUnwrap(fixture.model.program("b"))
        XCTAssertEqual(fixture.model.action(for: installer, in: .page).title, L10n.string("ui.added.install"))
        XCTAssertEqual(fixture.model.action(for: game, in: .library).title, L10n.string("ui.game.play"))
        XCTAssertEqual(fixture.model.action(for: game, in: .page).title, L10n.string("model.game.launch"))
    }

    func testTheLibraryFiltersAndOrdersItsProgramsAsEveryLibrary() async throws {
        let fixture = AddedFixture()
        fixture.core.publish {
            var cave = AddedProgram.make(id: "c", title: "Cave Story", lastPlayed: 1_796_000_000)
            cave.playtime = 7200
            cave.addedAt = 1_795_000_000
            var osu = AddedProgram.make(id: "o", title: "osu!", lastPlayed: 1_796_500_000)
            osu.playtime = 600
            var balatro = AddedProgram.make(id: "b", title: "Balatro")
            balatro.addedAt = 1_797_000_000
            $0.programs = [cave, osu, balatro, .make(id: "a", title: "Among Trees", kind: .installer)]
        }
        let model = fixture.model
        try await eventually { model.programs.count == 4 }
        let titles = { model.shown.map(\.title) }

        XCTAssertEqual(model.sort, .lastPlayed)
        XCTAssertEqual(titles(), ["osu!", "Cave Story", "Among Trees", "Balatro"])
        model.sort = .playtime
        XCTAssertEqual(titles(), ["Cave Story", "osu!", "Among Trees", "Balatro"])
        model.sort = .dateAdded
        XCTAssertEqual(titles(), ["Balatro", "Among Trees", "osu!", "Cave Story"])
        model.sort = .name
        XCTAssertEqual(titles(), ["Among Trees", "Balatro", "Cave Story", "osu!"])
        XCTAssertEqual(AddedProgramsModel.sorts, [.name, .playtime, .lastPlayed, .dateAdded])

        model.filter = .installed
        XCTAssertEqual(titles(), ["Balatro", "Cave Story", "osu!"], "An installer that installed nothing is not on the Mac")
        XCTAssertNil(model.hero, "A filter shows no hero")
        model.filter = .played
        XCTAssertEqual(titles(), ["Cave Story", "osu!"])
        model.searchText = "OSU"
        XCTAssertEqual(titles(), ["osu!"])
    }

    func testTheHeroIsFeaturedAsEveryLibrarysEvenBeforeAnyLaunch() async throws {
        let fixture = AddedFixture()
        fixture.core.publish { $0.programs = [.make(id: "b", title: "osu!"), .make(id: "a", title: "Among Trees")] }
        try await eventually { fixture.model.programs.count == 2 }
        XCTAssertEqual(fixture.model.hero?.id, "a", "None played: the first by name")

        fixture.core.publish { $0.programs[0].playtime = 60 }
        try await eventually { fixture.model.hero?.id == "b" }

        fixture.core.publish { $0.programs[1].lastPlayed = 1_796_000_000 }
        try await eventually { fixture.model.hero?.id == "a" }

        fixture.model.searchText = "osu"
        XCTAssertNil(fixture.model.hero, "A search shows no hero")
    }

    func testAPackageOrAProgramNamedAsAnInstallerIsAddedAsAnInstaller() {
        XCTAssertEqual(AddedForm.package.role, .installer)
        XCTAssertEqual(AddedForm.program(installer: true).role, .installer)
        XCTAssertEqual(AddedForm.program(installer: false).role, .program)
        XCTAssertEqual(AddedForm.application.role, .program)
        XCTAssertTrue(AddProgramSheet.programTypes.contains { $0.preferredFilenameExtension == "msi" },
                      "The file picker offers packages")
    }

    func testTheProgramPickerOpensWhereTheProgramIsElseOnItsDrive() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "programs-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let drive = root.appending(path: "added-1/drive_c")
        let installed = drive.appending(path: "users/crossover/AppData/Local/osulazer/current")
        let downloads = root.appending(path: "Downloads")
        for folder in [installed, downloads] {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        }
        let fixture = AddedFixture()
        fixture.core.drives = ["1": drive.path, "2": drive.path, "3": drive.path]
        let program = { (id: String, kind: AddedProgramKind, path: URL) in
            AddedProgram(id: id, title: "osu!", kind: kind, path: path.path, found: [], addedAt: 1_796_000_000,
                         lastPlayed: nil, playtime: 0, icon: nil, cover: nil, hero: nil)
        }
        let folder = { fixture.model.programsFolder(of: $0)?.standardizedFileURL.path }

        XCTAssertEqual(folder(program("1", .installed, installed.appending(path: "osu!.exe"))),
                       installed.standardizedFileURL.path)
        XCTAssertEqual(folder(program("2", .installed, drive.appending(path: "Gone/osu!.exe"))),
                       drive.standardizedFileURL.path, "A program no longer there leaves its drive")
        XCTAssertEqual(folder(program("3", .installer, downloads.appending(path: "install.exe"))),
                       drive.standardizedFileURL.path, "An installer's programs are on its drive")
        XCTAssertEqual(folder(program("4", .windows, downloads.appending(path: "osu!.exe"))),
                       downloads.standardizedFileURL.path)
        XCTAssertNil(folder(program("5", .windows, root.appending(path: "Unplugged/osu!.exe"))))
    }

    func testHomeShowsTheProgramsAsOneMoreLibrary() async throws {
        let fixture = AddedFixture()
        fixture.core.publish {
            $0.programs = [
                .make(id: "a", title: "Among Trees", kind: .installer),
                .make(id: "b", title: "osu!", lastPlayed: 1_796_500_000),
                .make(id: "c", title: "Cave Story", lastPlayed: 1_796_000_000),
                .make(id: "d", title: "Balatro"),
            ]
        }
        try await eventually { fixture.model.programs.count == 4 }

        let library = fixture.model.homeLibrary()
        XCTAssertEqual(library.featured?.id, HomeGame.ID(slot: AddedProgramsModel.slot, game: "b"))
        XCTAssertEqual(library.recent.map(\.title), ["osu!", "Cave Story"], "Played ones, the last played first")
        XCTAssertEqual(library.installed.map(\.title), ["osu!", "Cave Story", "Balatro"],
                       "An installer that installed nothing yet is not on the Mac")
        XCTAssertEqual(library.covers.map(\.title), ["osu!", "Cave Story", "Among Trees"])
        XCTAssertTrue(library.verified.isEmpty)
        XCTAssertEqual(fixture.model.homeResults(matching: "OSU").map(\.title), ["osu!"])

        library.featured?.open()
        XCTAssertEqual(fixture.model.selectedProgram?.id, "b", "Its page opens over Home")
    }

    func testHomeShowsWithAddedProgramsAloneAndReturnsFromTheirPage() async throws {
        let fixture = AddedFixture()
        let suite = "added-home-\(UUID().uuidString)"
        let directory = FileManager.default.temporaryDirectory.appending(path: suite)
        defer { try? FileManager.default.removeItem(at: directory) }
        let app = AppModel(directory: directory, defaults: try XCTUnwrap(UserDefaults(suiteName: suite)),
                           defaultsDomain: suite, added: fixture.model)
        XCTAssertNotEqual(app.homeContent, .libraries)

        fixture.core.publish { $0.programs = [.make(id: "a", title: "osu!")] }
        try await eventually { !fixture.model.programs.isEmpty }
        XCTAssertEqual(app.homeContent, .libraries)
        XCTAssertEqual(app.standing(of: AddedProgramsModel.slot),
                       .signedIn(account: nil, avatarURL: nil, games: 1, installed: 0))
        XCTAssertEqual(app.libraryTab(of: AddedProgramsModel.slot), .other)
        XCTAssertEqual(app.storeTitle(of: AddedProgramsModel.slot), LibrarySection.other.title)

        let home = try XCTUnwrap(fixture.model.homeLibrary().featured)
        app.homeGame = home.id
        home.open()
        XCTAssertEqual(fixture.model.selectedID, "a")
        app.closeHomeGame()
        XCTAssertNil(app.homeGame)
        XCTAssertNil(fixture.model.selectedID)
    }

    func testALaunchShowsItsPreparationThenItsGameAndCancelReachesRust() async throws {
        let fixture = AddedFixture()
        fixture.core.publish { $0.programs = [.make(id: "a", title: "osu!")] }
        try await eventually { !fixture.model.programs.isEmpty }
        let program = try XCTUnwrap(fixture.model.program("a"))

        fixture.model.action(for: program, in: .page).perform()
        XCTAssertEqual(fixture.core.launches, ["a"])
        fixture.core.publish { $0.launching = "a" }
        try await eventually { fixture.model.launching == "a" }
        let preparing = fixture.model.action(for: program, in: .page)
        XCTAssertEqual(preparing.kind, .waiting(.launch))
        XCTAssertTrue(preparing.isCancellable)
        XCTAssertFalse(preparing.isAvailable)
        preparing.cancel()
        XCTAssertEqual(fixture.core.cancels, ["a"])

        fixture.sessions.fake.show(.added("a"))
        fixture.core.publish { $0.launching = nil }
        try await eventually { fixture.sessions.activeGame?.running == true && fixture.model.launching == nil }
        guard case .running = fixture.model.action(for: program, in: .page).kind else {
            return XCTFail("The program's game runs")
        }
        XCTAssertTrue(fixture.model.hasGameSession)
    }

    func testEachLaunchFailureShowsOnceEvenWhenTheNextOneIsAlike() async throws {
        let fixture = AddedFixture()
        fixture.core.publish {
            $0.programs = [.make(id: "a", title: "osu!")]
            $0.report = AddedReport(programId: "a", error: "backend.added.moved", number: 1)
        }
        try await eventually { fixture.model.errorMessage == "backend.added.moved" }

        fixture.model.errorMessage = nil
        fixture.core.publish { $0.programs.append(.make(id: "b", title: "Among Trees")) }
        try await eventually { fixture.model.programs.count == 2 }
        XCTAssertNil(fixture.model.errorMessage)

        fixture.core.publish { $0.report = AddedReport(programId: "a", error: "backend.added.moved", number: 2) }
        try await eventually { fixture.model.errorMessage == "backend.added.moved" }
    }

    func testAnAddedProgramIsReturnedAndAFailedAdditionTellsWhy() async throws {
        let fixture = AddedFixture()
        let url = URL(fileURLWithPath: "/Games/osu!.exe")

        let added = await fixture.model.add(url, title: "", role: .program)
        XCTAssertEqual(added?.title, "osu!")
        XCTAssertNil(fixture.model.errorMessage)

        fixture.core.failure = "backend.added.arm"
        let refused = await fixture.model.add(url, title: "", role: .program)
        XCTAssertNil(refused)
        XCTAssertEqual(fixture.model.errorMessage, "backend.added.arm")
    }

    #if DEBUG
    func testLocalGameUsesOnlyItsMatchedProfileAndRemembersALateCrash() async throws {
        let suite = "ObeliskTests.AddedRecovery.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let fixture = AddedFixture(defaults: defaults)
        let game = AddedProgram.make(id: "local", title: "Game")
        fixture.core.publish { $0.programs = [game] }
        try await eventually { fixture.model.programs == [game] }
        fixture.model.open(game)
        let initial = LaunchChoices(engine: .linux, graphics: .dxmt, rayTracing: false, renderPercent: 100,
                                    scrollPercent: 100, gameMode: true)
        let matched = LaunchChoices(engine: .rosetta, graphics: .d3dMetal, rayTracing: true, renderPercent: 100,
                                    scrollPercent: 100, gameMode: true)
        func crash(_ controls: LaunchChoices, recommended: LaunchChoices?, stage: GameFailureStage = .startup) -> String {
            var current = DeveloperModals.launchSettings(controls)
            current.recommended = recommended
            fixture.core.settings = current
            var session = GameSessionState.added(game.id, phase: .finished)
            session.played = GamePlayed(launchOptions: controls, voile: nil, failure: stage)
            fixture.sessions.fake.publish { $0.last = session }
            fixture.sessions.refresh()
            return session.id
        }
        let unknown = crash(initial, recommended: nil)
        let noMatch = await fixture.model.recommendation(for: game, session: unknown)
        XCTAssertNil(noMatch)
        let first = crash(initial, recommended: matched)
        let found = await fixture.model.recommendation(for: game, session: first)
        let prompt = try XCTUnwrap(found)
        XCTAssertEqual(prompt.recommendation.proposed.key, LaunchProfileKey(matched))
        XCTAssertNil(prompt.recommendation.community)
        let duplicate = await fixture.model.recommendation(for: game, session: first)
        XCTAssertNil(duplicate)
        fixture.model.closeProgram()
        let stale = try await prompt.apply()
        XCTAssertFalse(stale)
        _ = crash(matched, recommended: nil, stage: .running)
        fixture.model.open(game)
        XCTAssertNil(fixture.model.failedSession(for: game))
        let next = crash(initial, recommended: matched)
        let excluded = await fixture.model.recommendation(for: game, session: next)
        XCTAssertNil(excluded)
    }
    #endif

    func testANewerVoileAsksOverTheWholeWindow() async throws {
        let fixture = AddedFixture()
        XCTAssertNil(fixture.model.pendingPrompt)

        fixture.sessions.fake.show(GameSessionState.added("a", phase: .preparing).askingForVoile())
        try await eventually { fixture.model.pendingPrompt == .voile }
    }

    private func eventually(_ predicate: @MainActor () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(3)
        while !predicate() {
            guard ContinuousClock.now < deadline else { return XCTFail("Timed out") }
            try await Task.sleep(for: .milliseconds(10))
        }
    }
}

/// The Added programs model over a fake catalog and fake Game sessions.
@MainActor
private struct AddedFixture {
    let core = FakeAddedPrograms()
    let sessions = AddedGameSessions()
    let model: AddedProgramsModel

    init(defaults: UserDefaults = .standard) {
        model = AddedProgramsModel(core: core, gameSessions: sessions, defaults: defaults)
    }
}

extension AddedProgram {
    static func make(id: String, title: String, kind: AddedProgramKind = .windows,
                     lastPlayed: UInt64? = nil) -> AddedProgram {
        AddedProgram(id: id, title: title, kind: kind, path: "/Games/\(title)/\(title).exe", found: [],
                     addedAt: 1_796_000_000, lastPlayed: lastPlayed, playtime: 0, icon: nil, cover: nil, hero: nil)
    }
}

extension GameSessionState {
    /// An Added program's session.
    static func added(_ program: String, id: String = UUID().uuidString, phase: GamePhase = .running) -> Self {
        GameSessionState(id: id, game: .added(programId: program), phase: phase, reconnecting: false,
                         cloud: .idle, host: nil, observed: true, runtimeInstall: nil)
    }
}

/// The Added programs as Rust would keep them, driven by the test, which
/// records the calls Swift makes.
final class FakeAddedPrograms: AddedProgramsProtocol, @unchecked Sendable {
    private let lock = NSLock()
    private var current = AddedProgramsState(revision: 1, programs: [], launching: nil, report: nil,
                                             unreadable: false)
    private var waiters: [(after: UInt64, continuation: CheckedContinuation<AddedProgramsState, Never>)] = []
    private var _launches: [String] = []
    private var _cancels: [String] = []
    private var _failure: String?

    var launches: [String] { lock.withLock { _launches } }
    var cancels: [String] { lock.withLock { _cancels } }
    /// Every change fails with this key until it is nil again.
    var failure: String? {
        get { lock.withLock { _failure } }
        set { lock.withLock { _failure = newValue } }
    }

    /// Publishes a change, as Rust does after every one.
    func publish(_ change: (inout AddedProgramsState) -> Void) {
        let (state, woken) = lock.withLock {
            change(&current)
            current.revision += 1
            let woken = waiters.filter { $0.after < current.revision }
            waiters.removeAll { $0.after < current.revision }
            return (current, woken)
        }
        for waiter in woken { waiter.continuation.resume(returning: state) }
    }

    func state() -> AddedProgramsState { lock.withLock { current } }

    func changed(after: UInt64) async -> AddedProgramsState {
        await withCheckedContinuation { continuation in
            let ready: AddedProgramsState? = lock.withLock {
                if current.revision > after { return current }
                waiters.append((after, continuation))
                return nil
            }
            if let ready { continuation.resume(returning: ready) }
        }
    }

    private func failIfAsked() throws {
        if let failure { throw GameSessionError.Failure(reason: failure) }
    }

    func pick(path: String) async throws -> AddedPick {
        try failIfAsked()
        return AddedPick(title: URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent,
                         form: .program(installer: false))
    }

    func add(path: String, title: String, role: AddedRole) async throws -> String {
        try failIfAsked()
        let name = title.isEmpty ? URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent : title
        let id = UUID().uuidString
        publish { $0.programs.append(.make(id: id, title: name, kind: role == .installer ? .installer : .windows)) }
        return id
    }

    func rename(id: String, title: String) async throws { try failIfAsked() }
    func setArtwork(id: String, artwork: AddedArtwork, image: String?) async throws { try failIfAsked() }
    func choose(id: String, program: String, arguments: [String]) async throws { try failIfAsked() }
    /// Each program's C: drive, by its id.
    var drives: [String: String] = [:]
    func drive(id: String) -> String? { drives[id] }
    func launch(id: String) { lock.withLock { _launches.append(id) } }
    func cancel(id: String) { lock.withLock { _cancels.append(id) } }
    func remove(id: String) async throws { try failIfAsked() }
    private var _settings: LaunchSettings?
    var settings: LaunchSettings? {
        get { lock.withLock { _settings } }
        set { lock.withLock { _settings = newValue } }
    }
    func launchSettings(id: String) async throws -> LaunchSettings? { settings }
    func setLaunchSettings(id: String, choices: LaunchChoices) async throws -> LaunchSettings? { nil }
}
