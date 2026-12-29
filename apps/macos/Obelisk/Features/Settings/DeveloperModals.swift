#if DEBUG
import AppKit
import SwiftUI

// Debug builds only, like everything in this file: Settings' Developer section
// opens each modal Obelisk presents over made-up data, to check how it looks,
// but for Voile's update, which shows Voile's latest release notes on GitHub.
// Nothing here reaches Rust, a storefront account or getobelisk.app.

/// A modal of Obelisk, and the states the gallery opens it in.
struct DeveloperModal: Identifiable {
    let id: String
    let title: String
    /// Where Obelisk presents it.
    let detail: String
    let symbol: String
    let variants: [Variant]

    struct Variant: Identifiable {
        let title: String
        let open: @MainActor (DeveloperModals) -> Void

        init(_ title: String, open: @escaping @MainActor (DeveloperModals) -> Void) {
            self.title = title
            self.open = open
        }

        var id: String { title }
    }

    @MainActor static var all: [DeveloperModal] {
        [
            DeveloperModal(
                id: "cloud-conflict", title: "Cloud conflict",
                detail: "Over the whole window, when a launch finds the local and Cloud saves both changed.",
                symbol: "arrow.triangle.branch",
                variants: [
                    Variant("Steam") {
                        $0.cloudConflict(.steam, title: SteamGames.cloudTitle,
                                         message: "backend.steam.cloud.conflict")
                    },
                    Variant("Epic Games") {
                        $0.cloudConflict(.epic, title: EpicGames.cloudTitle,
                                         message: "backend.epic.cloud_conflict")
                    },
                    Variant("Working") {
                        $0.cloudConflict(.steam, title: SteamGames.cloudTitle,
                                         message: "backend.steam.cloud.conflict", busy: true)
                    },
                ]),
            DeveloperModal(
                id: "cloud-failure", title: "Cloud failure",
                detail: "Over the whole window, when a launch's Cloud check fails before the game starts.",
                symbol: "icloud.slash",
                variants: [
                    Variant("Steam") {
                        $0.cloudFailure(.steam, title: SteamGames.cloudTitle,
                                        message: "backend.steam.cloud.unsupported")
                    },
                    Variant("Epic Games") {
                        $0.cloudFailure(.epic, title: EpicGames.cloudTitle,
                                        message: "backend.epic.cloud.failed")
                    },
                    Variant("No Launch anyway") {
                        $0.cloudFailure(.steam, title: SteamGames.cloudTitle,
                                        message: "backend.steam.cloud.network", canLaunchAnyway: false)
                    },
                    Variant("Working") {
                        $0.cloudFailure(.steam, title: SteamGames.cloudTitle,
                                        message: "backend.steam.cloud.network", busy: true)
                    },
                ]),
            DeveloperModal(
                id: "voile-update", title: "Voile update",
                detail: "Over the whole window, when a Windows game's launch finds a newer Voile release. "
                    + "Shows the notes of Voile's latest releases on GitHub.",
                symbol: "sailboat.fill",
                variants: [
                    Variant("Offered") { $0.voileUpdate() },
                    Variant("Required") { $0.voileUpdate(required: true) },
                    Variant("Several releases") { $0.voileUpdate(releases: 2) },
                    Variant("No notes") { $0.voileUpdate(notes: false) },
                ]),
            DeveloperModal(
                id: "rosetta", title: "Rosetta",
                detail: "Over the whole window, when a Windows game needs Rosetta. Install fails after 3 seconds.",
                symbol: "cpu",
                variants: [Variant("Open") { $0.rosetta() }]),
            DeveloperModal(
                id: "bug-report", title: "Bug report",
                detail: "From Settings and a game's SOS button. Send answers after 1.5 seconds, without sending anything.",
                symbol: "ladybug.fill",
                variants: [
                    Variant("Obelisk") { $0.bugReport(.app, answer: 201) },
                    Variant("A game") { $0.bugReport(.game(store: .steam, id: DeveloperModals.gameID,
                                                           name: DeveloperModals.gameName), answer: 201) },
                    Variant("Send fails") { $0.bugReport(.app, answer: 500) },
                    Variant("Too many reports") { $0.bugReport(.app, answer: 429) },
                ]),
            DeveloperModal(
                id: "compatibility", title: "Compatibility rating",
                detail: "After a game or from its page. Send simulates a response without contacting the site.",
                symbol: "star.fill",
                variants: [
                    Variant("Ratings list") { $0.ratingList() },
                    Variant("Windows") { $0.compatibility() },
                    Variant("Mac") { $0.compatibility(native: true) },
                    Variant("Send fails") { $0.compatibility(fails: true) },
                ]),
            DeveloperModal(
                id: "support", title: "Support Obelisk",
                detail: "Over the whole window, by itself the third time Obelisk starts, and from the top of "
                    + "Settings. Opens the real pages and copies the real link; the counts are made up.",
                symbol: "heart.fill",
                variants: [
                    Variant("Counts") { $0.support(stars: 1284, members: 2410) },
                    Variant("No count") { $0.support(stars: nil, members: nil) },
                ]),
            DeveloperModal(
                id: "launch-settings", title: "Launch Settings",
                detail: "From a Windows game's management menu.",
                symbol: "slider.horizontal.3",
                variants: [
                    Variant("Loaded") { $0.launchSettings { DeveloperModals.launchSettings() } },
                    Variant("MetalFX upscaling") {
                        $0.launchSettings {
                            DeveloperModals.launchSettings(LaunchChoices(graphics: .dxmt, metalfxSpatial: true))
                        }
                    },
                    Variant("Low input delay") {
                        $0.launchSettings {
                            DeveloperModals.launchSettings(LaunchChoices(engine: .linux, lowLatency: true))
                        }
                    },
                    Variant("Emulated display modes") {
                        $0.launchSettings { DeveloperModals.launchSettings(LaunchChoices(emulateModes: true)) }
                    },
                    Variant("Scroll speed") {
                        $0.launchSettings { DeveloperModals.launchSettings(LaunchChoices(scrollPercent: 200)) }
                    },
                    Variant("Frame cap") {
                        $0.launchSettings { DeveloperModals.launchSettings(LaunchChoices(frameCap: 60)) }
                    },
                    Variant("Compatibility mode") {
                        $0.launchSettings { DeveloperModals.launchSettings(LaunchChoices(compatibility: true)) }
                    },
                    Variant("Variables and DLL overrides") {
                        $0.launchSettings {
                            DeveloperModals.launchSettings(LaunchChoices(
                                variables: ["DXMT_LOG_LEVEL": "info", "DXMT_CONFIG": "d3d11.preferredMaxFrameRate=60"],
                                dllOverrides: ["d3dcompiler_47": "n,b"]))
                        }
                    },
                    Variant("Loading") {
                        $0.launchSettings {
                            try await Task.sleep(for: .seconds(3600))
                            return nil
                        }
                    },
                    Variant("Not loaded") {
                        $0.launchSettings { throw DeveloperModalFailure("The game's launch settings could not be read.") }
                    },
                ]),
            DeveloperModal(
                id: "game-versions", title: "Versions",
                detail: "From the gear beside a game's Download button, or the + card over its artwork.",
                symbol: "square.stack.3d.up",
                variants: [
                    Variant("Steam branches") {
                        $0.versions(DeveloperModals.steamVersions, installed: [GameVersion()])
                    },
                    Variant("GOG builds") {
                        $0.versions(DeveloperModals.gogVersions, installed: [GameVersion(branch: "Next-gen")])
                    },
                    Variant("Current only") {
                        $0.versions(Array(DeveloperModals.steamVersions.prefix(1)), installed: [])
                    },
                    Variant("Loading") {
                        $0.versions { try await Task.sleep(for: .seconds(3600)); return [] }
                    },
                    Variant("Not loaded") {
                        $0.versions { throw DeveloperModalFailure("Steam did not answer.") }
                    },
                ]),
            DeveloperModal(
                id: "achievements", title: "Achievements",
                detail: "From the achievements on a game's page.",
                symbol: "trophy.fill",
                variants: [
                    Variant("List") { $0.achievements { DeveloperModals.achievements } },
                    Variant("Loading") {
                        $0.achievements {
                            try await Task.sleep(for: .seconds(3600))
                            return []
                        }
                    },
                    Variant("Failed") { $0.achievements { throw DeveloperModalFailure("Achievements failed") } },
                    Variant("None") { $0.achievements { [] } },
                ]),
            DeveloperModal(
                id: "friends", title: "Friends",
                detail: "From the friends button of a Steam or Epic library.",
                symbol: "person.2.fill",
                variants: [
                    Variant("Connected") { $0.friends(.connected) },
                    Variant("Loading") { $0.friends(.loading, friends: []) },
                    Variant("Reconnecting") { $0.friends(.interrupted) },
                    Variant("Unavailable") { $0.friends(.failed("model.friends.unavailable"), friends: []) },
                    Variant("Session expired") { $0.friends(.authenticationRequired, friends: []) },
                ]),
            DeveloperModal(
                id: "store", title: "Store",
                detail: "From a library's store button, signed out here.",
                symbol: "bag.fill",
                variants: [
                    Variant("Steam") {
                        $0.store(.steam, url: "https://store.steampowered.com/")
                    },
                    Variant("Epic Games") {
                        $0.store(.epic, url: EpicGames.storeURL.absoluteString)
                    },
                    Variant("GOG") { $0.store(.gog, url: "https://www.gog.com/") },
                    Variant("Xbox") { $0.store(.xbox, url: XboxGames.storeURL.absoluteString) },
                ]),
            DeveloperModal(
                id: "add-program", title: "Add a program",
                detail: "From the Other section's + button, once the player picked a file. Adds nothing here.",
                symbol: "plus.app",
                variants: [
                    Variant("Windows program") {
                        $0.addProgram("osu!.exe", AddedPick(title: "osu!", form: .program(installer: false)))
                    },
                    Variant("Installer") {
                        $0.addProgram("setup.exe", AddedPick(title: "setup", form: .program(installer: true)))
                    },
                    Variant("Windows Installer package") {
                        $0.addProgram("7z2409-x64.msi", AddedPick(title: "7-Zip 24.09 (x64 edition)", form: .package))
                    },
                    Variant("Mac application") {
                        $0.addProgram("Balatro.app", AddedPick(title: "Balatro", form: .application))
                    },
                    Variant("ARM program") {
                        $0.addProgram("game-arm64.exe") { throw DeveloperModals.failure("backend.added.arm") }
                    },
                    Variant("Reading") {
                        $0.addProgram("game.exe") {
                            try await Task.sleep(for: .seconds(3600))
                            throw CancellationError()
                        }
                    },
                ]),
            DeveloperModal(
                id: "games-folder", title: "Games folder",
                detail: "From Settings › Storage, once the player picked another folder. Moves nothing here.",
                symbol: "externaldrive.fill",
                variants: [
                    Variant("External disk") { $0.gamesFolder() },
                    Variant("ExFAT") { $0.gamesFolder(format: "ExFAT") },
                    Variant("Not enough space") { $0.gamesFolder(available: 120_000_000_000) },
                    Variant("Read-only") { $0.gamesFolder(format: "NTFS", readOnly: true) },
                    Variant("No games") { $0.gamesFolder(games: 0) },
                    Variant("Back to this Mac") { $0.gamesFolder(chosen: nil) },
                ]),
            DeveloperModal(
                id: "uninstall", title: "Uninstall",
                detail: "Alert, from a game's management menu: an installation's, or a stopped download's. "
                    + "Deletes nothing here.",
                symbol: "trash.fill",
                variants: [
                    Variant("Open") { $0.confirmsRemoval = .uninstall },
                    Variant("Delete download") { $0.confirmsRemoval = .download },
                ]),
            DeveloperModal(
                id: "force-quit", title: "Force Quit",
                detail: "Alert, from a running game's button once its quit did not end it. Quits nothing here.",
                symbol: "xmark.octagon.fill",
                variants: [Variant("Open") { $0.forceQuit = DeveloperModals.forceQuitAction }]),
            DeveloperModal(
                id: "stop-game", title: "A game still runs",
                detail: "Alert, when Obelisk quits, restarts or updates over a running game. Stops nothing here.",
                symbol: "power",
                variants: [
                    Variant("Quit") { _ in
                        DeveloperModals.stopGame(L10n.string("app.quit.running.message"), L10n.string("app.quit.stop"))
                    },
                    Variant("Restart") { _ in
                        DeveloperModals.stopGame(L10n.string("app.restart.running.message"),
                                                 L10n.string("app.restart.stop"))
                    },
                    Variant("Update") { _ in
                        DeveloperModals.stopGame(L10n.string("app.update.running.message"),
                                                 L10n.string("app.update.stop"))
                    },
                ]),
        ]
    }
}

