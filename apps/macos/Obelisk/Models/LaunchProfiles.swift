import Foundation

/// What renders a game's Direct3D, as the GPU menu offers it: a graphics
/// backend, or Wine's own Direct3D through OpenGL, which Rust keeps apart
/// from the backend.
enum GraphicsRenderer: Hashable {
    case backend(LaunchGraphics)
    case compatibility

    init(_ settings: LaunchSettings) {
        self = settings.compatibility ? .compatibility : .backend(settings.graphics)
    }
}

extension RatingOptions {
    func supportedOptions(on current: LaunchSettings) -> [LaunchGraphicsOption]? {
        guard let engine = launchEngine, let graphics = launchGraphics,
              let offer = current.engines.first(where: { $0.engine == engine }),
              let backend = offer.graphics.first(where: { $0.graphics == graphics }),
              !compatibility || offer.compatibility,
              (1...100).contains(renderPercent), (25...400).contains(scrollPercent),
              frameCap.map({ (1...1000).contains($0) }) ?? true else {
            return nil
        }

        let supported = compatibility ? [] : backend.options
        guard !metalfxSpatial || supported.contains(.metalFxSpatial),
              !lowLatency || supported.contains(.lowLatency),
              !emulateModes || offer.emulateModes,
              frameCap == nil || supported.contains(.frameCap),
              renderPercent == 100 || renderPercent >= (offer.lowestRenderPercent ?? 100),
              gameMode || offer.gameMode else {
            return nil
        }

        return supported
    }

    /// A suggestion never imports another player's command line, HUD, scroll speed or FPS limit.
    var profileControls: LaunchChoices? {
        guard let engine = launchEngine, let graphics = launchGraphics else { return nil }
        return LaunchChoices(engine: engine, graphics: graphics, rayTracing: rayTracing,
                             compatibility: compatibility, renderPercent: renderPercent,
                             metalfxSpatial: metalfxSpatial, lowLatency: lowLatency,
                             emulateModes: emulateModes, gameMode: gameMode)
    }
}

extension LaunchSettings {
    var profileControls: LaunchChoices {
        LaunchChoices(engine: engine, graphics: graphics, rayTracing: rayTracing,
                      compatibility: compatibility, renderPercent: renderPercent,
                      metalfxSpatial: metalfxSpatial, lowLatency: lowLatency,
                      emulateModes: emulateModes, gameMode: gameMode, frameCap: frameCap)
    }
}

/// Use the same identity for grouping votes, excluding a failed run and checking the saved settings.
/// Only effective controls matter. In particular OpenGL replaces both Direct3D backends.
struct LaunchProfileKey: Codable, Hashable {
    private let engine: String
    private let renderer: String
    let rayTracing: Bool
    let renderPercent: UInt32
    let metalfxSpatial: Bool
    let lowLatency: Bool
    let emulateModes: Bool
    let gameMode: Bool

    init?(_ choices: LaunchChoices) {
        guard let selected = choices.engine, let graphics = choices.graphics else { return nil }
        engine = switch selected {
        case .linux: "linux"
        case .rosetta: "rosetta"
        case .arm64: "arm64"
        }
        renderer = choices.compatibility ? "opengl" : (graphics == .dxmt ? "dxmt" : "d3dmetal")
        rayTracing = selected == .rosetta && renderer == "d3dmetal" && choices.rayTracing == true
        renderPercent = selected == .linux ? choices.renderPercent ?? 100 : 100
        metalfxSpatial = !choices.compatibility && choices.metalfxSpatial
        lowLatency = !choices.compatibility && choices.lowLatency
        emulateModes = choices.emulateModes
        gameMode = choices.gameMode ?? true
    }
}

/// The controls offered to this player, with the votes for those controls alone.
struct CommunityProfile: Equatable {
    let options: RatingOptions
    let rating: Double
    let count: Int
}

struct CommunityReviews {
    let chip: String
    let load: RatingList.Load

