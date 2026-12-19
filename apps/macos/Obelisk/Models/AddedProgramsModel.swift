import AppKit
import Observation
import SwiftUI

/// The Added programs as Game sessions know them: no storefront sells them,
/// and the Mac's player is their one account.
enum AddedGames: GameStorefront {
    static let storefront = SessionStorefront.added
    /// The account Rust names the player by.
    static let player = "player"
    static func identity(of game: GameIdentity) -> (game: String, account: String)? {
        guard case let .added(programId) = game else { return nil }
        return (programId, player)
    }
    static func identity(_ game: String, account: String) -> GameIdentity? { .added(programId: game) }
    static func account(_ account: String) -> GameAccount { .added }
    static func account(of account: GameAccount) -> String? {
        guard case .added = account else { return nil }
        return player
    }
    /// getobelisk.app names no Added program.
    static func storeGameID(_ game: String) -> String? { nil }
    static func failure(_ key: String) -> Error { GameSessionError.Failure(reason: key) }
    static let invalidSession = "backend.added.invalidSession"
    static let recoveringSession = "model.added.recoveringSession"

    @MainActor static let sessions = GameSessions<AddedGames>(
        StorefrontSessions(storefront: storefront, locations: .live), history: .live
    )
}

typealias AddedGameSessions = GameSessions<AddedGames>

extension AddedProgram: Identifiable {}

extension AddedProgram {
    /// Whether it runs in Wine, and so has Launch settings.
    var isWindows: Bool { kind != .mac }

    /// Whether its next launch runs the installer that installs it.
    var isInstaller: Bool { kind == .installer }

    /// Whether it runs on Rosetta's Wine alone: an installer, and the
    /// program it put in its prefix, live in that engine's prefix.
    var pinsEngine: Bool { kind == .installer || kind == .installed }

    var lastPlayedDate: Date? { lastPlayed.map { Date(timeIntervalSince1970: TimeInterval($0)) } }

    var playtimeDuration: Duration? { playtime > 0 ? .seconds(playtime) : nil }
}

/// The programs the player added by hand, from no storefront, which the
/// sidebar's Other section lists: Rust keeps them and their Game sessions,
/// and this presents them and forwards the player's actions.
@MainActor @Observable
final class AddedProgramsModel {
    /// In the order the library shows them: by title.
    private(set) var programs: [AddedProgram] = []
    /// The program whose launch prepares, until its game runs.
    private(set) var launching: String?
    /// The catalog could not be read: nothing can be added or changed.
    private(set) var isUnreadable = false
    /// The program whose page shows instead of the library.
    private(set) var selectedID: String?
    var searchText = ""
    var filter: StorefrontLibraryFilter = .all
    /// As every library, it opens on the programs played last.
    var sort: StorefrontLibrarySort = .lastPlayed
    /// What the last failed action or launch tells, as a localization key;
    /// clearing it dismisses it.
    var errorMessage: String?
    let gameSessions: AddedGameSessions
    let rosetta: RosettaModel<AddedGameSessions>
    @ObservationIgnored private let core: (any AddedProgramsProtocol)?
    @ObservationIgnored private var revision: UInt64 = 0
    /// The number of the last launch failure shown, so each one shows once.
    @ObservationIgnored private var shownReport: UInt64 = 0

    /// The Added programs `core` keeps, whose Game sessions `gameSessions`
    /// holds. Without a core, as in the test host, there are none.
    init(core: (any AddedProgramsProtocol)?, gameSessions: AddedGameSessions) {
        self.core = core
        self.gameSessions = gameSessions
        rosetta = RosettaModel(sessions: gameSessions)
        rosetta.connect(accountId: AddedGames.player)
        guard let core else { return }
        apply(core.state())
        let revision = revision
        Task { [weak self] in
            var after = revision
            while true {
                let state = await core.changed(after: after)
                guard let self else { return }
                after = state.revision
                apply(state)
            }
        }
    }