/// The modal the gallery shows, with the made-up models behind it.
@MainActor @Observable
final class DeveloperModals {
    var sheet: Sheet?
    var confirmsRemoval: GameRemoval?
    var forceQuit: GameAction?

    /// A sheet and the models it shows, kept while it is open.
    struct Sheet: Identifiable {
        let id = UUID()
        let content: @MainActor (_ close: @escaping () -> Void) -> AnyView
    }

    nonisolated static let gameName = "ELDEN RING"
    nonisolated static let gameID = "1245620"

    private func present<Content: View>(_ content: @escaping @MainActor (_ close: @escaping () -> Void) -> Content) {
        sheet = Sheet { AnyView(content($0)) }
    }

    func cloudConflict(_ section: LibrarySection, title: String, message: String, busy: Bool = false) {
        present { close in
            SteamCloudPromptView(title: "\(title) · \(Self.gameName)", message: message, busy: busy,
                                 onCancel: close, onChooseLocal: close, onChooseCloud: close, storefront: section.rawValue)
                .interactiveDismissDisabled()
        }
    }

    func cloudFailure(_ section: LibrarySection, title: String, message: String, busy: Bool = false,
                      canLaunchAnyway: Bool = true) {
        present { close in
            SteamCloudFailureView(title: "\(title) · \(Self.gameName)", message: message, busy: busy,
                                  canLaunchAnyway: canLaunchAnyway, onRetry: close, onCancel: close,
                                  onLaunchAnyway: close, storefront: section.rawValue)
        }
    }

