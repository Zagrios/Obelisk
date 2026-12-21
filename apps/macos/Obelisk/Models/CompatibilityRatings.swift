import Foundation
import Observation

/// Native and Windows builds can have very different compatibility.
struct RatedGame: Codable, Hashable {
    let store: String
    let id: String
    let platform: String

    init(store: SessionStorefront, id: String, platform: GamePlatform) {
        self.store = store.siteName
        self.id = id
        self.platform = platform == .mac ? "macos" : "windows"
    }

    var key: String { "obelisk.rating.\(store).\(platform).\(id)" }
}

/// Only resolved controls and filtered switches, never the full command line or environment.
/// Why submitting a rating through the service failed.
enum CompatibilityRatingFailure: Error {
    case noRun
    case invalid
    case unchanged
    case tooMany
    case refused
}

struct RatingOptions: Codable, Equatable {
    let engine: String
    let graphics: String
    let rayTracing: Bool
    let compatibility: Bool
    let renderPercent: UInt32
    let metalfxSpatial: Bool
    let lowLatency: Bool
    let emulateModes: Bool
    let scrollPercent: UInt16
    let performanceHud: Bool
    let gameMode: Bool
    let frameCap: UInt32?
    let profileArguments: [String]?
    let customArguments: [String]?

    /// Keep reviews from newer clients readable even when their engine is unknown.
    var launchEngine: LaunchEngine? {
        switch engine {
        case "rosetta": .rosetta
        case "linux": .linux
        case "arm64": .arm64
        default: nil
        }
    }

    var launchGraphics: LaunchGraphics? {
        switch graphics {
        case "dxmt": .dxmt
        case "d3dmetal": .d3dMetal
        default: nil
        }
    }

    /// Builds options from explicit fields, for a review the client supplies.
    init(engine: String, graphics: String, rayTracing: Bool, compatibility: Bool, renderPercent: UInt32,
         metalfxSpatial: Bool, lowLatency: Bool, emulateModes: Bool, scrollPercent: UInt16,
         performanceHud: Bool, gameMode: Bool, frameCap: UInt32?, profileArguments: [String]?,
         customArguments: [String]?) {
        self.engine = engine
        self.graphics = graphics
        self.rayTracing = rayTracing
        self.compatibility = compatibility
        self.renderPercent = renderPercent
        self.metalfxSpatial = metalfxSpatial
        self.lowLatency = lowLatency
        self.emulateModes = emulateModes
        self.scrollPercent = scrollPercent
        self.performanceHud = performanceHud
        self.gameMode = gameMode
        self.frameCap = frameCap
        self.profileArguments = profileArguments
        self.customArguments = customArguments
    }

    init?(_ choices: LaunchChoices, profileArguments: [String] = [], customArguments: [String] = []) {
        guard let engine = choices.engine, let graphics = choices.graphics,
              let rayTracing = choices.rayTracing, let renderPercent = choices.renderPercent,
              let scrollPercent = choices.scrollPercent, let gameMode = choices.gameMode else { return nil }
        self.engine = switch engine {
        case .rosetta: "rosetta"
        case .linux: "linux"
        case .arm64: "arm64"
        }
        self.graphics = graphics == .dxmt ? "dxmt" : "d3dmetal"
        self.rayTracing = rayTracing
        compatibility = choices.compatibility
        self.renderPercent = renderPercent
        metalfxSpatial = choices.metalfxSpatial
        lowLatency = choices.lowLatency
        emulateModes = choices.emulateModes
        self.scrollPercent = scrollPercent
        performanceHud = choices.performanceHud
        self.gameMode = gameMode
        frameCap = choices.frameCap
        self.profileArguments = profileArguments.isEmpty ? nil : profileArguments
        self.customArguments = customArguments.isEmpty ? nil : customArguments
    }
}