    /// The Added programs of Obelisk's library, whose Game sessions are
    /// `gameSessions`. The test host gets none.
    static func live(gameSessions: AddedGameSessions = AddedGames.sessions) -> AddedProgramsModel {
        let sessions = AppIdentity.isTestHost ? nil : gameSessions.core as? StorefrontSessions
        let core = sessions.flatMap { try? AddedPrograms(sessions: $0, locations: .live) }
        return AddedProgramsModel(core: core, gameSessions: gameSessions)
    }

    private func apply(_ state: AddedProgramsState) {
        guard state.revision > revision else { return }
        revision = state.revision
        let programs = LibraryOrder.order(state.programs, title: \.title, id: \.id, rank: { _ in nil })
        if self.programs != programs { self.programs = programs }
        if launching != state.launching { launching = state.launching }
        if isUnreadable != state.unreadable { isUnreadable = state.unreadable }
        if let report = state.report, report.number > shownReport {
            shownReport = report.number
            errorMessage = report.error
        }
        if let selectedID, program(selectedID) == nil { self.selectedID = nil }
    }

    func program(_ id: String) -> AddedProgram? { programs.first { $0.id == id } }

    var selectedProgram: AddedProgram? { selectedID.flatMap(program) }

    /// The orders the library offers, as every library's menu lists them:
    /// an Added program earns no achievements, and Obelisk does not measure
    /// what it takes on the disk.
    static let sorts: [StorefrontLibrarySort] = [.name, .playtime, .lastPlayed, .dateAdded]

    /// The programs the search and the filter keep, in the library's order.
    var shown: [AddedProgram] { programs(by: sort, filter: filter, matching: searchText) }

    /// The programs `filter` keeps whose title matches `query`, in `sort`
    /// order: the greatest first, those without one by name.
    func programs(by sort: StorefrontLibrarySort, filter: StorefrontLibraryFilter = .all,
                  matching query: String = "") -> [AddedProgram] {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return LibraryOrder.order(programs, title: \.title, id: \.id, rank: Self.rank(sort)).filter { program in
            (query.isEmpty || program.title.localizedStandardContains(query)) && filter.keeps(program)
        }
    }

    private static func rank(_ sort: StorefrontLibrarySort) -> (AddedProgram) -> Double? {
        switch sort {
        case .name, .achievements, .size: { _ in nil }
        case .playtime: { $0.playtimeDuration.map { Double($0.components.seconds) } }
        case .lastPlayed: { $0.lastPlayedDate?.timeIntervalSince1970 }
        case .dateAdded: { Double($0.addedAt) }
        }
    }

    /// The program featured as every library features one: the one played
    /// last, else the most played, equal ones by name.
    var featured: AddedProgram? {
        LibraryOrder.featured(programs, title: \.title, id: \.id, lastPlayed: \.lastPlayedDate,
                              playtime: \.playtimeDuration)
    }

    /// The program shown wide at the top of the library: the featured one,
    /// unless a search or a filter narrows the library.
    var hero: AddedProgram? {
        searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && filter == .all ? featured : nil
    }

    func open(_ program: AddedProgram) { selectedID = program.id }

    /// The account slot that names the Added programs among the libraries,
    /// as Home and the prompts do.
    nonisolated static let slot = AccountSlot(.other)

    func closeProgram() {
        if selectedID != nil { selectedID = nil }
    }

    /// Whether any Added program has a Game session, one preparing included.
    var hasGameSession: Bool { gameSessions.active != nil }

    // MARK: Adding and changing

    /// What the file at `url` is, as Obelisk would add it.
    func pick(_ url: URL) async throws -> AddedPick {
        guard let core else { throw GameSessionError.Failure(reason: "backend.added.session") }
        return try await core.pick(path: url.path)
    }

    /// Adds the program at `url`, named `title`, as `role` says; nil when
    /// it could not be added, which `errorMessage` tells.
    @discardableResult
    func add(_ url: URL, title: String, role: AddedRole) async -> AddedProgram? {
        var added: String?
        await perform { added = try await $0.add(path: url.path, title: title, role: role) }
        return added.flatMap(program)
    }

