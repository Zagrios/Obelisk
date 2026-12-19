import Foundation
import Observation
import OSLog

/// What a bug report's log shows of a failed installation action.
private let installationFailures = Logger(subsystem: AppIdentity.storageIdentifier, category: "Installations")

/// The key of a Transfer whose Mac build the storefront refused: the page then
/// goes back to the build its storefront picks.
private let macBuildUnavailable = "backend.install.macBuildUnavailable"

/// What a storefront adds to its installation actions.
protocol InstallationStorefront: GameStorefront {
    /// A failed answer, as the storefront's models describe errors.
    @MainActor static func describe(_ error: Error) -> String
    /// The game Rust names `id`.
    static func game(_ id: String) -> GameID?
    /// How Rust names `game`.
    static func name(_ game: GameID) -> String
    /// Shown on a game's page while another game's operation holds the storefront.
    static var otherGameOperation: String { get }
    /// Whether Obelisk syncs the storefront's Cloud saves.
    static var syncsCloud: Bool { get }
    /// Whether the storefront offers other versions of a game than its
    /// current one, which its page installs beside each other: Steam's
    /// branches, GOG's builds.
    static var offersVersions: Bool { get }
    /// Names a Cloud question; the game's name follows it.
    static var cloudTitle: String { get }
}

extension InstallationStorefront {
    static var syncsCloud: Bool { true }
    static var offersVersions: Bool { false }
}

/// One installation of the account, as its Installation receipt in Rust
/// records it. Its id names it in every action.
struct InstallationReceipt<GameID: Hashable & Sendable>: Identifiable, Equatable, Sendable {
    let id: String
    let gameID: GameID
    let name: String
    let directory: String
    let platform: GamePlatform
    let totalBytes: UInt64
    /// A Transfer started over it and has not succeeded since.
    var needsVerification = false
    /// The storefront offers a newer build than the installed one.
    var updateAvailable = false
    /// The version it holds: the storefront's current one by default.
    var version = GameVersion()

    /// The installation for `platform` among one game's `receipts`, else its
    /// other one: an installed build shows whatever the storefront would
    /// install now. The current version goes before the others.
    static func preferred(among receipts: [Self], platform: GamePlatform) -> Self? {
        let current = receipts.filter(\.version.isCurrent)
        let first = current.isEmpty ? receipts : current
        return first.first { $0.platform == platform } ?? receipts.first { $0.platform == platform } ?? first.first
    }

    /// The installation `selection` shows among its game's `receipts`: on
    /// its page, the one of the version and build its player chose, and no
    /// other in its place. Elsewhere, the installation `lastPlayedID` names,
    /// else of two installed builds, the one `lastPlayed`.
    static func shown<Store: InstallationStorefront>(among receipts: [Self], for selection: InstallationSelection<Store>,
                                                     lastPlayed: GamePlatform? = nil, lastPlayedID: String? = nil)
        -> Self? where Store.GameID == GameID {
        if let version = selection.version {
            let installed = receipts.filter { $0.version == version }
            let build = installed.first { $0.platform == selection.platform }
            return selection.choosesBuild ? build : build ?? installed.first
        }
        if let lastPlayedID, let played = receipts.first(where: { $0.id == lastPlayedID }) { return played }
        return preferred(among: receipts, platform: lastPlayed ?? selection.platform)
    }
}

extension GameVersion {
    /// Whether it is the storefront's current version, which every player gets.
    var isCurrent: Bool { branch == nil && build == nil }

    /// Whether it holds one past build, which never updates.
    var isPinned: Bool { build != nil }

    /// What the player reads of it: the past build's name, else the branch's,
    /// else the current version's.
    var title: String {
        if let build { return build.name.isEmpty ? build.id : build.name }
        return branch ?? L10n.string("ui.game.version_current")
    }
}

/// A game as the storefront model sees it: the one on screen, or one of its library.
struct InstallationSelection<Store: InstallationStorefront> {
    let game: Store.GameID
    var platform: GamePlatform
    /// The build Obelisk can install, once the storefront knows one.
    let offer: GameOffer?
    /// Whether the storefront offers the account both builds.
    var bothBuilds = false
    /// What each version loaded from the storefront offers, by build, where
    /// a branch of the game offers builds its public version does not.
    var versionBytes: [GameVersion: [GamePlatform: UInt64]] = [:]
    /// Whether `platform` is the build its player chose on the game's page:
    /// the game's other build then never stands in for it.
    var choosesBuild = false
    /// Whether a new installation is of `platform` and no other build: its
    /// player chose it, or a build of the game is on disk already. The build
    /// the page merely opened on gives way to the storefront's pick, as a
    /// Mac build that does not run natively does to the Windows one.
    var installsChosenBuild = false
    /// The version the game's page shows, installs and plays: its other
    /// versions never stand in for it. None outside its page.
    var version: GameVersion?

    func allows(_ build: GamePlatform) -> Bool {
        choosesBuild || build == platform
    }
}

/// The builds of the game on screen its player chooses between, on its page:
/// each installs beside the other, and the page plays the one chosen.
struct GameBuildChoice: Equatable {
    let chosen: GamePlatform
    let installed: Set<GamePlatform>
    /// Whether a Transfer of the game runs: the build it installs stays the
    /// one shown until it ends. One that waits in the queue locks nothing.
    var isLocked = false
}

/// Actions on one platform of the game in the Versions sheet. An unavailable
/// action has no handler, so its button cannot start an operation.
struct GameVersionChoices {
    typealias Action = @MainActor (GameVersion) -> Void

    let offersBoth: Bool
    /// Installed versions and interrupted downloads that the page can resume or remove.
    let local: [GameVersion]
    let show: Action?
    let install: Action?
}

/// What may start now, of one kind of action, as Rust's Reservation shows it.
enum InstallationOpening<GameID: Hashable>: Equatable {
    case closed
    /// It may start, for any game but these.
    case open(except: [GameID])

    func allows(_ game: GameID) -> Bool {
        switch self {
        case .closed: false
        case let .open(except): !except.contains(game)
        }
    }
}

/// What Rust's Reservation lets start now.
struct InstallationsGate<GameID: Hashable>: Equatable {
    /// A Transfer, which waits in the download queue.
    var modify: InstallationOpening<GameID>
    /// An uninstall: no Transfer, launch or other uninstall of the storefront runs.
    var uninstall: InstallationOpening<GameID>
    /// A launch: a Transfer holds only its own game.
    var launch: InstallationOpening<GameID>
    var maintain: InstallationOpening<GameID>

    static var closed: Self { Self(modify: .closed, uninstall: .closed, launch: .closed, maintain: .closed) }

    init(modify: InstallationOpening<GameID>, uninstall: InstallationOpening<GameID>,
         launch: InstallationOpening<GameID>, maintain: InstallationOpening<GameID>) {
        self.modify = modify
        self.uninstall = uninstall
        self.launch = launch
        self.maintain = maintain
    }