    fileprivate struct Votes {
        let options: RatingOptions
        let firstSeen: Int
        var total = 0
        var count = 0
        var affinity = 0
        var average: Double { Double(total) / Double(count) }

        // Reviews arrive newest first. Keep that order for otherwise identical scores.
        var rank: (Double, Int, Int, Int) { (average, affinity, count, -firstSeen) }

        mutating func add(_ rating: Int, sameChip: Bool, sameRuntime: Bool) {
            total += rating
            count += 1
            affinity = max(affinity, (sameChip ? 2 : 0) + (sameRuntime ? 1 : 0))
        }
    }

    /// Recheck exclusions after all asynchronous reads, including the installation.
    fileprivate struct Ranking {
        let groups: [LaunchProfileKey: Votes]

        func best(excluding failed: Set<LaunchProfileKey>) -> CommunityProfile? {
            // Three stars is the first rating described as playable.
            let eligible = groups.lazy.filter { !failed.contains($0.key) }
            guard let best = eligible.max(by: { $0.value.rank < $1.value.rank })?.value,
                  best.average >= 3 else { return nil }
            return CommunityProfile(options: best.options, rating: best.average, count: best.count)
        }
    }

    /// Finish all pages before ranking. A poor review on a later page must count as well.
    @MainActor
    fileprivate func ranking(for game: RatedGame, after played: GamePlayed, on current: LaunchSettings) async throws -> Ranking {
        var groups: [LaunchProfileKey: Votes] = [:]
        var cursors = Set<String>()
        var cursor: String?
        repeat {
            try Task.checkCancellation()
            let page = try await load(game, cursor)
            try Task.checkCancellation()
            for review in page.reviews {
                let config = review.configuration
                guard (1...5).contains(review.rating), let options = config.launchOptions,
                      options.customArguments == nil || options.customArguments == played.customArguments,
                      options.supportedOptions(on: current) != nil,
                      let controls = options.profileControls, let key = LaunchProfileKey(controls) else { continue }
                let index = groups.count
                groups[key, default: Votes(options: options, firstSeen: index)].add(
                    review.rating, sameChip: config.chip == chip,
                    sameRuntime: played.voile != nil && config.voileVersion == played.voile)
            }
            cursor = page.next
            if let cursor, !cursors.insert(cursor).inserted { throw CompatibilityAPI.Failure.refused }
        } while cursor != nil

        return Ranking(groups: groups)
    }
}

/// Compare effective settings before formatting any labels. Rechecking an offer
/// must not depend on localized text or the player's private command line.
struct LaunchRecommendation: Equatable {
    struct Preview: Equatable {
        let key: LaunchProfileKey
        let engine: LaunchEngine
        let translator: LaunchTranslator
        let renderer: GraphicsRenderer
        let frameCap: UInt32?

        init?(_ controls: LaunchChoices, on settings: LaunchSettings) {
            guard let key = LaunchProfileKey(controls), let graphics = controls.graphics,
                  let offer = settings.engines.first(where: { $0.engine == controls.engine }),
                  offer.graphics.contains(where: { $0.graphics == graphics }) else { return nil }
            self.key = key
            engine = offer.engine
            translator = offer.translator
            renderer = controls.compatibility ? .compatibility : .backend(graphics)
            frameCap = controls.frameCap
        }
    }

    let current: Preview
    let proposed: Preview
    let community: CommunityProfile?

    private let target: LaunchChoices

    init?(current settings: LaunchSettings, community: CommunityProfile? = nil) {
        guard let current = Preview(settings.profileControls, on: settings) else { return nil }
        if let community {
            guard let supported = community.options.supportedOptions(on: settings),
                  var controls = community.options.profileControls else { return nil }
            if !supported.contains(.rayTracing) { controls.rayTracing = nil }
            controls.frameCap = supported.contains(.frameCap) ? settings.frameCap : nil
            target = controls
        } else {
            guard let controls = settings.recommended, !controls.compatibility,
                  let offer = settings.engines.first(where: { $0.engine == settings.defaultEngine }),
                  controls.engine == offer.engine, controls.graphics == offer.defaultGraphics,
                  settings.compatibility || settings.engine != offer.engine || settings.graphics != offer.defaultGraphics
            else { return nil }
            target = controls
        }
        guard let proposed = Preview(target, on: settings), proposed.key != current.key else { return nil }
        self.current = current
        self.proposed = proposed
        self.community = community
    }