    func rosetta() {
        let sessions = DeveloperRosettaSessions { [weak self] in self?.sheet = nil }
        // Rust never confirms Rosetta here: the installation fails once the
        // first readiness check comes.
        let model = RosettaModel(sessions: sessions, install: { try await Task.sleep(for: .seconds(3600)) },
                                 readinessDelay: { try await Task.sleep(for: .seconds(3)) })
        model.connect(accountId: 0)
        present { _ in RosettaPromptView(model: model).interactiveDismissDisabled() }
    }

    /// Voile's latest `releases` on GitHub, newest first, offered as a game
    /// that needs the newest would when `required`; without their notes
    /// unless `notes`. A failed read shows as the notes.
    func voileUpdate(required: Bool = false, releases count: Int = 1, notes: Bool = true) {
        Task {
            var releases: [VoileReleaseNotes]
            do {
                releases = try await Self.voileReleases(count)
            } catch {
                releases = [VoileReleaseNotes(version: "v?", notes: "**GitHub's releases could not be read:** "
                                                + error.localizedDescription)]
            }
            if !notes { releases = releases.map { VoileReleaseNotes(version: $0.version, notes: "") } }
            let offer = VoileUpdateOffer(version: releases[0].version, required: required, releases: releases)
            present { close in VoileUpdateSheet(offer: offer) { _ in close() } }
        }
    }