    /// Rust's gate, whose games `game` names.
    init(_ gate: InstallationGate, game: (String) -> GameID?) {
        func opening(_ opening: GameOpening) -> InstallationOpening<GameID> {
            switch opening {
            case .closed: .closed
            case let .open(except): .open(except: except.compactMap(game))
            }
        }
        self.init(modify: opening(gate.modify), uninstall: opening(gate.uninstall), launch: opening(gate.launch),
                  maintain: opening(gate.maintain))
    }
}

/// A signed-in account's storefront operations. Every closure belongs to one
/// connection; signing out drops them.
struct InstallationPort<Store: InstallationStorefront> {
    /// Presents a failure; nil clears the last one.
    var report: @MainActor (Error?) -> Void
    var warn: @MainActor (String) -> Void
    /// The game's last installation left the receipts.
    var uninstalled: @MainActor (Store.GameID) -> Void = { _ in }
    /// A Transfer of the game failed: the build its storefront picks may have
    /// changed, as when it refused the Mac build its player chose.
    var transferFailed: @MainActor (Store.GameID) -> Void = { _ in }
}

/// Everything one account's installations present, as Rust keeps them.
struct InstallationsSnapshot<Store: InstallationStorefront>: Equatable {
    var revision: UInt64
    var receipts: [InstallationReceipt<Store.GameID>]
    var transfer: GameTransfer?
    var transferGame: Store.GameID?
    var downloading: Bool
    var launching: Bool
    var verifyingBeforeLaunch: Bool
    var launchGame: Store.GameID?
    var uninstallGame: Store.GameID?
    /// The game whose Transfer stopped before its receipt.
    var resumable: Store.GameID?
    /// The build of that Transfer, as far as it is known: the one settled,
    /// else the one its player chose. It is also the Transfer under way.
    var resumableBuild: GamePlatform?
    /// The version of that Transfer.
    var resumableVersion: GameVersion?
    var report: InstallationReport?
    var warning: InstallationWarning?
    var gate: InstallationsGate<Store.GameID>
    var cloudSync: GameCloudSync<Store.GameID>?
    /// The games whose Transfer waits in the download queue.
    var queued: [Store.GameID] = []
    /// The build each of those Transfers installs, where it is known before
    /// the storefront picks.
    var queuedBuilds: [Store.GameID: GamePlatform] = [:]
    /// The version each of those Transfers installs.
    var queuedVersions: [Store.GameID: GameVersion] = [:]
    /// The new installations whose Transfer has not succeeded yet. None is an
    /// installed game.
    var incomplete: [InstallationReceipt<Store.GameID>] = []
}

/// One account's installations of one storefront, in Rust. Each action
/// returns at once; the snapshot tells how it goes.
@MainActor
protocol InstallationsBackend<Store>: AnyObject {
    associatedtype Store: InstallationStorefront
    func snapshot() -> InstallationsSnapshot<Store>
    /// Waits for a revision newer than `after`.
    func changed(after: UInt64) async -> InstallationsSnapshot<Store>
    func setDiagnostic(_ running: Bool)
    /// Installs `offer`'s build, or resumes the game's interrupted Transfer.
    /// `build` is the one its player chose; without it the storefront picks.
    /// `version` is the one its player chose, the current one by default.
    func install(_ offer: GameOffer, build: GamePlatform?, version: GameVersion)
    /// Verifies `receipt`'s files and repairs or updates them in place, or
    /// resumes the game's interrupted Transfer.
    func update(_ receipt: InstallationReceipt<Store.GameID>)
    /// Stops `game`'s Transfer, or its launch still preparing.
    func cancel(_ game: Store.GameID)
    /// Asks the storefronts which installations have a newer build, unless
    /// they were asked a short while ago.
    func checkUpdates()
    /// Whether each newer build installs as soon as it is known, rather than
    /// at the game's next launch.
    func setAutomaticUpdates(_ enabled: Bool)
    /// The games the account's library lists: the account holds the
    /// installations of them its storefront's other accounts hold.
    func lists(_ games: [Store.GameID])
    /// Launches `receipt`'s installation, updating or repairing it first
    /// when it needs it.
    func launch(_ receipt: InstallationReceipt<Store.GameID>)
    /// Launches `receipt`'s Steam installation as `launch` does, its game
    /// joining `invite`.
    func join(_ receipt: InstallationReceipt<Store.GameID>, invite: SteamGameInvite)
    func uninstall(_ receipt: InstallationReceipt<Store.GameID>)
    /// Deletes the files of `receipt`'s incomplete installation and forgets it.
    func discard(_ receipt: InstallationReceipt<Store.GameID>)
    func signedOut()
    /// Syncs the game's Cloud saves: those of `installed`, or an uninstalled
    /// game's when nil.
    func maintainCloud(_ game: Store.GameID, installed: InstallationReceipt<Store.GameID>?)
    /// Answers the Cloud question the game shows: its maintenance's or its
    /// Game session's.
    func answerCloud(_ game: Store.GameID, decisionId: UInt64, choice: CloudChoice) async throws
    /// The games' Cloud indicators, and those of every other game of the
    /// account with pending work.
    func cloudIndicators(_ games: [Store.GameID]) async throws -> [(Store.GameID, CloudIndicator)]
    /// The launch settings of `receipt`'s Windows installation; nil for a Mac
    /// build.
    func launchSettings(_ receipt: InstallationReceipt<Store.GameID>) async throws -> LaunchSettings?
    /// Keeps `choices` as the player's launch settings of `receipt`'s Windows
    /// installation, and returns them as its next launch applies them.
    func setLaunchSettings(_ receipt: InstallationReceipt<Store.GameID>, choices: LaunchChoices) async throws
        -> LaunchSettings?
}

/// One storefront's installed games and the actions on them, as Rust keeps
/// them: Transfers, launches and uninstalls. This presents them, with each
/// game's Game action, and forwards the player's actions.
@MainActor @Observable
final class GameInstallations<Store: InstallationStorefront> {
    typealias Receipt = InstallationReceipt<Store.GameID>