struct CompatibilityReview: Encodable, Equatable {
    let game: RatedGame
    let name: String
    /// Random per game and platform, so editing or retrying replaces one vote.
    let reviewId: UUID
    let rating: Int
    let comment: String?
    let launchOptions: RatingOptions?
    let chip: String
    let macosVersion: String
    let obeliskVersion: String
    let voileVersion: String?
}

struct RatingConfiguration: Decodable, Equatable {
    let chip: String
    let launchOptions: RatingOptions?
    let macosVersion: String
    let obeliskVersion: String
    let voileVersion: String?
}

struct PlayerRating: Decodable, Equatable {
    let rating: Int
    let comment: String?
    let receivedAt: TimeInterval
    let configuration: RatingConfiguration
}

struct RatingPage: Decodable {
    let reviews: [PlayerRating]
    let next: String?
}

struct CompatibilityScore: Decodable, Equatable {
    let game: RatedGame
    let slug: String
    let rating: Double
    let count: Int

    var isValid: Bool { (1...5).contains(rating) && count > 0 }
    var value: String { rating.formatted(.number.precision(.fractionLength(1)).locale(L10n.locale)) + "/5" }
    var page: URL { URL(string: "https://getobelisk.app/games")!.appending(path: slug) }
}

enum CompatibilityAPI {
    enum Failure: Error { case tooMany, refused }
    private static let endpoint = URL(string: "https://getobelisk.app/api/compatibility")!
    private static let session = URLSession(configuration: .ephemeral)

    static func fetch() async throws -> [CompatibilityScore] {
        struct Answer: Decodable { let games: [CompatibilityScore] }
        let (data, response) = try await session.data(for: URLRequest(url: endpoint, timeoutInterval: 20))
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw Failure.refused }
        return try JSONDecoder().decode(Answer.self, from: data).games
    }

    static func reviewsRequest(_ game: RatedGame, before: String?) -> URLRequest {
        var url = URLComponents(url: endpoint.appending(path: "reviews"), resolvingAgainstBaseURL: false)!
        url.queryItems = [URLQueryItem(name: "store", value: game.store), URLQueryItem(name: "id", value: game.id),
                          URLQueryItem(name: "platform", value: game.platform)]
        if let before { url.queryItems?.append(URLQueryItem(name: "before", value: before)) }
        // URLSearchParams treats a literal plus in a store ID as a space.
        url.percentEncodedQuery = url.percentEncodedQuery?.replacingOccurrences(of: "+", with: "%2B")
        return URLRequest(url: url.url!, timeoutInterval: 20)
    }

    static func reviews(_ game: RatedGame, before: String?) async throws -> RatingPage {
        let (data, response) = try await session.data(for: reviewsRequest(game, before: before))
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw Failure.refused }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(RatingPage.self, from: data)
    }

    static func request(_ review: CompatibilityReview) throws -> URLRequest {
        var request = URLRequest(url: endpoint, timeoutInterval: 20)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        request.httpBody = try encoder.encode(review)
        return request
    }

    static func submit(_ review: CompatibilityReview) async throws -> CompatibilityScore {
        let (data, response) = try await session.data(for: request(review))
        let status = (response as? HTTPURLResponse)?.statusCode
        if status == 429 { throw Failure.tooMany }
        guard status == 200 else { throw Failure.refused }
        return try JSONDecoder().decode(CompatibilityScore.self, from: data)
    }
}

/// The last run is kept locally even if the player closes the sheet. They
/// can rate it later from the game page without running the game again.
struct RatedRun: Codable, Equatable {
    let game: RatedGame
    let name: String
    let reviewId: UUID
    let options: RatingOptions?
    let voile: String?
    let chip: String
    let macosVersion: String
    let obeliskVersion: String
    var rating = 0
    var comment: String?

    /// Keep the last vote if the player skips rating a new configuration.
    var ratingBeforeChange: Int?
    var lastSubmittedRating: Int? { rating == 0 ? ratingBeforeChange : rating }

    var configuration: RatingConfiguration {
        RatingConfiguration(chip: chip, launchOptions: options, macosVersion: macosVersion,
                            obeliskVersion: obeliskVersion, voileVersion: voile)
    }
}