    /// Voile's latest `count` runtime releases on GitHub, newest first, with
    /// their notes as GitHub keeps them: the releases Voile's feed offers,
    /// whose tags read v26.3.0-17, not the archives its build pins.
    nonisolated static func voileReleases(_ count: Int) async throws -> [VoileReleaseNotes] {
        struct Release: Decodable {
            let tagName: String
            let body: String?
            let draft: Bool
        }
        var request = URLRequest(url: URL(string: "https://api.github.com/repos/Zagrios/Voile/releases?per_page=30")!,
                                 timeoutInterval: 20)
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        let (data, response) = try await URLSession.shared.data(for: request)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        guard status == 200 else { throw DeveloperModalFailure("GitHub answered \(status).") }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let releases = try decoder.decode([Release].self, from: data)
            .filter { !$0.draft && $0.tagName.wholeMatch(of: /v\d+\.\d+\.\d+-\d+/) != nil }
            .prefix(count)
            .map { VoileReleaseNotes(version: $0.tagName, notes: ($0.body ?? "").replacingOccurrences(of: "\r", with: "")) }
        guard !releases.isEmpty else { throw DeveloperModalFailure("Voile has no runtime release on GitHub.") }
        return Array(releases)
    }

    /// `answer` is the HTTP status getobelisk.app answers with: 201 gives the
    /// report a code, 429 turns away more reports, anything else fails.
    func bugReport(_ subject: BugReportSubject, answer: Int) {
        let model = Self.makeReport(subject, answer: answer)
        present { close in BugReportSheet(model: model, close: close) }
    }