    private(set) var receipts: [Receipt] = [] {
        // Every path that removes a game's last installation reports it here,
        // so no caller has to remember to. Each change is one assignment, so
        // replacing a receipt never reads as a removal.
        didSet {
            for game in Set(oldValue.map(\.gameID)).subtracting(receipts.map(\.gameID)) { port?.uninstalled(game) }
        }
    }
    private(set) var transfer: GameTransfer?
    /// The game the last Transfer progress belongs to.
    private(set) var transferGame: Store.GameID?
    private(set) var isDownloading = false
    private(set) var isLaunching = false
    private(set) var isVerifyingBeforeLaunch = false
    private(set) var launchGame: Store.GameID?
    private(set) var uninstallGame: Store.GameID?
    var isUninstalling: Bool { uninstallGame != nil }
    /// The game whose Transfer stopped before its receipt: the player can
    /// resume it.
    private(set) var resumableGame: Store.GameID?
    /// The build of that Transfer, or of the game's Transfer under way,
    /// where Rust knows it before the storefront picks.
    private(set) var resumableBuild: GamePlatform?
    /// The version of that Transfer.
    private(set) var resumableVersion: GameVersion?
    /// The new installations whose Transfer has not succeeded yet: their files
    /// wait in their folder, even after Obelisk quits, until the player
    /// resumes or deletes them.
    private(set) var incompleteReceipts: [Receipt] = []
    /// The games whose Transfer waits in the download queue.
    private(set) var queuedGames: [Store.GameID] = []
    /// What Rust's Reservation lets start now.
    private(set) var gate = InstallationsGate<Store.GameID>.closed
    /// A DEBUG diagnostic fences the storefront like a Game session would.
    var diagnosticReservation = false {
        didSet { backend?.setDiagnostic(diagnosticReservation) }
    }
    /// The player keeps games up to date: each newer build installs as soon
    /// as it is known.
    var updatesAutomatically = false {
        didSet { if updatesAutomatically != oldValue { backend?.setAutomaticUpdates(updatesAutomatically) } }
    }
    @ObservationIgnored var selection: @MainActor () -> InstallationSelection<Store>? = { nil }
    /// The build its player last chose on a game's page, and the game.
    private var chosenBuild: (game: Store.GameID, platform: GamePlatform)?
    /// Branches and past builds are specific to one platform.
    private var chosenVersion: (game: Store.GameID, platform: GamePlatform, version: GameVersion)?
    /// The build each queued Transfer installs, where Rust knows it: the
    /// game's other build stays free to launch meanwhile.
    private(set) var queuedBuilds: [Store.GameID: GamePlatform] = [:]
    /// The version each queued Transfer installs: the game's other versions
    /// stay free to launch meanwhile.
    private(set) var queuedVersions: [Store.GameID: GameVersion] = [:]
    /// The build of each game its player last launched while both were
    /// installed, by the game's name in Rust: its library and its
    /// invitations play that one, and its page starts on it. Kept from one
    /// launch of Obelisk to the next, for the games with both installed.
    private var lastPlayed: [String: GamePlatform]
    /// The installation of each game its player last launched while several
    /// were installed, by the game's name in Rust and the installation's id:
    /// its library and its invitations play that one, and its page starts on
    /// its version.
    private var lastPlayedInstallations: [String: String]
    @ObservationIgnored private let defaults: UserDefaults
    private static var lastPlayedKey: String { "lastPlayedBuild.\(Store.storefront)" }
    private static var lastPlayedInstallationKey: String { "lastPlayedInstallation.\(Store.storefront)" }

    let sessions: GameSessions<Store>
    let cloud: CloudModel<Store>
    private var account: Store.AccountID?
    @ObservationIgnored private var backend: (any InstallationsBackend<Store>)?
    /// The games the account's library lists, which its installations are told.
    @ObservationIgnored private var listed: [Store.GameID] = []
    @ObservationIgnored private var port: InstallationPort<Store>?
    @ObservationIgnored private var revision: UInt64 = 0
    @ObservationIgnored private var report: InstallationReport?
    @ObservationIgnored private var warning: InstallationWarning?
    @ObservationIgnored private var observation: Task<Void, Never>?
    /// Asks for newer builds each time Obelisk comes to the front.
    @ObservationIgnored private var activity: ApplicationActivityObservation?
    /// Whether a Game session was active, and its game running, when last seen.
    @ObservationIgnored private var observedSession: (busy: Bool, running: Bool)?
    /// Dismissing a recommendation also dismisses it on the next visit to this page.
    @ObservationIgnored private var offeredSession: String?

    init(sessions: GameSessions<Store>, cloud: CloudModel<Store>, defaults: UserDefaults = .standard) {
        self.sessions = sessions
        self.cloud = cloud
        self.defaults = defaults
        let saved = defaults.dictionary(forKey: Self.lastPlayedKey) as? [String: String] ?? [:]
        lastPlayed = saved.compactMapValues(GamePlatform.init(preferenceName:))
        lastPlayedInstallations = defaults.dictionary(forKey: Self.lastPlayedInstallationKey) as? [String: String] ?? [:]
        if Store.syncsCloud { observeSessions() }
    }