/// Bound to the installation that opened the ratings, never to the cached review page.
@MainActor
struct RatingInstallation {
    let load: () async throws -> LaunchSettings?
    let save: (LaunchChoices) async throws -> LaunchSettings?
}

/// Publication filters private data. Importing another player's input separately
/// requires known switches with exact, bounded values and no command syntax.
struct RatingArgumentImport {
    let line: String?
    let skipped: Bool

    init(_ arguments: [String]) {
        var accepted: [String] = []
        var remaining = arguments[...]
        while let argument = remaining.popFirst() {
            guard !argument.isEmpty, argument.utf8.allSatisfy({ $0 < 128 }) else { continue }
            let option = argument.lowercased()
            switch option {
            case "-dx9", "-dx10", "-dx11", "-dx12", "-d3d9", "-d3d10", "-d3d11", "-d3d12",
                 "-vulkan", "-opengl", "-force-d3d11", "-force-d3d12", "-force-vulkan",
                 "-windowed", "-fullscreen", "-borderless", "-noborder", "-window-mode=borderless",
                 "-novid", "-nosplash", "-nomovies", "-nosound", "-nostartupmovies",
                 "-useallavailablecores":
                accepted.append(argument)
            default:
                let parts = option.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
                let range: ClosedRange<Int>
                switch parts[0] {
                case "-w", "-width", "-resx", "-screen-width", "-h", "-height", "-resy", "-screen-height":
                    range = 240...8192
                case "-refresh", "-freq", "-fps", "-fpsmax", "+fps_max":
                    range = 1...1000
                default: continue
                }
                let inline = parts.count == 2
                guard let value = inline ? String(parts[1]) : remaining.first,
                      value.wholeMatch(of: /[1-9][0-9]{0,3}/) != nil,
                      let number = Int(value), range.contains(number) else { continue }
                accepted.append(argument)
                if !inline { accepted.append(remaining.removeFirst()) }
            }
        }
        let result = accepted.joined(separator: " ")
        // Keep the entire proposed command line readable in the confirmation.
        let tooLong = result.utf8.count > 256
        line = result.isEmpty || tooLong ? nil : result
        skipped = tooLong || accepted.count != arguments.count
    }
}

/// Apply only controls the local runtime offers and the custom arguments shown in the preview.
@MainActor @Observable
final class RatingProfile: Identifiable {
    enum Phase: Equatable {
        case loading, unavailable, ready, saving, saved, failed(String)
    }

    struct Change: Identifiable {
        let id: String
        let before: String
        let after: String
    }

    private struct Comparison {
        let current: LaunchSettings
        let choices: LaunchChoices
        let changes: [Change]
        let skippedArguments: Bool
        let fittedFrameCap: UInt32?
    }

    private let configuration: RatingConfiguration
    private let installation: RatingInstallation
    private var comparison: Comparison?
    private(set) var phase = Phase.loading
    var fittedFrameCap: UInt32? { comparison?.fittedFrameCap }
    var changes: [Change] { comparison?.changes ?? [] }
    var skippedArguments: Bool { comparison?.skippedArguments ?? false }

    init(configuration: RatingConfiguration, installation: RatingInstallation) {
        self.configuration = configuration
        self.installation = installation
    }

    /// The badge and the confirmation must agree on what would change.
    static func matches(_ configuration: RatingConfiguration, current: LaunchSettings) -> Bool {
        compare(configuration, with: current)?.changes.isEmpty == true
    }

    func preview() async {
        guard phase != .saving else { return }
        phase = .loading
        do {
            guard let current = try await installation.load() else {
                phase = .unavailable
                return
            }
            prepare(current)
        } catch {
            phase = .failed(error.localizedDescription)
        }
    }

    private func prepare(_ current: LaunchSettings) {
        comparison = Self.compare(configuration, with: current)
        phase = comparison == nil ? .unavailable : .ready
    }