    static func makeReport(_ subject: BugReportSubject, answer: Int) -> BugReportModel {
        BugReportModel(subject: subject, sources: bugReportSources()) { request in
            try await Task.sleep(for: .seconds(1.5))
            let response = HTTPURLResponse(url: request.url ?? BugReportPayload.endpoint, statusCode: answer,
                                           httpVersion: nil, headerFields: nil)
            return (Data(#"{"code":"K7F3-9QX2"}"#.utf8), response ?? URLResponse())
        }
    }

    /// A few made-up diagnostics, which the report lists: a game's logs and
    /// launch report, and for Obelisk the report alone. Nothing reads
    /// Obelisk's own log or crash reports.
    private static func bugReportSources() -> BugReportSources {
        let folder = FileManager.default.temporaryDirectory.appending(path: "obelisk-developer-modals",
                                                                       directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let logs = ["game.log", "game.previous.log", "input.log"].map { folder.appending(path: $0) }
        let report = folder.appending(path: "launch-report.json")
        for url in logs + [report] {
            try? Data("Made up for the modal gallery.\n".utf8).write(to: url)
        }
        let diagnostics: @Sendable (BugReportSubject, Date) -> [URL] = { subject, _ in
            if case .app = subject { [report] } else { logs + [report] }
        }
        return BugReportSources(diagnostics: diagnostics, crashReports: folder,
                                process: "obelisk-developer-modals", home: NSHomeDirectory(), unifiedLog: { "" },
                                voile: { nil })
    }

    func ratingList() {
        let game = RatedGame(store: .steam, id: Self.gameID, platform: .windows)
        let choices = LaunchChoices(engine: .linux, graphics: .dxmt, rayTracing: false, renderPercent: 75,
                                    lowLatency: true, scrollPercent: 100, gameMode: true, frameCap: 60)
        let options = RatingOptions(choices, customArguments: ["-dx11", "-novid"])
        let alternative = RatingOptions(LaunchChoices(engine: .rosetta, graphics: .d3dMetal, rayTracing: false,
                                                      renderPercent: 100, scrollPercent: 100, gameMode: true),
                                        customArguments: ["-windowed"])
        guard let defaults = UserDefaults(suiteName: "obelisk.developer.ratingList") else { return }
        let ratings = CompatibilityRatings(defaults: defaults, load: {
            [CompatibilityScore(game: game, slug: "elden-ring", rating: 4, count: 3)]
        }, loadReviews: { _, _ in
            let reviews = [("Apple M4 Pro", "Smooth even in busy areas."), ("Apple M3", nil),
                           ("Apple M1", "Some stutter when entering a new area.")]
            return RatingPage(reviews: reviews.enumerated().map { index, item in
                let config = RatingConfiguration(chip: item.0, launchOptions: index == 0 ? options : alternative,
                                                 macosVersion: "27.0", obeliskVersion: "0.6.5", voileVersion: "v26.3.0-13")
                return PlayerRating(rating: 5 - index, comment: item.1,
                                    receivedAt: Date.now.timeIntervalSince1970 - Double(index * 86400),
                                    configuration: config)
            }, next: nil)
        })
        ratings.refresh()
        var local = choices
        local.arguments = "-dx11 -novid"
        let installation = RatingInstallation(load: { Self.launchSettings(local) }, save: {
            local = $0
            return Self.launchSettings(local)
        })
        ratings.showReviews(game, name: Self.gameName, installation: installation)
        guard let list = ratings.browsing else { return }
        present { close in
            RatingListSheet(ratings: ratings, list: list)
                .onChange(of: ratings.browsing == nil) { _, dismissed in if dismissed { close() } }
        }
    }

    func compatibility(native: Bool = false, fails: Bool = false) {
        let suite = "obelisk.developer.ratings"
        guard let defaults = UserDefaults(suiteName: suite) else { return }
        defaults.removePersistentDomain(forName: suite)
        let ratings = CompatibilityRatings(defaults: defaults, load: { [] }, submit: { review in
            try await Task.sleep(for: .seconds(1))
            if fails { throw CompatibilityAPI.Failure.refused }
            return CompatibilityScore(game: review.game, slug: "elden-ring", rating: Double(review.rating), count: 1)
        })
        let options = LaunchChoices(engine: .linux, graphics: .dxmt, rayTracing: false, renderPercent: 75,
                                    lowLatency: true, scrollPercent: 100, gameMode: true, frameCap: 60)
        let played = GamePlayed(launchOptions: native ? LaunchChoices() : options, voile: native ? nil : "v26.3.0-13",
                                customArguments: native ? [] : ["-windowed", "-ResX=1920", "-ResY=1080"])
        ratings.finished(played, id: Self.gameID, title: Self.gameName, store: .steam)
        guard let draft = ratings.draft else { return }
        present { close in
            CompatibilitySheet(ratings: ratings, draft: draft, makeReport: { Self.makeReport($0, answer: 201) })
                .onChange(of: ratings.draft == nil) { _, dismissed in if dismissed { close() } }
                .onDisappear { defaults.removePersistentDomain(forName: suite) }
        }
    }

    /// The ways to support Obelisk, beside the `stars` GitHub and the
    /// `members` Discord would tell, or none as when they do not answer.
    func support(stars: Int?, members: Int?) {
        let model = SupportModel(stars: { stars }, members: { members })
        model.present()
        present { close in SupportSheet(model: model, close: close) }
    }

    /// A folder the player picked: by default 23 games, 271 GB of them to
    /// copy to an APFS disk with room for them.
    func gamesFolder(chosen: URL? = URL(filePath: "/Volumes/Games SSD/Jeux"), games: Int = 23,
                     available: UInt64 = 912_000_000_000, format: String? = nil, readOnly: Bool = false) {
        let path = chosen.map { $0.appending(path: "Obelisk Games").path }
            ?? AppIdentity.libraryDirectory.appending(path: "Games").path
        let proposal = GamesFolderProposal(
            chosen: chosen, path: path, games: games, copiedBytes: games > 0 ? 271_000_000_000 : 0,
            volume: chosen == nil ? "Macintosh HD" : "Games SSD", availableBytes: available, format: format,
            isReadOnly: readOnly)
        present { close in GamesFolderSheet(proposal: proposal, cancel: close, confirm: close) }
    }

    func versions(_ offered: [OfferedVersion], installed: [GameVersion]) {
        versions(installed: installed) { offered }
    }

    func versions(installed: [GameVersion] = [], _ load: @escaping () async throws -> [OfferedVersion]) {
        let model = GameVersionsModel(
            platform: .windows,
            choices: { platform in
                GameVersionChoices(offersBoth: !installed.isEmpty, local: platform == .windows ? installed : [],
                                   show: { _ in }, install: { _ in })
            },
            describe: { $0.localizedDescription },
            load: { _ in try await load() }
        )
        present { _ in GameVersionsSheet(model: model, gameName: Self.gameName) }
    }

    /// Steam's branches of a game, as its page lists them.
    nonisolated static let steamVersions = [
        OfferedVersion(version: GameVersion(), buildName: "", description: nil, buildId: "26979178",
                       updatedAt: 1_796_223_690, sizeBytes: 1_515_794_407),
        OfferedVersion(version: GameVersion(branch: "public-beta"), buildName: "", description: "Public Beta",
                       buildId: "27117786", updatedAt: 1_796_306_977, sizeBytes: 1_520_017_981),
        OfferedVersion(version: GameVersion(branch: "previousversionrollback"), buildName: "",
                       description: "Roll back to the previous version.", buildId: "26731534",
                       updatedAt: 1_794_922_265, sizeBytes: 1_515_675_932),
    ]

    /// GOG's builds of a game, as its page lists them.
    nonisolated static let gogVersions = [
        OfferedVersion(version: GameVersion(), buildName: "2.5", description: nil, buildId: nil,
                       updatedAt: 1_792_682_922, sizeBytes: nil),
        OfferedVersion(version: GameVersion(build: GamePastBuild(id: "60148683633405433", name: "2.4")),
                       buildName: "2.4", description: nil, buildId: nil, updatedAt: 1_792_572_848, sizeBytes: nil),
        OfferedVersion(version: GameVersion(build: GamePastBuild(id: "58989493373906337", name: "2.31a")),
                       buildName: "2.31a", description: nil, buildId: nil, updatedAt: 1_758_028_079, sizeBytes: nil),
        OfferedVersion(version: GameVersion(branch: "Next-gen"), buildName: "4.04b", description: nil, buildId: nil,
                       updatedAt: 1_716_795_867, sizeBytes: nil),
    ]

    func addProgram(_ fileName: String, _ pick: AddedPick) {
        addProgram(fileName) { pick }
    }

    func addProgram(_ fileName: String, _ read: @escaping () async throws -> AddedPick) {
        present { close in AddProgramSheet(fileName: fileName, read: read, add: { _, _ in }, close: close) }
    }

    nonisolated static func failure(_ key: String) -> Error { GameSessionError.Failure(reason: key) }

    func launchSettings(_ load: @escaping () async throws -> LaunchSettings?) {
        let model = LaunchSettingsModel(load: load) { Self.launchSettings($0) }
        present { _ in LaunchSettingsSheet(model: model, gameName: Self.gameName) }
    }

    /// What Rust offers a Windows game, `choices` applied.
    nonisolated static func launchSettings(_ choices: LaunchChoices = LaunchChoices()) -> LaunchSettings {
        let engines = [
            LaunchEngineOffer(engine: .rosetta, translator: .rosetta, defaultGraphics: .d3dMetal, graphics: [
                LaunchGraphicsOffer(graphics: .d3dMetal, options: [.rayTracing, .frameCap]),
                LaunchGraphicsOffer(graphics: .dxmt, options: [.metalFxSpatial, .lowLatency, .frameCap]),
            ], lowestRenderPercent: nil, gameMode: true, compatibility: true, emulateModes: true),
            LaunchEngineOffer(engine: .linux, translator: .fex, defaultGraphics: .dxmt,
                              graphics: [LaunchGraphicsOffer(graphics: .dxmt, options: [.lowLatency, .frameCap])],
                              lowestRenderPercent: 1, gameMode: true),
        ]
        let engine = choices.engine ?? .rosetta
        let offer = engines.first { $0.engine == engine } ?? engines[0]
        let graphics = choices.graphics.flatMap { chosen in offer.graphics.contains { $0.graphics == chosen } ? chosen : nil }
            ?? offer.defaultGraphics
        let compatibility = offer.compatibility && choices.compatibility
        // Wine's own Direct3D takes none of the backend's options.
        let options = compatibility ? [] : offer.graphics.first { $0.graphics == graphics }?.options ?? []
        let renderPercent = offer.lowestRenderPercent == nil
            ? RenderPercent.native : (choices.renderPercent ?? RenderPercent.native)
        return LaunchSettings(engine: engine, graphics: graphics, rayTracing: choices.rayTracing ?? false,
                              compatibility: compatibility,
                              renderPercent: renderPercent,
                              metalfxSpatial: options.contains(.metalFxSpatial) && choices.metalfxSpatial,
                              lowLatency: options.contains(.lowLatency) && choices.lowLatency,
                              emulateModes: offer.emulateModes && choices.emulateModes,
                              scrollPercent: choices.scrollPercent ?? ScrollPercent.normal,
                              performanceHud: choices.performanceHud,
                              gameMode: !offer.gameMode || choices.gameMode ?? true,
                              frameCap: options.contains(.frameCap)
                                  ? choices.frameCap.map { $0 == FrameCap.display ? 120 : $0 } : nil,
                              variables: choices.variables, dllOverrides: choices.dllOverrides,
                              choices: choices, defaultEngine: .rosetta, engines: engines)
    }

    func achievements(_ fetch: @escaping @MainActor @Sendable () async throws -> [GameAchievement]) {
        let model = GameAchievementsModel(storeID: LibrarySection.steam.rawValue) { _ in
            L10n.message("backend.steam.achievements.invalidResponse")
        }
        model.load(fetch)
        present { _ in GameAchievementsView(model: model, gameName: Self.gameName) { model.load(fetch) } }
    }

    static var achievements: [GameAchievement] {
        let day: TimeInterval = 24 * 3600
        let unlocked = Date(timeIntervalSinceNow: -40 * day)
        let items: [(name: String, description: String, unlocked: Date?)] = [
            ("The Roundtable Hold", "Arrived at the Roundtable Hold", unlocked),
            ("Shardbearer Godrick", "Defeated Shardbearer Godrick", unlocked + 2 * day),
            ("Great Rune", "Restored the power of a Great Rune", unlocked + 2 * day),
            ("Legendary Armaments", "Acquired all legendary armaments", nil),
            ("Elden Lord", "Achieved the \"Elden Lord\" ending", nil),
        ]
        return items.enumerated().map { index, item in
            GameAchievement(id: String(index), name: item.name, description: item.description, iconUrl: "",
                            hidden: false, unlocked: item.unlocked != nil, unlockDate: item.unlocked)
        } + [GameAchievement(id: "hidden", name: "", description: "", iconUrl: "", hidden: true, unlocked: false,
                             unlockDate: nil)]
    }

    func friends(_ connection: FriendsConnectionState, friends: [FriendPresentation]? = nil) {
        let account = FriendsAccountIdentity(storeID: LibrarySection.steam.rawValue, accountID: "0")
        let state = FriendsPresentationState(
            store: FriendsStoreIdentity(.steam),
            account: account, friends: friends ?? Self.friends(of: account), connection: connection,
            lastKnownOnlineCount: connection == .interrupted ? 4 : nil)
        let avatars = FriendsAvatarCache()
        present { close in
            FriendsModal(state: state, avatars: avatars, dismiss: { close() }, retry: {}, signIn: { close() })
                .frame(width: 520, height: 550)
        }
    }

    private static func friends(of account: FriendsAccountIdentity) -> [FriendPresentation] {
        let friends: [(String, FriendPresence, String?)] = [
            ("Mira Okafor", .online, "ELDEN RING"),
            ("Jonas Lindqvist", .online, "Rocket League"),
            ("Ana Sousa", .online, nil),
            ("Theo Marchand", .away, nil),
            ("Kenji Watanabe", .busy, nil),
            ("Lea Brandt", .snooze, nil),
            ("Sam Carter", .offline, nil),
            ("Priya Raman", .offline, nil),
            ("Noah Fischer", .unknown, nil),
        ]
        return friends.enumerated().map { index, friend in
            FriendPresentation(id: FriendIdentity(account: account, friendID: String(index)), name: friend.0,
                               avatarURL: nil, presence: friend.1,
                               activity: friend.2.map { FriendGameActivity(id: $0, name: $0) })
        }
    }

    func store(_ section: LibrarySection, url: String) {
        guard let url = URL(string: url) else { return }
        let store = StorePresentation(section: section) {
            WebPageStart(url: url)
        }
        present { close in
            StorefrontStoreModal(store: store, close: close)
                .frame(width: 1000, height: 680)
        }
    }

    static var forceQuitAction: GameAction {
        GameAction(kind: .running(.forceQuit), title: L10n.string("model.game.forceQuit"), isAvailable: true,
                   launches: false)
    }

    static func stopGame(_ message: String, _ stop: String) {
        _ = AppLifecycle.confirmsStoppingGames(running: message, stop: stop)
    }
}

extension View {
    /// Presents the gallery's modals over this view.
    func developerModals(_ modals: DeveloperModals) -> some View {
        modifier(DeveloperModalsPresentation(modals: modals))
    }
}

private struct DeveloperModalsPresentation: ViewModifier {
    @Bindable var modals: DeveloperModals

    func body(content: Content) -> some View {
        content
            .sheet(item: $modals.sheet) { sheet in sheet.content { modals.sheet = nil } }
            .removalConfirmation(modals.confirmsRemoval ?? .uninstall, DeveloperModals.gameName,
                                 isPresented: Binding(get: { modals.confirmsRemoval != nil },
                                                      set: { if !$0 { modals.confirmsRemoval = nil } }),
                                 canRemove: true) {}
            .forceQuitConfirmation(DeveloperModals.gameName, for: DeveloperModals.forceQuitAction,
                                   asking: $modals.forceQuit)
    }
}

/// A Rosetta requirement always waiting; its cancellation closes the sheet.
@MainActor
private final class DeveloperRosettaSessions: RosettaSessions {
    struct Prompt: Equatable {}
    private let close: () -> Void

    init(close: @escaping () -> Void) {
        self.close = close
    }

    func rosettaPrompt(accountId: Int) -> Prompt? { Prompt() }
    func resumeAfterRosetta(_ prompt: Prompt) async throws { throw DeveloperModalFailure("Rosetta is not ready") }
    func cancelRosetta(_ prompt: Prompt) { close() }
    static func rosettaUnavailable(_ error: Error) -> Bool { false }
}

private struct DeveloperModalFailure: LocalizedError {
    let errorDescription: String?

    init(_ description: String) {
        errorDescription = description
    }
}
#endif