    /// The game on screen's Cloud indicator is read again once a Game
    /// session ends, and once its game runs: the game's guard and launch
    /// sync are on disk then.
    private func observeSessions() {
        let observed = withObservationTracking {
            (busy: sessions.isBusy, running: sessions.activeGame?.running == true)
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in self?.observeSessions() }
        }
        defer { observedSession = observed }
        guard let previous = observedSession else { return }
        if (previous.busy && !observed.busy) || (!previous.running && observed.running) { refreshCloudIndicator() }
    }

    func connect(account: Store.AccountID, backend: any InstallationsBackend<Store>, port: InstallationPort<Store>) {
        reset()
        self.account = account
        self.backend = backend
        self.port = port
        cloud.connect(account: account, backend: backend)
        backend.setDiagnostic(diagnosticReservation)
        backend.setAutomaticUpdates(updatesAutomatically)
        backend.lists(listed)
        apply(backend.snapshot())
        backend.checkUpdates()
        activity = ApplicationActivityObservation { [weak self] active in
            guard active else { return }
            Task { @MainActor in self?.backend?.checkUpdates() }
        }
        observation = Task { [weak self, backend] in
            var after = self?.revision ?? 0
            while !Task.isCancelled {
                let snapshot = await backend.changed(after: after)
                guard let self, self.backend === backend else { return }
                after = snapshot.revision
                apply(snapshot)
            }
        }
    }

    /// The account's library lists `games`: a game another account of the
    /// storefront installed shows installed for this one too.
    func lists(_ games: [Store.GameID]) {
        guard listed != games else { return }
        listed = games
        guard let backend else { return }
        backend.lists(games)
        apply(backend.snapshot())
    }

    /// Stops the account's Transfer. A running game keeps its Game session.
    func signedOut() {
        backend?.signedOut()
        reset()
    }

    private func reset() {
        observation?.cancel()
        observation = nil
        activity = nil
        port = nil
        backend = nil
        account = nil
        revision = 0
        report = nil
        warning = nil
        receipts = []
        transfer = nil
        transferGame = nil
        resumableGame = nil
        resumableBuild = nil
        resumableVersion = nil
        incompleteReceipts = []
        queuedGames = []
        queuedBuilds = [:]
        queuedVersions = [:]
        chosenBuild = nil
        chosenVersion = nil
        gate = .closed
        isDownloading = false
        isLaunching = false
        isVerifyingBeforeLaunch = false
        launchGame = nil
        uninstallGame = nil
    }

    private func apply(_ snapshot: InstallationsSnapshot<Store>) {
        guard snapshot.revision > revision else { return }
        revision = snapshot.revision
        // Repeated snapshots do not invalidate unchanged presentation.
        if receipts != snapshot.receipts { receipts = snapshot.receipts }
        // A Transfer that failed since the last snapshot.
        let failed = snapshot.transfer != transfer && snapshot.transfer?.state == .failed ? snapshot.transferGame : nil
        if transfer != snapshot.transfer { transfer = snapshot.transfer }
        if transferGame != snapshot.transferGame { transferGame = snapshot.transferGame }
        if isDownloading != snapshot.downloading { isDownloading = snapshot.downloading }
        if isLaunching != snapshot.launching { isLaunching = snapshot.launching }
        if isVerifyingBeforeLaunch != snapshot.verifyingBeforeLaunch {
            isVerifyingBeforeLaunch = snapshot.verifyingBeforeLaunch
        }
        if launchGame != snapshot.launchGame { launchGame = snapshot.launchGame }
        if uninstallGame != snapshot.uninstallGame { uninstallGame = snapshot.uninstallGame }
        if resumableGame != snapshot.resumable { resumableGame = snapshot.resumable }
        if resumableBuild != snapshot.resumableBuild { resumableBuild = snapshot.resumableBuild }
        if resumableVersion != snapshot.resumableVersion { resumableVersion = snapshot.resumableVersion }
        if incompleteReceipts != snapshot.incomplete { incompleteReceipts = snapshot.incomplete }
        if queuedGames != snapshot.queued { queuedGames = snapshot.queued }
        if queuedBuilds != snapshot.queuedBuilds { queuedBuilds = snapshot.queuedBuilds }
        if queuedVersions != snapshot.queuedVersions { queuedVersions = snapshot.queuedVersions }
        if gate != snapshot.gate { gate = snapshot.gate }
        if cloud.sync != snapshot.cloudSync { cloud.sync = snapshot.cloudSync }
        if report != snapshot.report {
            report = snapshot.report
            if let report {
                installationFailures.error(
                    "\(String(describing: Store.self), privacy: .public): \(String(describing: report), privacy: .public)")
                port?.report(Self.failure(report))
            }
        }
        if warning != snapshot.warning {
            warning = snapshot.warning
            if let warning { port?.warn(L10n.string(warning.key)) }
        }
        if let failed {
            // A Mac build the pick refused leaves no choice to keep: the page
            // shows the Windows build its storefront then picks.
            if chosenBuild?.game == failed, snapshot.transfer?.message == macBuildUnavailable {
                chosenBuild = nil
            }
            port?.transferFailed(failed)
        }
    }

    private static func failure(_ report: InstallationReport) -> Error {
        switch report {
        case let .storefront(key): Store.failure(key)
        case let .downloadDirectory(message): GameInstallationFailure.downloadDirectory(message)
        case let .uninstall(reason): GameInstallationFailure.uninstall(reason)
        case let .move(reason): GameInstallationFailure.move(reason)
        case let .gamesFolderUnavailable(path): GameInstallationFailure.gamesFolderUnavailable(path)
        }
    }

    /// Runs an action on the account's installations, then shows its state.
    private func act(_ action: (any InstallationsBackend<Store>) -> Void) {
        guard let backend else { return }
        port?.report(nil)
        action(backend)
        apply(backend.snapshot())
        sessions.refresh()
    }

    /// Whether an account is signed in, whose installations these are.
    var isConnected: Bool { account != nil }

    // MARK: Reservation gate

    /// Whether a Transfer of `game` may join the download queue, as Rust's
    /// Reservation shows it.
    func canModify(_ game: Store.GameID?) -> Bool {
        game.map(gate.modify.allows) ?? false
    }

    /// Whether `game`'s Transfer waits in the download queue.
    func isQueued(_ game: Store.GameID) -> Bool { queuedGames.contains(game) }

    /// The running Transfer's progress, when it belongs to the game Rust names `game`.
    func transfer(named game: String) -> GameTransfer? {
        Store.game(game).flatMap(transfer(for:))
    }

    /// Whether `game` may launch: no Game session runs, and no Transfer holds it.
    func canLaunch(_ game: Store.GameID) -> Bool {
        gate.launch.allows(game)
    }

    /// Whether the player may sync `game`'s Cloud saves.
    func canMaintainCloud(_ game: Store.GameID) -> Bool {
        Store.syncsCloud && account != nil && gate.maintain.allows(game)
    }

    /// Identifies the operation before its first progress snapshot arrives.
    var activeTransferGame: Store.GameID? {
        if isDownloading { return transferGame }
        if isLaunching && isVerifyingBeforeLaunch { return launchGame }
        return nil
    }

    /// The active Game session's game when it is this account's: a session of
    /// another account is not this account's game.
    var accountSession: GameSessions<Store>.ActiveGame? {
        sessions.activeGame.flatMap { $0.account == account ? $0 : nil }
    }

    /// The last Transfer progress, when it belongs to `game`.
    func transfer(for game: Store.GameID) -> GameTransfer? {
        transferGame == game ? transfer : nil
    }

    /// The game's installation a launch outside its page starts: the one its
    /// player last launched, else the one for `platform` of the current
    /// version, else another.
    func receiptToLaunch(for game: Store.GameID, preferring platform: GamePlatform) -> Receipt? {
        let own = receipts.filter { $0.gameID == game }
        if let id = lastPlayedInstallation(of: game), let played = own.first(where: { $0.id == id }) { return played }
        return Receipt.preferred(among: own, platform: lastPlayedBuild(of: game) ?? platform)
    }

    /// The build of `game` its player last launched while both were installed.
    func lastPlayedBuild(of game: Store.GameID) -> GamePlatform? {
        lastPlayed[Store.name(game)]
    }

    /// The installation of `game` its player last launched while several were
    /// installed, by its id.
    func lastPlayedInstallation(of game: Store.GameID) -> String? {
        lastPlayedInstallations[Store.name(game)]
    }

    // MARK: The game on screen

    /// The game on screen, with the build its player chose on its page when
    /// it has both.
    func shownSelection() -> InstallationSelection<Store>? {
        guard var shown = selection() else { return nil }
        var version = shownVersion(of: shown.game, platform: shown.platform)
        if let choice = buildChoice(of: shown, version: version) {
            shown.platform = choice.chosen
            shown.choosesBuild = true
            shown.installsChosenBuild = chosenBuild?.game == shown.game || !choice.installed.isEmpty
                || incompleteReceipts.contains { $0.gameID == shown.game }
        }
        version = shownVersion(of: shown.game, platform: shown.platform)
        shown.version = version
        // Another version installs the build the page shows, as a game's
        // other build does.
        if !version.isCurrent { shown.installsChosenBuild = true }
        return shown
    }

    /// The version the page of a game shows, of the build it shows: the one
    /// whose files download now, which the page follows; else the one its
    /// player chose; else the installed one last played, the current one
    /// when installed, another installed one, one whose download stopped;
    /// else the current one.
    func shownVersion(of game: Store.GameID, platform: GamePlatform) -> GameVersion {
        if isDownloading, transferGame == game, resumableGame == game, let version = resumableVersion,
           resumableBuild.map({ $0 == platform }) ?? true {
            return version
        }
        if let chosen = chosenVersion, chosen.game == game, chosen.platform == platform { return chosen.version }
        let own = receipts(of: game, platform: platform)
        // An installed branch on another build still shows on the page, so
        // its build switch stays reachable when the page opens again.
        let installed = own.isEmpty ? receipts.filter { $0.gameID == game } : own
        if let id = lastPlayedInstallation(of: game), let played = installed.first(where: { $0.id == id }) {
            return played.version
        }
        if installed.contains(where: \.version.isCurrent) { return GameVersion() }
        if let first = installed.first { return first.version }
        let stopped = incompleteReceipts.filter { $0.gameID == game && $0.platform == platform }
        if !stopped.contains(where: \.version.isCurrent), let stopped = stopped.first { return stopped.version }
        return GameVersion()
    }

    /// The installations of `game`'s `platform` build, one per version: those
    /// its page switches between.
    func receipts(of game: Store.GameID, platform: GamePlatform) -> [Receipt] {
        receipts.filter { $0.gameID == game && $0.platform == platform }
    }

    /// Browsing the sheet leaves the page alone. Its actions stay bound to the
    /// game and platform of the row, even if the page changes in the meantime.
    func versionChoices(of game: Store.GameID, platform: GamePlatform) -> GameVersionChoices {
        let page = shownSelection()
        let available = page?.game == game && activeTransferGame != game && page?.allows(platform) == true
        let canInstall = available && page?.offer != nil && canModify(game)
        let show: GameVersionChoices.Action = { version in
            guard self.selection()?.game == game,
                  self.localVersions(of: game, platform: platform).contains(version) else { return }
            self.chooseVersion(version, platform: platform)
        }
        let install: GameVersionChoices.Action = { version in
            guard self.selection()?.game == game else { return }
            self.installVersion(version, platform: platform)
        }
        return GameVersionChoices(offersBoth: page?.choosesBuild == true,
                                  local: localVersions(of: game, platform: platform),
                                  show: available ? show : nil, install: canInstall ? install : nil)
    }

    private func localVersions(of game: Store.GameID, platform: GamePlatform) -> [GameVersion] {
        var versions = receipts(of: game, platform: platform).map(\.version)
        for receipt in incompleteReceipts where receipt.gameID == game && receipt.platform == platform {
            if !versions.contains(receipt.version) { versions.append(receipt.version) }
        }
        return versions
    }

    /// Shows an installed version or previews a download without starting it.
    func chooseVersion(_ version: GameVersion, platform: GamePlatform? = nil) {
        guard let page = versionPage(for: platform) else { return }
        select(version, platform: platform, on: page)
    }

    /// The sheet can request a different platform than the page shows. Never
    /// substitute the page's build if that choice is no longer available.
    func installVersion(_ version: GameVersion, platform: GamePlatform? = nil) {
        guard let page = versionPage(for: platform), let offer = page.offer else { return }
        let target = platform ?? page.platform
        let installed = receipts(of: page.game, platform: target).contains { $0.version == version }
        guard installed || canInstall(page.game, build: target, version: version) else { return }
        select(version, platform: target, on: page)
        if !installed { act { $0.install(offer, build: target, version: version) } }
    }

    private func versionPage(for platform: GamePlatform?) -> InstallationSelection<Store>? {
        guard let page = shownSelection(), activeTransferGame != page.game else { return nil }
        if let platform, !page.allows(platform) { return nil }
        return page
    }

    private func select(_ version: GameVersion, platform: GamePlatform?, on page: InstallationSelection<Store>) {
        if let platform, page.choosesBuild { chosenBuild = (page.game, platform) }
        chosenVersion = (page.game, platform ?? page.platform, version)
    }

    /// Only the exact version behind each menu item counts as installed.
    /// Another branch must neither hide the chevron nor mark this build as installed.
    var downloadBuildChoice: GameBuildChoice? {
        guard let selection = selection(), activeTransferGame != selection.game else { return nil }
        let version = shownVersion(of: selection.game, platform: selection.platform)
        guard let choice = buildChoice(of: selection, version: version) else { return nil }
        let installed = choice.installed.filter { platform in
            let version = shownVersion(of: selection.game, platform: platform)
            return receipts(of: selection.game, platform: platform).contains { $0.version == version }
        }
        guard !installed.contains(choice.chosen) else { return nil }
        return GameBuildChoice(chosen: choice.chosen, installed: installed)
    }

    /// The builds the player chooses between on the page of the game on
    /// screen; nil for a game with one build. The choice stays visible while
    /// both builds are installed, the storefront offers both, or the version
    /// on screen offers both, even when the page shows the Windows build
    /// because its Mac build does not run natively or its pick refused it.
    var selectedBuildChoice: GameBuildChoice? {
        guard let selection = selection() else { return nil }
        let version = shownVersion(of: selection.game, platform: selection.platform)
        guard var choice = buildChoice(of: selection, version: version) else { return nil }
        choice.isLocked = activeTransferGame == selection.game
        return choice
    }

    private func buildChoice(of selection: InstallationSelection<Store>, version: GameVersion) -> GameBuildChoice? {
        let own = receipts.filter { $0.gameID == selection.game }
        let installed = Set(own.map(\.platform))
        // A branch the sheet lists can offer both builds where the public
        // version offers one, as Garry's Mod's `x86-64` beta does.
        let branchBuilds = selection.versionBytes[version]
        let branchOffersBoth = branchBuilds?[.mac] != nil && branchBuilds?[.windows] != nil
        // Both installed, or both offered: a Mac build that holds only an
        // Intel slice installs when its player chooses it, and starts under
        // Rosetta.
        let choosable = installed.count == 2 || selection.bothBuilds || branchOffersBoth
        guard choosable else { return nil }
        return GameBuildChoice(chosen: shownBuild(of: selection, own: own), installed: installed)
    }

    /// The build the page of a game with both shows: the one whose files
    /// download now, which the page follows; else the one its player chose;
    /// else the installed one last played, the installed one, the one whose
    /// download stopped; else the storefront's.
    private func shownBuild(of selection: InstallationSelection<Store>, own: [Receipt]) -> GamePlatform {
        let game = selection.game
        if isDownloading, transferGame == game, resumableGame == game, let build = resumableBuild { return build }
        if let chosen = chosenBuild, chosen.game == game { return chosen.platform }
        if let played = lastPlayedBuild(of: game), own.contains(where: { $0.platform == played }) { return played }
        let stopped = incompleteReceipts.filter { $0.gameID == game }
        let settled = Receipt.preferred(among: own, platform: selection.platform)
            ?? Receipt.preferred(among: stopped, platform: selection.platform)
        return settled?.platform ?? selection.platform
    }

    /// Shows `build` of the game on screen: its page then plays, installs
    /// and manages that one.
    func chooseBuild(_ build: GamePlatform) {
        guard let game = selection()?.game, selectedBuildChoice?.isLocked == false else { return }
        chosenBuild = (game, build)
    }

    /// The installation of the selected platform, else the game's other one: an
    /// installed build stays on screen whatever the storefront would install now.
    /// Of a game whose player chooses its build, the chosen one alone.
    var selectedReceipt: Receipt? {
        shownSelection().flatMap { selection in
            Receipt.shown(among: receipts.filter { $0.gameID == selection.game }, for: selection)
        }
    }

    /// The incomplete installation of the game on screen while the build it
    /// shows is not installed.
    var selectedIncompleteReceipt: Receipt? {
        guard selectedReceipt == nil, let selection = shownSelection() else { return nil }
        return Receipt.shown(among: incompleteReceipts.filter { $0.gameID == selection.game }, for: selection)
    }

    /// Whether the files of the game on screen's incomplete installation may
    /// be deleted.
    var canDiscardSelectedGame: Bool {
        account != nil && selectedIncompleteReceipt.map { gate.uninstall.allows($0.gameID) } == true
    }

    /// Whether the game on screen's installation may be verified.
    var canVerifySelectedGame: Bool {
        account != nil && selectedReceipt != nil && canModify(selection()?.game)
    }

    /// Whether the game on screen's installation may be uninstalled.
    var canUninstallSelectedGame: Bool {
        guard account != nil, selectedReceipt != nil, let game = selection()?.game else { return false }
        return gate.uninstall.allows(game)
    }

    var isSynchronizingSaves: Bool {
        selection().map { cloud.isSynchronizing(for: $0.game) } ?? false
    }

    var canSyncCloud: Bool { selection().map { canMaintainCloud($0.game) } ?? false }

    /// The installation whose Cloud saves the game on screen syncs: the
    /// chosen build's, else the game's other one. A game is not uninstalled
    /// to its Cloud while one of its builds is installed.
    private var cloudReceipt: Receipt? {
        selectedReceipt ?? selection().flatMap { selection in receipts.first { $0.gameID == selection.game } }
    }

    /// Syncs the Cloud saves of the game on screen: of its installation, or
    /// of an uninstalled game.
    func syncCloud() {
        guard canSyncCloud, let selection = selection() else { return }
        let installed = cloudReceipt
        act { $0.maintainCloud(selection.game, installed: installed) }
    }

    /// Asks Rust again for the Cloud indicator of the game on screen.
    func refreshCloudIndicator() {
        guard Store.syncsCloud, let game = selection()?.game else { return }
        cloud.refreshIndicators(for: [game])
    }

    /// The game on screen's Cloud indicator, or nil when it is hidden.
    var cloudIndicator: CloudIndicatorPresentation? {
        guard Store.syncsCloud, let game = selection()?.game, account != nil else { return nil }
        let playing = accountSession?.game == game
        return CloudIndicatorPresentation.make(saved: cloud.indicator(for: game), isSyncing: isSynchronizingSaves,
                                               isPlaying: playing, isInstalled: cloudReceipt != nil)
    }

    // MARK: Game actions

    /// Asks the running game to quit, from wherever its Game action shows: a
    /// Mac build is asked as its own Quit menu would.
    func quitRunningGame() {
        guard let active = sessions.active else { return }
        // Only a Mac build runs from its own installation.
        let macApps = active.account != account ? [] : receipts
            .filter { $0.gameID == active.game && $0.platform == .mac }
            .map(\.directory)
        Task { await sessions.quit(macApps: macApps) }
    }

    /// The Force Quit its player confirmed, while the running game may still
    /// be forced.
    func forceQuitRunningGame() {
        Task { await sessions.forceQuit() }
    }

    /// Launches an installation, from its game's page or from the library.
    func launch(_ receipt: Receipt) {
        guard account != nil, canLaunch(receipt.gameID), receipts.contains(receipt) else { return }
        rememberLaunch(of: receipt)
        act { $0.launch(receipt) }
    }

    /// Of two installed builds, the one launched is the one played next. Only
    /// the games with both installed keep one.
    private func rememberLaunch(of receipt: Receipt) {
        let names = Dictionary(grouping: receipts, by: \.gameID).filter { $0.value.count > 1 }.keys.map { Store.name($0) }
        let name = Store.name(receipt.gameID)
        var kept = lastPlayed.filter { names.contains($0.key) }
        var keptInstallations = lastPlayedInstallations.filter { names.contains($0.key) }
        if names.contains(name) {
            kept[name] = receipt.platform
            keptInstallations[name] = receipt.id
        }
        if kept != lastPlayed {
            lastPlayed = kept
            defaults.set(lastPlayed.mapValues(\.preferenceName), forKey: Self.lastPlayedKey)
        }
        if keptInstallations != lastPlayedInstallations {
            lastPlayedInstallations = keptInstallations
            defaults.set(lastPlayedInstallations, forKey: Self.lastPlayedInstallationKey)
        }
    }

    /// Whether `game` may be installed: no build of it is installed of
    /// `version`, or not the `build` its player chose, and no operation
    /// holds it.
    private func canInstall(_ game: Store.GameID, build: GamePlatform?, version: GameVersion) -> Bool {
        account != nil && canModify(game)
            && !receipts.contains { $0.gameID == game && $0.version == version && (build == nil || $0.platform == build) }
    }

    /// Installs `offer`, a build of a game none of whose builds is installed
    /// of `version`, from its page or from the library; from its page, the
    /// `build` its player chose, beside the other. Rust resumes the game's
    /// interrupted Transfer instead, and picks every folder.
    func install(_ offer: GameOffer, of game: Store.GameID, build: GamePlatform? = nil,
                 version: GameVersion = GameVersion()) {
        guard canInstall(game, build: build, version: version) else { return }
        act { $0.install(offer, build: build, version: version) }
    }

    // MARK: Transfers

    /// Stops `game`'s Transfer, or its launch still preparing. Another game's
    /// operation goes on, and a running game keeps its Game session.
    func cancel(_ game: Store.GameID) {
        let transfers = isDownloading && transferGame == game
        guard transfers || (isLaunching && launchGame == game) || isQueued(game), let backend else { return }
        backend.cancel(game)
        apply(backend.snapshot())
        sessions.refresh()
    }

    // MARK: Verification and uninstall

    /// Verifies an installation's files, from its game's page: the Transfer
    /// repairs or updates them in place.
    func verify(_ receipt: Receipt) {
        guard account != nil, canModify(receipt.gameID), receipts.contains(receipt) else { return }
        act { $0.update(receipt) }
    }

    func uninstall(_ receipt: Receipt) {
        guard account != nil, gate.uninstall.allows(receipt.gameID), receipts.contains(receipt) else { return }
        forgetChosenVersion(of: receipt)
        act { $0.uninstall(receipt) }
    }

    /// Deletes the files of an incomplete installation, from its game's page.
    func discard(_ receipt: Receipt) {
        guard account != nil, gate.uninstall.allows(receipt.gameID), incompleteReceipts.contains(receipt)
        else { return }
        forgetChosenVersion(of: receipt)
        act { $0.discard(receipt) }
    }

    /// The page of a version whose files go shows the game's other ones.
    private func forgetChosenVersion(of receipt: Receipt) {
        if let chosen = chosenVersion, chosen.game == receipt.gameID, chosen.platform == receipt.platform,
           chosen.version == receipt.version {
            chosenVersion = nil
        }
    }

    // MARK: Launch settings

    /// Only the page of the account and build that just ran may offer a different profile.
    func failedLaunch(for game: Store.GameID, ratings: CompatibilityRatings?) -> GameSessions<Store>.Session? {
        guard !sessions.isBusy, let last = sessions.lastPlayedSession,
              last.account == account, last.game == game, let played = last.played,
              let receipt = selectedReceipt, receipt.gameID == game, receipt.platform == .windows,
              played.installation == receipt.id, let id = Store.storeGameID(game) else { return nil }
        if played.failure == .startup { return last }

        // A launcher may exit successfully even when its game never opened.
        let rated = RatedGame(store: Store.storefront, id: id, platform: .windows)
        guard let run = ratings?.lastRun(rated), run.rating == 1,
              run.player == nil || run.player == String(describing: last.account), let options = run.options,
              options == RatingOptions(played.launchOptions, profileArguments: played.profileArguments,
                                       customArguments: played.customArguments) else { return nil }
        return last
    }

    func recommendation(for game: Store.GameID, session: String, ratings: CompatibilityRatings) async -> LaunchRecovery? {
        guard session != offeredSession, let last = failedLaunch(for: game, ratings: ratings),
              last.id == session, let played = last.played, let id = Store.storeGameID(game),
              let target = ratingInstallation(for: game, after: session) else { return nil }

        let rated = RatedGame(store: Store.storefront, id: id, platform: .windows)
        let profiles = ratings.launchProfiles(for: rated, player: String(describing: last.account))
        guard let recovery = await profiles.recovery(after: played, session: session, installation: target),
              session != offeredSession, failedLaunch(for: game, ratings: ratings)?.id == session else { return nil }
        offeredSession = session
        return recovery
    }

    /// Only the account and version that opened the sheet may receive a profile.
    func ratingInstallation(for game: Store.GameID, after session: String? = nil) -> RatingInstallation? {
        guard let backend, let account, let receipt = selectedReceipt, receipt.gameID == game,
              receipt.platform == .windows else { return nil }
        let target = { [weak self, weak backend] () -> GameInstallations? in
            guard let self, let backend, self.backend === backend, self.account == account,
                  self.selectedReceipt == receipt else { return nil }
            if let session, self.sessions.isBusy || self.sessions.lastPlayedSession?.id != session { return nil }
            return self
        }
        return RatingInstallation(
            load: { try await target()?.launchSettings(receipt) },
            save: { try await target()?.setLaunchSettings(receipt, choices: $0) }
        )
    }

    /// The launch settings of an installed Windows build; nil for a Mac build
    /// or once the account is gone.
    func launchSettings(_ receipt: Receipt) async throws -> LaunchSettings? {
        guard let backend, receipts.contains(receipt) else { return nil }
        return try await backend.launchSettings(receipt)
    }

    /// Keeps the player's launch settings of an installed Windows build, from
    /// its next launch.
    func setLaunchSettings(_ receipt: Receipt, choices: LaunchChoices) async throws -> LaunchSettings? {
        guard let backend, receipts.contains(receipt) else { return nil }
        return try await backend.setLaunchSettings(receipt, choices: choices)
    }
}