    private static func compare(_ configuration: RatingConfiguration, with current: LaunchSettings) -> Comparison? {
        guard let options = configuration.launchOptions,
              let engine = options.launchEngine, let graphics = options.launchGraphics,
              let offer = current.engines.first(where: { $0.engine == engine }),
              let backend = offer.graphics.first(where: { $0.graphics == graphics }),
              !options.compatibility || offer.compatibility,
              (1...100).contains(options.renderPercent), (25...400).contains(options.scrollPercent),
              options.frameCap.map({ (1...1000).contains($0) }) ?? true else {
            return nil
        }

        let supported = options.compatibility ? [] : backend.options
        guard !options.metalfxSpatial || supported.contains(.metalFxSpatial),
              !options.lowLatency || supported.contains(.lowLatency),
              !options.emulateModes || offer.emulateModes,
              options.frameCap == nil || supported.contains(.frameCap),
              options.renderPercent == 100 || options.renderPercent >= (offer.lowestRenderPercent ?? 100),
              options.gameMode || offer.gameMode else {
            return nil
        }

        // Preserve the display-rate choice if it already gives the requested cap.
        let cap = options.frameCap != nil && options.frameCap == current.frameCap
            ? current.choices.frameCap : options.frameCap
        let rayTracing = supported.contains(.rayTracing) ? options.rayTracing : nil
        // An absent or fully filtered list cannot tell us whether the author used any arguments.
        let arguments = RatingArgumentImport(options.customArguments ?? [])
        let launchArguments = arguments.line ?? current.choices.arguments
        let choices = LaunchChoices(arguments: launchArguments, engine: engine, graphics: graphics,
                                    rayTracing: rayTracing, compatibility: options.compatibility,
                                    renderPercent: options.renderPercent, metalfxSpatial: options.metalfxSpatial,
                                    lowLatency: options.lowLatency, emulateModes: options.emulateModes,
                                    scrollPercent: options.scrollPercent, performanceHud: options.performanceHud,
                                    gameMode: options.gameMode, frameCap: cap)
        var changes: [Change] = []
        func change<T: Equatable>(_ key: String, _ before: T, _ after: T, _ name: (T) -> String) {
            guard before != after else { return }
            changes.append(Change(id: key, before: name(before), after: name(after)))
        }
        func toggle(_ key: String, _ before: Bool, _ after: Bool) {
            change(key, before, after) { L10n.string($0 ? "ui.rating.enabled" : "ui.rating.disabled") }
        }
        change("ui.launch_settings.engine", current.engine, engine, LaunchSettingsSheet.name(of:))
        let renderer: GraphicsRenderer = options.compatibility ? .compatibility : .backend(graphics)
        change("ui.launch_settings.backend", GraphicsRenderer(current), renderer, LaunchSettingsSheet.name(of:))
        change("ui.launch_settings.render_percent", current.renderPercent, options.renderPercent, RenderPercent.name(of:))
        // The same request can resolve to fewer FPS on this display.
        if current.frameCap == nil || current.choices.frameCap != cap {
            change("ui.launch_settings.frame_cap", current.frameCap, cap, FrameCap.name(of:))
        }
        let fitted = current.choices.frameCap == cap && current.frameCap != options.frameCap ? current.frameCap : nil
        change("ui.launch_settings.scroll_percent", current.scrollPercent, options.scrollPercent, ScrollPercent.name(of:))
        if let rayTracing { toggle("ui.launch_settings.ray_tracing", current.rayTracing, rayTracing) }
        toggle("ui.launch_settings.metalfx_spatial", current.metalfxSpatial, options.metalfxSpatial)
        toggle("ui.launch_settings.low_latency", current.lowLatency, options.lowLatency)
        toggle("ui.launch_settings.emulate_modes", current.emulateModes, options.emulateModes)
        toggle("ui.launch_settings.performance_hud", current.performanceHud, options.performanceHud)
        toggle("ui.launch_settings.game_mode", current.gameMode, options.gameMode)
        if let line = arguments.line {
            change("ui.launch_settings.arguments", current.choices.arguments, line) { $0 ?? "—" }
        }
        return Comparison(current: current, choices: choices, changes: changes,
                          skippedArguments: arguments.skipped, fittedFrameCap: fitted)
    }