    func rename(_ program: AddedProgram, to title: String) async {
        await perform { try await $0.rename(id: program.id, title: title) }
    }

    /// Shows `program` with a copy of the image at `url` as its `artwork`,
    /// or without one when nil.
    func setArtwork(_ artwork: AddedArtwork, of program: AddedProgram, to url: URL?) async {
        await perform { try await $0.setArtwork(id: program.id, artwork: artwork, image: url?.path) }
    }

    /// Makes the Windows program at `url` what `program` starts, with
    /// `arguments`.
    func choose(_ url: URL, arguments: [String] = [], for program: AddedProgram) async {
        await perform { try await $0.choose(id: program.id, program: url.path, arguments: arguments) }
    }

    /// Makes the program `shortcut` starts what `program` starts.
    func choose(_ shortcut: AddedShortcut, for program: AddedProgram) async {
        await choose(URL(fileURLWithPath: shortcut.program), arguments: shortcut.arguments, for: program)
    }

    /// The C: drive of `program`'s prefix, where its installer put its
    /// programs.
    func drive(of program: AddedProgram) -> URL? {
        core?.drive(id: program.id).map { URL(fileURLWithPath: $0, isDirectory: true) }
    }

    /// Where the player looks for the Windows program `program` starts: the
    /// folder of the one it starts, while it is there, else the C: drive its
    /// installer installs to. An installer's own folder holds none.
    func programsFolder(of program: AddedProgram) -> URL? {
        let folder = URL(fileURLWithPath: program.path, isDirectory: false).deletingLastPathComponent()
        var isFolder: ObjCBool = false
        if !program.isInstaller, FileManager.default.fileExists(atPath: folder.path, isDirectory: &isFolder),
           isFolder.boolValue {
            return folder
        }
        return program.pinsEngine ? drive(of: program) : nil
    }

    /// Forgets `program`, with what Obelisk made for it; its own files stay
    /// unless its installer put them in its prefix.
    func remove(_ program: AddedProgram) async {
        await perform { core in
            try await core.remove(id: program.id)
            if self.selectedID == program.id { self.selectedID = nil }
        }
    }

    // MARK: Throwing actions

    /// Adds the program at `url`, throwing what Rust refused, and returns the
    /// new program once the catalog shows it.
    func addProgram(_ url: URL, title: String, role: AddedRole) async throws -> AddedProgram? {
        guard let core else { throw GameSessionError.Failure(reason: "backend.added.session") }
        let id = try await core.add(path: url.path, title: title, role: role)
        refresh()
        return program(id)
    }

    func renameProgram(_ program: AddedProgram, to title: String) async throws {
        guard let core else { throw GameSessionError.Failure(reason: "backend.added.session") }
        try await core.rename(id: program.id, title: title)
        refresh()
    }

    func setProgramArtwork(_ artwork: AddedArtwork, of program: AddedProgram, to url: URL?) async throws {
        guard let core else { throw GameSessionError.Failure(reason: "backend.added.session") }
        try await core.setArtwork(id: program.id, artwork: artwork, image: url?.path)
        refresh()
    }

    func chooseProgram(_ url: URL, arguments: [String], for program: AddedProgram) async throws {
        guard let core else { throw GameSessionError.Failure(reason: "backend.added.session") }
        try await core.choose(id: program.id, program: url.path, arguments: arguments)
        refresh()
    }

    func removeProgram(_ program: AddedProgram) async throws {
        guard let core else { throw GameSessionError.Failure(reason: "backend.added.session") }
        try await core.remove(id: program.id)
        if selectedID == program.id { selectedID = nil }
        refresh()
    }

    /// Reads `program`'s Launch settings from Rust, for the MCP program node.
    func loadLaunchSettings(_ program: AddedProgram) async throws -> LaunchSettings? {
        guard let core, program.isWindows else { return nil }
        return try await core.launchSettings(id: program.id)
    }

    /// Keeps `choices` as `program`'s Launch settings, returning what Rust
    /// kept, for the MCP program node.
    func saveLaunchSettings(_ program: AddedProgram, choices: LaunchChoices) async throws -> LaunchSettings? {
        guard let core, program.isWindows else { return nil }
        let saved = try await core.setLaunchSettings(id: program.id, choices: choices)
        refresh()
        return saved
    }