extension GameInstallations where Store == SteamGames {
    /// Launches a Steam installation as `launch` does, its game joining
    /// `invite`, a friend's lobby or `connect` string.
    func join(_ receipt: Receipt, invite: SteamGameInvite) {
        guard account != nil, canLaunch(receipt.gameID), receipts.contains(receipt) else { return }
        act { $0.join(receipt, invite: invite) }
    }
}

extension SteamGames: InstallationStorefront {
    static func game(_ id: String) -> UInt32? { UInt32(id) }
    static func name(_ game: UInt32) -> String { String(game) }
    static let otherGameOperation = "ui.steam.other_game_operation"
    @MainActor static func describe(_ error: Error) -> String { SteamModel.message(error) }
    static var cloudTitle: String { L10n.string("ui.steam.cloud.title") }
    /// Steam serves each branch its publisher opened without a password.
    static let offersVersions = true
}

extension EpicGames: InstallationStorefront {
    /// Rust names an Epic game as its library ID does.
    static func game(_ id: String) -> String? { epicGameID(id) == nil ? nil : id }
    static func name(_ game: String) -> String { game }
    static let otherGameOperation = "ui.epic.other_game_operation"
}

extension GogGames: InstallationStorefront {
    /// GOG product ids are decimal numbers.
    static func game(_ id: String) -> String? {
        !id.isEmpty && id.utf8.count <= 20 && id.utf8.allSatisfy { (48...57).contains($0) } ? id : nil
    }
    static func name(_ game: String) -> String { game }
    static let otherGameOperation = "ui.gog.other_game_operation"
    /// GOG Cloud saves need each game's own Galaxy credentials: not yet.
    static let syncsCloud = false
    /// GOG lists the past builds and open branches of its games.
    static let offersVersions = true
}