    func apply() async {
        guard phase == .ready, let preview = comparison, !preview.changes.isEmpty else { return }
        phase = .saving
        do {
            // If another edit landed during the preview, ask again with the new differences.
            guard let current = try await installation.load() else {
                phase = .unavailable
                return
            }
            guard current == preview.current else {
                prepare(current)
                return
            }
            // Rust normalizes choices against the game defaults. Check the effective settings.
            guard let saved = try await installation.save(preview.choices),
                  saved.choices.arguments == preview.choices.arguments,
                  let result = Self.compare(configuration, with: saved), result.changes.isEmpty else {
                phase = .unavailable
                return
            }
            comparison = result
            phase = .saved
        } catch {
            phase = .failed(error.localizedDescription)
        }
    }
}

@MainActor @Observable
final class RatingList: Identifiable {
    typealias Load = @Sendable (RatedGame, String?) async throws -> RatingPage

    let game: RatedGame
    let name: String
    var installation: RatingInstallation?
    private let load: Load
    private(set) var reviews: [PlayerRating] = []
    private(set) var next: String?
    private(set) var loading = false
    private(set) var failed = false
    private(set) var fetchedAt: Date?

    init(game: RatedGame, name: String, load: @escaping Load) {
        self.game = game
        self.name = name
        self.load = load
    }

    func fetchNext() async {
        guard !loading, fetchedAt == nil || next != nil else { return }
        loading = true
        failed = false
        defer { loading = false }
        do {
            let page = try await load(game, next)
            try Task.checkCancellation()
            reviews.append(contentsOf: page.reviews)
            next = page.next
            if fetchedAt == nil { fetchedAt = .now }
        } catch {
            failed = !Task.isCancelled
        }
    }
}

@MainActor @Observable
final class RatingDraft: Identifiable {
    static let commentLimit = 400
    enum Phase: Equatable { case editing, sending, failed(tooMany: Bool) }

    let run: RatedRun
    var rating: Int
    var comment: String
    var phase = Phase.editing
    var trimmed: String { comment.trimmingCharacters(in: .whitespacesAndNewlines) }
    var canSend: Bool {
        (1...5).contains(rating) && comment.count <= Self.commentLimit && phase != .sending
            && (rating != run.rating || trimmed != (run.comment ?? ""))
    }

    var reportSubject: BugReportSubject? {
        guard rating == 1, let store = [SessionStorefront.steam, .epic, .gog, .xbox]
            .first(where: { $0.siteName == run.game.store }) else { return nil }
        return .game(store: store, id: run.game.id, name: run.name)
    }

    init(_ run: RatedRun) {
        self.run = run
        rating = run.rating
        comment = run.comment ?? ""
    }
}

@MainActor @Observable
final class CompatibilityRatings {
    enum TableState { case idle, loading, available, failed }

    /// Preserve the player's former choice to disable performance sharing.
    private static let promptsKey = "obelisk.games.askForRatings"
    static let lifetime: TimeInterval = 3600
    var promptsEnabled: Bool {
        didSet { defaults.set(promptsEnabled, forKey: Self.promptsKey) }
    }
    var draft: RatingDraft?
    var browsing: RatingList?
    private(set) var scores: [RatedGame: CompatibilityScore] = [:]
    private(set) var tableState = TableState.idle
    private var runs: [RatedGame: RatedRun] = [:]
    @ObservationIgnored private var queued: [RatedGame] = []
    @ObservationIgnored private var requested: RatedGame?
    @ObservationIgnored private var recentList: RatingList?
    @ObservationIgnored private var lastAttempt: Date?
    @ObservationIgnored private var confirmedAt: [RatedGame: Date] = [:]
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let mac: MacHardware
    @ObservationIgnored private let obeliskVersion: String
    @ObservationIgnored private let load: @Sendable () async throws -> [CompatibilityScore]
    @ObservationIgnored private let loadReviews: RatingList.Load
    @ObservationIgnored private let submit: @Sendable (CompatibilityReview) async throws -> CompatibilityScore