    /// Use the latest local preferences, even when they changed while the sheet was open.
    fileprivate func choices(on settings: LaunchSettings) -> LaunchChoices? {
        guard Self(current: settings, community: community) == self else { return nil }
        var choices = settings.choices
        if community != nil {
            var controls = target
            controls.arguments = choices.arguments
            controls.performanceHud = choices.performanceHud
            controls.scrollPercent = choices.scrollPercent
            controls.frameCap = choices.frameCap
            controls.dlssOnMetalfx = choices.dlssOnMetalfx
            controls.variables = choices.variables
            controls.dllOverrides = choices.dllOverrides
            return controls
        }
        choices.engine = nil
        choices.graphics = nil
        choices.compatibility = false
        return choices
    }
}

enum LaunchRecovery {
    case profile(LaunchProfilePrompt)
    case report
}

struct LaunchProfilePrompt: Identifiable {
    let id: String
    let recommendation: LaunchRecommendation
    let apply: @MainActor () async throws -> Bool
}

/// One player's launch history and recovery policy for a single game.
/// Local programs have no community review source.
@MainActor
struct LaunchProfiles {
    private let defaults: UserDefaults
    private let game: RatedGame
    private let historyKey: String
    private let community: CommunityReviews?

    init(defaults: UserDefaults, game: RatedGame, player: String, community: CommunityReviews? = nil) {
        self.defaults = defaults
        self.game = game
        self.historyKey = game.key + ".failed-profiles." + player
        self.community = community
    }

    // Unreadable history must never turn a failed profile back into a suggestion.
    private var failures: Set<LaunchProfileKey>? {
        guard let data = defaults.data(forKey: historyKey) else { return [] }
        return try? JSONDecoder().decode(Set<LaunchProfileKey>.self, from: data)
    }

    func record(_ choices: LaunchChoices) {
        guard let profile = LaunchProfileKey(choices), var saved = failures,
              saved.insert(profile).inserted, let data = try? JSONEncoder().encode(saved) else { return }
        defaults.set(data, forKey: historyKey)
    }

    func excludes(_ profile: LaunchProfileKey) -> Bool {
        failures?.contains(profile) ?? true
    }

    /// The caller binds the installation to the account, build and session that ran.
    /// A stale or cancelled request never opens either the comparison or SOS.
    func recovery(after played: GamePlayed, session: String, installation: RatingInstallation) async -> LaunchRecovery? {
        let failed = played.launchOptions
        guard let current = try? await installation.load(), !Task.isCancelled,
              let active = LaunchProfileKey(current.profileControls), active == LaunchProfileKey(failed) else { return nil }
        record(failed)
        var candidate = LaunchRecommendation(current: current)
        if let builtIn = candidate, excludes(builtIn.proposed.key) { candidate = nil }
        if candidate == nil, let community {
            let ranking = try? await community.ranking(for: game, after: played, on: current)
            guard !Task.isCancelled, let latest = try? await installation.load(), latest == current else { return nil }
            if var excluded = failures {
                excluded.insert(active)
                let best = ranking?.best(excluding: excluded)
                candidate = best.flatMap { LaunchRecommendation(current: latest, community: $0) }
            }
        }
        guard !Task.isCancelled else { return nil }
        guard let candidate, !excludes(candidate.proposed.key) else { return community == nil ? nil : .report }
        return .profile(LaunchProfilePrompt(id: session, recommendation: candidate) {
            guard let latest = try await installation.load(), let choices = candidate.choices(on: latest),
                  !excludes(candidate.proposed.key), let saved = try await installation.save(choices) else { return false }
            return LaunchProfileKey(saved.profileControls) == candidate.proposed.key
        })
    }
}