extension XboxGames: InstallationStorefront {
    /// Store ids are twelve capital letters and digits.
    static func game(_ id: String) -> String? {
        id.utf8.count == 12 && id.utf8.allSatisfy { (48...57).contains($0) || (65...90).contains($0) } ? id : nil
    }
    static func name(_ game: String) -> String { game }
    static let otherGameOperation = "ui.xbox.other_game_operation"
    /// An Xbox game's saves reach Xbox's servers through its own runtime,
    /// which Voile's does not do yet: Obelisk syncs none.
    static let syncsCloud = false
}

typealias SteamInstallations = GameInstallations<SteamGames>
typealias EpicInstallations = GameInstallations<EpicGames>
typealias GogInstallations = GameInstallations<GogGames>
typealias XboxInstallations = GameInstallations<XboxGames>

/// The installations of a session that is not Rust's: it has none, and every
/// action does nothing.
final class NoInstallations<Store: InstallationStorefront>: InstallationsBackend {
    private let empty = InstallationsSnapshot<Store>(
        revision: 1, receipts: [], transfer: nil, transferGame: nil, downloading: false, launching: false,
        verifyingBeforeLaunch: false, launchGame: nil, uninstallGame: nil, resumable: nil,
        report: nil, warning: nil, gate: .closed, cloudSync: nil
    )