    init(defaults: UserDefaults, mac: MacHardware = .current, obeliskVersion: String = AppIdentity.version,
         load: @escaping @Sendable () async throws -> [CompatibilityScore] = CompatibilityAPI.fetch,
         loadReviews: @escaping RatingList.Load = CompatibilityAPI.reviews,
         submit: @escaping @Sendable (CompatibilityReview) async throws -> CompatibilityScore = CompatibilityAPI.submit) {
        self.defaults = defaults
        self.mac = mac
        self.obeliskVersion = obeliskVersion
        self.load = load
        self.loadReviews = loadReviews
        self.submit = submit
        promptsEnabled = defaults.object(forKey: Self.promptsKey) as? Bool
            ?? defaults.object(forKey: "obelisk.games.sharePerformance") as? Bool ?? true
    }

    /// One table for every game, at most once an hour. Opening a game page
    /// never identifies that game to the server.
    func refresh(now: Date = .now) {
        guard tableState != .loading, lastAttempt.map({ now.timeIntervalSince($0) >= Self.lifetime }) ?? true else { return }
        lastAttempt = now
        tableState = .loading
        Task {
            guard let games = try? await load() else {
                tableState = .failed
                return
            }
            var table = Dictionary(games.filter(\.isValid).map { ($0.game, $0) }, uniquingKeysWith: { first, _ in first })
            // The CDN can serve the previous summary for 60 seconds. Compare
            // against request start so a vote confirmed in flight also wins.
            confirmedAt = confirmedAt.filter { now.timeIntervalSince($0.value) < 60 }
            for game in confirmedAt.keys { table[game] = scores[game] }
            scores = table
            tableState = .available
        }
    }

    func retryRefresh() {
        guard tableState == .failed else { return }
        lastAttempt = nil
        refresh()
    }

    func lastRun(_ game: RatedGame) -> RatedRun? {
        runs[game] ?? defaults.data(forKey: game.key).flatMap { try? JSONDecoder().decode(RatedRun.self, from: $0) }
    }

    private func remember(_ run: RatedRun) {
        runs[run.game] = run
        defaults.set(try? JSONEncoder().encode(run), forKey: run.game.key)
    }

    /// Submits the player's rating for `game` using the last run recorded for
    /// it, and returns the server's score. Throws when no run was recorded or
    /// the server refuses the review.
    func rate(_ game: RatedGame, rating: Int, comment: String?) async throws -> CompatibilityScore {
        guard let run = lastRun(game) else { throw CompatibilityRatingFailure.noRun }
        guard (1...5).contains(rating), comment == nil || comment!.count <= RatingDraft.commentLimit
        else { throw CompatibilityRatingFailure.invalid }
        let trimmed = comment?.trimmingCharacters(in: .whitespacesAndNewlines)
        let text = trimmed?.isEmpty == true ? nil : trimmed
        guard rating != run.rating || text != run.comment else { throw CompatibilityRatingFailure.unchanged }
        var updated = run
        updated.rating = rating
        updated.ratingBeforeChange = nil
        updated.comment = text
        let review = CompatibilityReview(game: updated.game, name: updated.name, reviewId: updated.reviewId,
                                         rating: updated.rating, comment: updated.comment,
                                         launchOptions: updated.options, chip: updated.chip,
                                         macosVersion: updated.macosVersion, obeliskVersion: updated.obeliskVersion,
                                         voileVersion: updated.voile)
        let score: CompatibilityScore
        do {
            score = try await submit(review)
        } catch CompatibilityAPI.Failure.tooMany {
            throw CompatibilityRatingFailure.tooMany
        } catch {
            throw CompatibilityRatingFailure.refused
        }
        guard score.isValid, score.game == game else { throw CompatibilityRatingFailure.refused }
        scores[game] = score
        if recentList?.game == game { recentList = nil }
        confirmedAt[game] = .now
        if lastRun(game) == run { remember(updated) }
        return score
    }