    func launchSettings(_ program: AddedProgram) -> LaunchSettingsModel? {
        guard let core, program.isWindows else { return nil }
        let id = program.id
        return LaunchSettingsModel(
            load: { try await core.launchSettings(id: id) },
            save: { try await core.setLaunchSettings(id: id, choices: $0) }
        )
    }

    /// Shows Rust's state at once, after an action Rust already applied.
    private func refresh() {
        if let core { apply(core.state()) }
    }

    private func perform(_ action: (any AddedProgramsProtocol) async throws -> Void) async {
        guard let core else { return }
        do {
            try await action(core)
            refresh()
        } catch {
            errorMessage = Self.message(of: error)
        }
    }

    private static func message(of error: Error) -> String {
        if case let GameSessionError.Failure(reason) = error { return reason }
        return "backend.added.session"
    }

    // MARK: Launching

    func launch(_ program: AddedProgram) {
        core?.launch(id: program.id)
        refresh()
        gameSessions.refresh()
    }

    func cancelLaunch(_ program: AddedProgram) {
        core?.cancel(id: program.id)
        refresh()
    }

    /// The player's Quit of `program`'s running game: a Mac application is
    /// asked as its own Quit menu would.
    func quit(_ program: AddedProgram) async {
        await gameSessions.quit(macApps: program.kind == .mac ? [program.path] : [])
    }

    /// What `program`'s button shows and does now, where it shows.
    func action(for program: AddedProgram, in place: GameActionPlace) -> GameAction {
        let session = gameSessions.activeGame
        let own = session?.game == program.id ? session : nil
        let isLaunching = launching == program.id
        let kind: GameAction.Kind
        if isLaunching, let runtime = own?.runtime {
            kind = .step(.runtime(runtime))
        } else if own?.running == true {
            kind = .running(gameSessions.quitStage)
        } else if isLaunching {
            kind = .waiting(.launch)
        } else if let own {
            kind = .waiting(own.ended ? .closing : .launch)
        } else {
            kind = .launch
        }
        let title: String = if gameSessions.isRecovering {
            L10n.string(AddedGames.recoveringSession)
        } else if kind == .launch, program.isInstaller {
            L10n.string("ui.added.install")
        } else {
            kind.title(in: place)
        }
        let isAvailable = switch kind {
        case let .running(stage): stage == .quit || stage == .forceQuit
        case .launch: core != nil && !gameSessions.isBusy
        default: false
        }
        let sessions = gameSessions
        return GameAction(
            kind: kind,
            title: title,
            isAvailable: isAvailable,
            launches: true,
            isCancellable: isLaunching,
            place: place,
            stepFraction: { sessions.active?.runtimeInstall?.fraction },
            perform: { [weak self] in
                switch kind {
                case .launch: self?.launch(program)
                case .running(.quit): Task { await self?.quit(program) }
                case .running(.forceQuit): Task { await sessions.forceQuit() }
                default: break
                }
            },
            cancel: { [weak self] in self?.cancelLaunch(program) }
        )
    }

    // MARK: Prompts

    /// The question the Added programs' launch asks over the whole window:
    /// a newer Voile, then Rosetta.
    var pendingPrompt: AccountPrompt.Kind? { gameSessions.launchPrompt(rosetta: rosetta) }

    func promptSheet(_ kind: AccountPrompt.Kind) -> AnyView {
        gameSessions.launchPromptSheet(kind, rosetta: rosetta, section: .other) ?? AnyView(EmptyView())
    }
}

extension StorefrontLibraryFilter {
    /// Whether the library keeps `program` under this filter: every program
    /// is on the Mac but an installer that installed nothing yet.
    func keeps(_ program: AddedProgram) -> Bool {
        switch self {
        case .all: true
        case .installed: !program.isInstaller
        case .played: program.lastPlayedDate != nil || program.playtimeDuration != nil
        }
    }
}