    func snapshot() -> InstallationsSnapshot<Store> { empty }
    func changed(after: UInt64) async -> InstallationsSnapshot<Store> {
        // Nothing ever changes: wait until the observer goes.
        while !Task.isCancelled { try? await Task.sleep(for: .seconds(3600)) }
        return empty
    }
    func setDiagnostic(_ running: Bool) {}
    func install(_ offer: GameOffer, build: GamePlatform?, version: GameVersion) {}
    func update(_ receipt: InstallationReceipt<Store.GameID>) {}
    func cancel(_ game: Store.GameID) {}
    func checkUpdates() {}
    func setAutomaticUpdates(_ enabled: Bool) {}
    func lists(_ games: [Store.GameID]) {}
    func launch(_ receipt: InstallationReceipt<Store.GameID>) {}
    func join(_ receipt: InstallationReceipt<Store.GameID>, invite: SteamGameInvite) {}
    func uninstall(_ receipt: InstallationReceipt<Store.GameID>) {}
    func discard(_ receipt: InstallationReceipt<Store.GameID>) {}
    func signedOut() {}
    func maintainCloud(_ game: Store.GameID, installed: InstallationReceipt<Store.GameID>?) {}
    func answerCloud(_ game: Store.GameID, decisionId: UInt64, choice: CloudChoice) async throws {
        throw Store.failure(Store.invalidSession)
    }
    func cloudIndicators(_ games: [Store.GameID]) async throws -> [(Store.GameID, CloudIndicator)] { [] }
    func launchSettings(_ receipt: InstallationReceipt<Store.GameID>) async throws -> LaunchSettings? { nil }
    func setLaunchSettings(_ receipt: InstallationReceipt<Store.GameID>, choices: LaunchChoices) async throws
        -> LaunchSettings? { nil }
}