    /// Save the session before prompting so dismissing the sheet counts as having been asked.
    func finished(_ played: GamePlayed, id: String, title: String?, store: SessionStorefront) {
        guard store != .added, let title, !title.isEmpty else { return }
        let options = RatingOptions(played.launchOptions, profileArguments: played.profileArguments,
                                    customArguments: played.customArguments)
        guard options != nil || played.launchOptions.engine == nil else { return }
        let game = RatedGame(store: store, id: id, platform: options == nil ? .mac : .windows)
        let previous = lastRun(game)
        let recheckOneStar = previous?.lastSubmittedRating == 1 && previous?.obeliskVersion != obeliskVersion
        let changed = previous == nil || previous?.options != options || previous?.voile != played.voile || recheckOneStar
        let run = RatedRun(game: game, name: title, reviewId: previous?.reviewId ?? UUID(), options: options,
                           voile: played.voile, chip: mac.chip, macosVersion: mac.macOSVersion,
                           obeliskVersion: obeliskVersion, rating: changed ? 0 : previous?.rating ?? 0,
                           comment: changed ? nil : previous?.comment,
                           ratingBeforeChange: changed ? previous?.lastSubmittedRating : previous?.ratingBeforeChange)
        if previous != run { remember(run) }
        guard changed, promptsEnabled else { return }
        if draft == nil && browsing == nil { draft = RatingDraft(run) }
        else if !queued.contains(game) { queued.append(game) }
    }

    /// Keep the last list for quick reopens without retaining the whole library.
    func showReviews(_ game: RatedGame, name: String, installation: RatingInstallation? = nil) {
        guard draft == nil, browsing == nil else { return }
        refresh()
        if let recentList, recentList.game == game, let date = recentList.fetchedAt,
           Date.now.timeIntervalSince(date) < 300 {
            browsing = recentList
        } else {
            let list = RatingList(game: game, name: name, load: loadReviews)
            recentList = list
            browsing = list
        }
        browsing?.installation = game.platform == "windows" ? installation : nil
    }

    func present(_ game: RatedGame) {
        guard draft == nil, let run = lastRun(game) else { return }
        if browsing != nil {
            // Wait for the list sheet to finish dismissing before opening the editor.
            requested = game
            queued.removeAll { $0 == game }
            browsing = nil
            return
        }
        draft = RatingDraft(run)
    }

    func presentNext() {
        if let game = requested {
            requested = nil
            present(game)
            return
        }
        guard promptsEnabled, draft == nil, !queued.isEmpty else { return }
        present(queued.removeFirst())
    }

    func send(_ draft: RatingDraft) async {
        guard draft === self.draft, draft.canSend else { return }
        draft.phase = .sending
        var run = draft.run
        run.rating = draft.rating
        run.ratingBeforeChange = nil
        run.comment = draft.trimmed.isEmpty ? nil : draft.trimmed
        let review = CompatibilityReview(game: run.game, name: run.name, reviewId: run.reviewId, rating: run.rating,
                                         comment: run.comment, launchOptions: run.options, chip: run.chip,
                                         macosVersion: run.macosVersion, obeliskVersion: run.obeliskVersion,
                                         voileVersion: run.voile)
        do {
            let score = try await submit(review)
            guard score.isValid, score.game == run.game else { throw CompatibilityAPI.Failure.refused }
            scores[run.game] = score
            if recentList?.game == run.game { recentList = nil }
            confirmedAt[run.game] = .now
            if lastRun(run.game) == draft.run { remember(run) }
            self.draft = nil
        } catch CompatibilityAPI.Failure.tooMany {
            draft.phase = .failed(tooMany: true)
        } catch {
            draft.phase = .failed(tooMany: false)
        }
    }
}