/// The file that keeps `account`'s Installation receipts in `directory`.
func receiptsFile(in directory: URL, storefront: String, account: String) -> URL {
    // Account identifiers are opaque. Encode them before using them in a file name.
    let component = account.utf8.map { String(format: "%02x", $0) }.joined()
    return directory.appending(path: "\(storefront)-installations-\(component).json")
}

/// One account's installations in Rust, of either storefront: games cross
/// under the names Rust gives them, installations under their receipt's id.
final class RustInstallations<Store: InstallationStorefront>: InstallationsBackend {
    private let core: any AccountInstallationsProtocol

    init(_ core: any AccountInstallationsProtocol) { self.core = core }

    func snapshot() -> InstallationsSnapshot<Store> { Self.snapshot(core.state()) }
    func changed(after: UInt64) async -> InstallationsSnapshot<Store> {
        Self.snapshot(await core.changed(after: after))
    }
    func setDiagnostic(_ running: Bool) { core.setDiagnostic(running: running) }
    func install(_ offer: GameOffer, build: GamePlatform?, version: GameVersion) {
        core.install(offer: offer, build: build, version: version)
    }
    func update(_ receipt: InstallationReceipt<Store.GameID>) { core.update(installation: receipt.id) }
    func cancel(_ game: Store.GameID) { core.cancel(game: Store.name(game)) }
    func checkUpdates() { core.checkUpdates() }
    func setAutomaticUpdates(_ enabled: Bool) { core.setAutomaticUpdates(enabled: enabled) }
    func lists(_ games: [Store.GameID]) { core.lists(games: games.map(Store.name)) }
    func launch(_ receipt: InstallationReceipt<Store.GameID>) { core.launch(installation: receipt.id) }
    func join(_ receipt: InstallationReceipt<Store.GameID>, invite: SteamGameInvite) {
        core.join(installation: receipt.id, invite: invite)
    }
    func uninstall(_ receipt: InstallationReceipt<Store.GameID>) { core.uninstall(installation: receipt.id) }
    func discard(_ receipt: InstallationReceipt<Store.GameID>) { core.discard(installation: receipt.id) }
    func signedOut() { core.signedOut() }
    func maintainCloud(_ game: Store.GameID, installed: InstallationReceipt<Store.GameID>?) {
        core.maintainCloud(game: Store.name(game), installation: installed?.id)
    }
    func answerCloud(_ game: Store.GameID, decisionId: UInt64, choice: CloudChoice) async throws {
        do { try await core.answerCloud(game: Store.name(game), decisionId: decisionId, choice: choice) }
        catch { throw GameSessions<Store>.translated(error) }
    }
    func cloudIndicators(_ games: [Store.GameID]) async throws -> [(Store.GameID, CloudIndicator)] {
        try await core.cloudIndicators(games: games.map(Store.name)).compactMap { shown in
            Store.game(shown.game).map { ($0, shown.indicator) }
        }
    }
    func launchSettings(_ receipt: InstallationReceipt<Store.GameID>) async throws -> LaunchSettings? {
        do { return try await core.launchSettings(installation: receipt.id) }
        catch { throw GameSessions<Store>.translated(error) }
    }
    func setLaunchSettings(_ receipt: InstallationReceipt<Store.GameID>, choices: LaunchChoices) async throws
        -> LaunchSettings? {
        do { return try await core.setLaunchSettings(installation: receipt.id, choices: choices) }
        catch { throw GameSessions<Store>.translated(error) }
    }

    private static func receipts(_ installations: [Installation]) -> [InstallationReceipt<Store.GameID>] {
        installations.compactMap { installation in
            Store.game(installation.game).map {
                InstallationReceipt(id: installation.id, gameID: $0, name: installation.name,
                                    directory: installation.directory, platform: installation.platform,
                                    totalBytes: installation.totalBytes,
                                    needsVerification: installation.needsVerification,
                                    updateAvailable: installation.updateAvailable,
                                    version: installation.version)
            }
        }
    }

    private static func snapshot(_ state: InstallationsState) -> InstallationsSnapshot<Store> {
        InstallationsSnapshot(
            revision: state.revision,
            receipts: receipts(state.installations),
            transfer: state.transfer, transferGame: state.transferGame.flatMap(Store.game),
            downloading: state.downloading, launching: state.launching,
            verifyingBeforeLaunch: state.verifyingBeforeLaunch, launchGame: state.launchGame.flatMap(Store.game),
            uninstallGame: state.uninstallGame.flatMap(Store.game),
            resumable: state.resumable.flatMap(Store.game), resumableBuild: state.resumableBuild,
            resumableVersion: state.resumableVersion,
            report: state.report, warning: state.warning,
            gate: InstallationsGate(state.gate, game: Store.game),
            cloudSync: state.cloudSync.flatMap { sync in
                Store.game(sync.game).map {
                    GameCloudSync(game: $0, kind: sync.kind, decisionId: sync.decisionId, working: sync.working,
                                  reconnecting: sync.reconnecting, cancellable: sync.cancellable,
                                  question: sync.question)
                }
            },
            queued: state.queued.compactMap { Store.game($0.game) },
            queuedBuilds: Dictionary(
                state.queued.compactMap { queued in
                    Store.game(queued.game).flatMap { game in queued.build.map { (game, $0) } }
                },
                uniquingKeysWith: { first, _ in first }),
            queuedVersions: Dictionary(
                state.queued.compactMap { queued in Store.game(queued.game).map { ($0, queued.version) } },
                uniquingKeysWith: { first, _ in first }),
            incomplete: receipts(state.incomplete)
        )
    }
}

private extension GamePlatform {
    /// How the preferences spell the build.
    var preferenceName: String { self == .mac ? "mac" : "windows" }

    init?(preferenceName: String) {
        switch preferenceName {
        case "mac": self = .mac
        case "windows": self = .windows
        default: return nil
        }
    }
}
