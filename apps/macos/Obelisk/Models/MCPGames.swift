import AppKit
import Foundation
import Observation

@MainActor
extension AppModel {
    /// Resource node and actions of the game subtree for one validated target.
    func mcpGame(_ target: MCPTarget) async throws -> MCPNode {
        let account = try mcpAccount(target)
        switch account {
        case let steam as SteamModel:
            return try await mcpGame(target, model: steam)
        case let epic as EpicModel:
            return try await mcpGame(target, model: epic)
        case let gog as GogModel:
            return try await mcpGame(target, model: gog)
        case let xbox as XboxModel:
            return try await mcpGame(target, model: xbox)
        default:
            throw MCPFailure.unavailable("Account does not belong to a supported storefront")
        }
    }

    private func mcpGame<Model: LibraryStorefront>(_ target: MCPTarget, model: Model) async throws -> MCPNode {
        switch target.area {
        case .library:
            return try mcpLibraryNode(model, target: target)
        case .game:
            return try await mcpGameNode(model, target: target)
        case .builds:
            return try await mcpBuildsNode(model, target: target)
        case .installations:
            return try mcpInstallationsNode(model, target: target)
        case .installation:
            return try mcpInstallationNode(model, target: target)
        case .launchSettings:
            return try await mcpLaunchSettingsNode(model, target: target)
        case .cloud:
            return try await mcpCloudNode(model, target: target)
        case .save:
            return try await mcpSaveNode(model, target: target)
        case .compatibility:
            return try await mcpCompatibilityNode(model, target: target)
        default:
            throw MCPFailure.notFound("Target \(target.uri) is outside the game subtree")
        }
    }

    // MARK: Game lookup

    func mcpGameIdentity<Model: LibraryStorefront>(_ target: MCPTarget, model: Model) throws
        -> (raw: String, id: Model.Store.GameID, game: Model.Game?, name: String) {
        guard target.ids.count >= 3 else { throw MCPFailure.invalid("Game target is missing an identity") }
        let raw = target.ids[2]
        guard let id = Model.Store.game(raw), Model.Store.name(id) == raw else {
            throw MCPFailure.notFound("Unknown \(Model.Store.storefront.siteName) game \(raw)")
        }
        let game = model.library.game(id)
        let installedName = (model.installations.receipts + model.installations.incompleteReceipts)
            .first { $0.gameID == id }?.name
        guard game != nil || installedName != nil else {
            throw MCPFailure.notFound("Game \(raw) is not in this account's library")
        }
        let name = game?.title ?? installedName ?? raw
        return (raw, id, game, name)
    }

    private func mcpReceipt<Model: LibraryStorefront>(_ target: MCPTarget, game raw: String,
                                                      id: Model.Store.GameID, model: Model) throws
        -> (receipt: InstallationReceipt<Model.Store.GameID>, incomplete: Bool) {
        guard target.ids.count >= 4 else { throw MCPFailure.invalid("Installation target is missing a receipt") }
        let receiptID = target.ids[3]
        if let receipt = model.installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id }) {
            return (receipt, false)
        }
        if let receipt = model.installations.incompleteReceipts.first(where: { $0.id == receiptID && $0.gameID == id }) {
            return (receipt, true)
        }
        throw MCPFailure.notFound("Installation \(receiptID) of game \(raw) is no longer recorded")
    }

    // MARK: Library

    private func mcpLibraryNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) throws -> MCPNode {
        guard model.showsLibrary else {
            throw MCPFailure.unavailable("This account is not signed in and shows no library")
        }
        let query = try MCPListQuery(target.query, allowed: ["filter", "sort"])
        let filter: StorefrontLibraryFilter
        if let raw = target.query["filter"] {
            guard let parsed = StorefrontLibraryFilter(rawValue: raw) else {
                throw MCPFailure.invalid("filter must be one of \(StorefrontLibraryFilter.allCases.map(\.rawValue).joined(separator: ", "))")
            }
            filter = parsed
        } else {
            filter = .all
        }
        let sort: StorefrontLibrarySort
        if let raw = target.query["sort"] {
            guard let parsed = StorefrontLibrarySort(rawValue: raw) else {
                throw MCPFailure.invalid("sort must be one of \(StorefrontLibrarySort.allCases.map(\.rawValue).joined(separator: ", "))")
            }
            sort = parsed
        } else {
            sort = .lastPlayed
        }
        let games = model.library.games(by: sort, filter: filter, matching: query.text ?? "")
        let page = query.slice(games)
        var data: MCPObject = [
            "store": Model.Store.storefront.siteName,
            "account": target.ids[1],
            "games": page.map { game in
                var item = mcpLibraryGameSummary(game, model: model, raw: Model.Store.name(game.id))
                item["uri"] = target.child(.game, Model.Store.name(game.id))
                return item
            },
            "filter": filter.rawValue,
            "sort": sort.rawValue,
            "isLoading": model.isLoadingGames,
            "isRestoring": model.isRestoring,
            "isCached": model.library.isCached,
        ]
        data.merge(query.metadata(total: games.count)) { _, new in new }
        if let text = query.text { data["query"] = text }
        if query.text == nil, filter == .all, let featured = model.library.featured {
            var item = mcpLibraryGameSummary(featured, model: model, raw: Model.Store.name(featured.id))
            item["uri"] = target.child(.game, Model.Store.name(featured.id))
            data["featured"] = item as MCPObject
        }
        var flags: MCPObject = [
            "canRefresh": !model.isLoadingGames,
            "metadataPending": model.library.pendingMetadata != nil,
            "metadataMissing": model.library.missingMetadata != nil,
        ]
        if let pending = model.library.pendingMetadata { flags["pendingMetadata"] = pending }
        if let missing = model.library.missingMetadata { flags["missingMetadata"] = missing }
        data["availability"] = flags
        let actions = [
            MCPAction("refresh", "Reload the account's library from the storefront") { _ in
                model.refresh()
                return ["status": "requested", "store": Model.Store.storefront.siteName, "account": target.ids[1]]
            }
        ]
        return MCPNode(data, actions: actions)
    }

    private func mcpLibraryGameSummary<Model: LibraryStorefront>(_ game: Model.Game, model: Model,
                                                                 raw: String) -> MCPObject {
        var data = mcpGameBase(game, model: model, raw: raw)
        let receipts = model.installations.receipts.filter { $0.gameID == game.id }
        data["installed"] = !receipts.isEmpty
        data["installationCount"] = receipts.count
        data["sizeBytes"] = MCPJSON.size(receipts.reduce(UInt64(0)) { $0 + $1.totalBytes })
        if model.installations.incompleteReceipts.contains(where: { $0.gameID == game.id }) {
            data["incomplete"] = true
        }
        if model.installations.accountSession?.game == game.id, model.gameSessions.active?.running == true {
            data["running"] = true
        }
        return data
    }

    private func mcpGameBase<Model: LibraryStorefront>(_ game: Model.Game, model: Model, raw: String) -> MCPObject {
        var data: MCPObject = [
            "id": raw,
            "title": game.title,
            "store": Model.Store.storefront.siteName,
        ]
        if let storeGameID = Model.Store.storeGameID(game.id) { data["storeGameId"] = storeGameID }
        if let playtime = model.library.playtime(of: game) {
            data["playtimeSeconds"] = Int64(playtime.components.seconds)
        }
        if let lastPlayed = model.library.lastPlayed(of: game) { data["lastPlayedAt"] = MCPJSON.epoch(lastPlayed) }
        if let added = model.library.value(of: game, for: .dateAdded) { data["addedAt"] = Int64(added.rounded()) }
        if let share = model.library.value(of: game, for: .achievements) { data["achievementsShare"] = share }
        if let note = gameNote(storefront: Model.Store.storefront, id: Model.Store.name(game.id),
                               language: L10n.languageCode) {
            data["note"] = note
        }
        return data
    }

    // MARK: Game

    private func mcpGameNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) async throws -> MCPNode {
        let identity = try mcpGameIdentity(target, model: model)
        let game = identity.game
        let id = identity.id
        let raw = identity.raw
        var data: MCPObject = [
            "store": Model.Store.storefront.siteName,
            "account": target.ids[1],
            "game": raw,
            "id": raw,
            "title": identity.name,
            "uri": target.uri,
            "builds": target.child(.builds),
            "installations": target.child(.installations),
            "cloud": target.child(.cloud),
            "compatibility": target.child(.compatibility),
        ]
        let receipts = model.installations.receipts.filter { $0.gameID == id }
        data["installed"] = !receipts.isEmpty
        data["sizeBytes"] = MCPJSON.size(receipts.reduce(UInt64(0)) { $0 + $1.totalBytes })
        data["platformsInstalled"] = Set(receipts.map { MCPGameConvert.platformName($0.platform) }).sorted()
        if let game {
            data.merge(mcpGameBase(game, model: model, raw: raw)) { _, new in new }
            let offer = model.libraryOffer(of: game)
            data["offerAvailable"] = offer != nil
            data.merge(await mcpGameDetails(game, model: model)) { _, new in new }
            if let achievements = await mcpAchievements(model: model, game: game, fresh: false) {
                data["achievements"] = achievements
            }
        }
        guard model.library.game(id) != nil
                || model.installations.receipts.contains(where: { $0.gameID == id })
                || model.installations.incompleteReceipts.contains(where: { $0.gameID == id }) else {
            throw MCPFailure.notFound("Game \(raw) is no longer in this account's library")
        }
        data.merge(mcpGameState(model, id: id, raw: raw)) { _, new in new }
        if let session = model.installations.accountSession, session.game == id,
           let active = model.gameSessions.active {
            data["session"] = mcpSession(active, account: target.ids[1])
        }
        let availability = mcpGameAvailability(model, id: id, raw: raw)
        data["availability"] = availability
        var actions: [MCPAction] = []
        if let game {
            actions.append(contentsOf: mcpInstallActions(model, game: game, id: id, raw: raw))
            actions.append(contentsOf: mcpUpdateActions(model, game: game, id: id, raw: raw))
        }
        if let launch = mcpLaunchAction(model, game: game, id: id, raw: raw) { actions.append(launch) }
        if let cancel = mcpCancelAction(model, id: id, raw: raw) { actions.append(cancel) }
        actions.append(contentsOf: mcpSessionActions(model, id: id, raw: raw))
        if let game {
            actions.append(MCPAction(
                "achievements", "Reload this game's achievements",
                properties: ["fresh": MCPSchema.boolean]
            ) { arguments in
                let args = MCPArguments(arguments)
                try args.rejectUnknown(["fresh"])
                let fresh = try args.bool("fresh") ?? true
                guard let payload = await self.mcpAchievements(model: model, game: game, fresh: fresh) else {
                    throw MCPFailure.unavailable("Achievements are unavailable while this account is signed out")
                }
                if payload["status"] as? String == "unavailable" {
                    throw MCPFailure.unavailable((payload["error"] as? String) ?? "Achievements are unavailable")
                }
                return ["status": "ok", "game": raw, "achievements": payload]
            })
        }
        actions.append(MCPAction("refresh", "Reload the game's library entry, details and Cloud indicator") { _ in
            MCPGameReadCache.invalidate(model, raw: raw)
            model.refresh()
            if Model.Store.syncsCloud { model.cloud.refreshIndicators(for: [id]) }
            return ["status": "requested", "game": raw]
        })
        return MCPNode(data, actions: actions)
    }

    private func mcpGameState<Model: LibraryStorefront>(_ model: Model, id: Model.Store.GameID,
                                                        raw: String) -> MCPObject {
        let installations = model.installations
        var data: MCPObject = [:]
        if let transfer = installations.transfer(for: id) {
            data["transfer"] = mcpTransfer(transfer)
        }
        data["transferring"] = installations.activeTransferGame == id
        data["launching"] = installations.isLaunching && installations.launchGame == id
        data["verifyingBeforeLaunch"] = installations.isLaunching && installations.isVerifyingBeforeLaunch
            && installations.launchGame == id
        data["uninstalling"] = installations.uninstallGame == id
        data["queued"] = installations.queuedGames.contains(id)
        if installations.queuedGames.contains(id) {
            var queued: MCPObject = [:]
            if let build = installations.queuedBuilds[id] { queued["platform"] = MCPGameConvert.platformName(build) }
            if let version = installations.queuedVersions[id] { queued["version"] = MCPGameConvert.version(version) }
            data["queue"] = queued
        }
        if installations.resumableGame == id {
            var resumable: MCPObject = [:]
            if let build = installations.resumableBuild { resumable["platform"] = MCPGameConvert.platformName(build) }
            if let version = installations.resumableVersion { resumable["version"] = MCPGameConvert.version(version) }
            data["resumable"] = resumable
        }
        let incomplete = installations.incompleteReceipts.filter { $0.gameID == id }
        if !incomplete.isEmpty {
            data["incompleteReceipts"] = incomplete.map(\.id)
        }
        if let sync = model.cloud.sync, sync.game == id {
            data["cloudSync"] = mcpCloudSync(sync, raw: raw)
        }
        data["synchronizing"] = model.cloud.isSynchronizing(for: id)
        data["canCancelCloudSync"] = model.cloud.canCancelSynchronization(for: id)
        data["sessionRecovering"] = model.gameSessions.isRecovering
        if let error = model.gameSessions.recoveryError { data["sessionRecoveryError"] = error }
        if let active = model.gameSessions.active {
            let own = model.installations.accountSession
            if own?.game != id {
                data["otherGameRunning"] = true
            } else if active.phase == .finalizing || active.phase == .finished {
                data["closing"] = true
            }
        }
        if let active = model.installations.accountSession, active.game == id, active.running {
            data["running"] = true
        }
        if let stage = model.gameSessions.quitStage,
           let active = model.gameSessions.active, active.game == id {
            data["quitStage"] = mcpQuitStage(stage)
        }
        return data
    }

    private func mcpGameAvailability<Model: LibraryStorefront>(_ model: Model, id: Model.Store.GameID,
                                                               raw: String) -> MCPObject {
        let installations = model.installations
        let receipts = installations.receipts.filter { $0.gameID == id }
        let incomplete = installations.incompleteReceipts.filter { $0.gameID == id }
        let offer = model.library.game(id).flatMap { model.libraryOffer(of: $0) } != nil
        let session = installations.accountSession
        let running = session?.game == id && model.gameSessions.active?.running == true
        return [
            "connected": installations.isConnected,
            "canModify": installations.canModify(id),
            "canLaunch": installations.isConnected && !receipts.isEmpty && installations.canLaunch(id) && !running,
            "canInstall": installations.isConnected && offer && installations.canModify(id),
            "canUninstall": installations.isConnected && !receipts.isEmpty && installations.gate.uninstall.allows(id),
            "canUpdate": installations.isConnected && installations.canModify(id)
                && receipts.contains(where: \.updateAvailable),
            "canResume": installations.isConnected && offer && installations.canModify(id)
                && (installations.resumableGame == id || !incomplete.isEmpty),
            "canSyncCloud": installations.canMaintainCloud(id),
            "canCancel": mcpCanCancel(model, id: id),
            "isInstalled": !receipts.isEmpty,
            "isIncomplete": !incomplete.isEmpty,
            "isRunning": running,
            "isQueued": installations.queuedGames.contains(id),
            "isTransferring": installations.activeTransferGame == id,
            "isLaunching": installations.isLaunching && installations.launchGame == id,
            "isUninstalling": installations.uninstallGame == id,
        ]
    }

    private func mcpCanCancel<Model: LibraryStorefront>(_ model: Model, id: Model.Store.GameID) -> Bool {
        let installations = model.installations
        return model.cloud.canCancelSynchronization(for: id)
            || installations.activeTransferGame == id
            || (installations.isLaunching && installations.launchGame == id)
            || installations.queuedGames.contains(id)
    }

    private func mcpQuitStage(_ stage: GameQuitStage) -> String {
        switch stage {
        case .quit: "quit"
        case .closing: "closing"
        case .forceQuit: "forceQuit"
        }
    }

    // MARK: Game details

    private func mcpGameDetails<Model: LibraryStorefront>(_ game: Model.Game, model: Model) async -> MCPObject {
        var data: MCPObject = [:]
        if let steamGame = game as? SteamGame, let steam = model as? SteamModel, steam.isConnected {
            let raw = Model.Store.name(game.id)
            if let cached = MCPGameReadCache.steam(model, raw: raw) {
                return cached
            }
            data["appId"] = String(steamGame.appId)
            data["iconHash"] = steamGame.iconHash
            if let details = try? await steam.gameDetails(for: steamGame) {
                var build: MCPObject = [
                    "bothBuilds": details.bothBuilds,
                    "windowsBytes": MCPJSON.size(details.windowsBytes),
                    "macosBytes": MCPJSON.size(details.macosBytes),
                ]
                if let platform = details.platform { build["platform"] = MCPGameConvert.platformName(platform) }
                data["platforms"] = mcpSteamPlatforms(details)
                data["details"] = build
            } else {
                data["detailsError"] = "Steam did not answer for this game's builds"
            }
            do {
                data["news"] = try await steam.gameNews(for: steamGame).map { item in
                    [
                        "id": item.id,
                        "title": item.title,
                        "url": item.url,
                        "excerpt": item.excerpt,
                        "date": MCPJSON.epoch(item.date),
                        "source": item.source,
                    ] as MCPObject
                }
            } catch {
                data["newsError"] = SteamModel.message(error)
            }
            MCPGameReadCache.storeSteam(model, raw: raw, value: data)
        } else if let epic = game as? EpicGame {
            data["appName"] = epic.appName
            data["namespace"] = epic.namespace
            data["catalogItemId"] = epic.catalogItemId
            data["description"] = epic.description
            data["developer"] = epic.developer
            if let image = epic.imageUrl { data["imageUrl"] = image }
            if let header = epic.headerImageUrl { data["headerImageUrl"] = header }
            if let added = epic.addedAt { data["addedAt"] = MCPJSON.epoch(added) }
            data["platforms"] = MCPGameConvert.platforms(macos: epic.macos, windows: epic.windows)
        } else if let gog = game as? GogGame {
            data["productId"] = gog.productId
            data["description"] = gog.summary
            data["developers"] = gog.developers
            data["publishers"] = gog.publishers
            data["genres"] = gog.genres
            data["languages"] = gog.languages
            if let rating = gog.rating { data["rating"] = Int(rating) }
            if let released = gog.releaseDate { data["releaseDate"] = MCPJSON.epoch(released) }
            if let image = gog.imageUrl { data["imageUrl"] = image }
            if let header = gog.headerImageUrl { data["headerImageUrl"] = header }
            if let added = gog.addedAt { data["addedAt"] = MCPJSON.epoch(added) }
            data["platforms"] = MCPGameConvert.platforms(macos: gog.macos, windows: gog.windows)
        } else if let xbox = game as? XboxGame {
            data["productId"] = xbox.productId
            data["description"] = xbox.summary
            data["developers"] = xbox.developers
            data["publishers"] = xbox.publishers
            data["genres"] = xbox.genres
            data["subscription"] = xbox.subscription
            if let released = xbox.releaseDate { data["releaseDate"] = MCPJSON.epoch(released) }
            if let size = xbox.installationBytes { data["installationBytes"] = MCPJSON.size(size) }
            if let added = xbox.addedAt { data["addedAt"] = MCPJSON.epoch(added) }
            if let image = xbox.imageUrl { data["imageUrl"] = image }
            if let header = xbox.headerImageUrl { data["headerImageUrl"] = header }
            data["platforms"] = ["windows"]
        }
        return data
    }

    private func mcpSteamPlatforms(_ details: SteamGameDetails) -> [String] {
        if details.bothBuilds { return ["mac", "windows"] }
        if let platform = details.platform { return [MCPGameConvert.platformName(platform)] }
        return []
    }

    private func mcpAchievements<Model: LibraryStorefront>(model: Model, game: Model.Game,
                                                           fresh: Bool) async -> MCPObject? {
        let raw = Model.Store.name(game.id)
        if !fresh, let cached = MCPGameReadCache.achievements(model, raw: raw) {
            return cached
        }
        let tracker = GameAchievementsModel(storeID: Model.Store.storefront.section.rawValue,
                                            describe: { Model.Store.describe($0) })
        if let steam = model as? SteamModel, let steamGame = game as? SteamGame {
            steam.loadAchievements(appId: steamGame.appId, into: tracker, fresh: fresh)
        } else if let epic = model as? EpicModel, let epicGame = game as? EpicGame {
            epic.loadAchievements(of: epicGame.id, into: tracker)
        } else if let gog = model as? GogModel, let gogGame = game as? GogGame {
            gog.loadAchievements(of: gogGame.id, into: tracker)
        } else if let xbox = model as? XboxModel, let xboxGame = game as? XboxGame {
            xbox.loadAchievements(of: xboxGame.id, into: tracker)
        } else {
            return nil
        }
        while tracker.isLoading {
            await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
                withObservationTracking {
                    _ = tracker.isLoading
                } onChange: {
                    Task { @MainActor in continuation.resume() }
                }
            }
        }
        if let error = tracker.error {
            let payload: MCPObject = ["status": "unavailable", "error": error]
            MCPGameReadCache.storeAchievements(model, raw: raw, value: payload)
            return payload
        }
        guard let items = tracker.items else { return nil }
        let unlocked = items.count(where: \.unlocked)
        var data: MCPObject = [
            "status": "available",
            "unlocked": unlocked,
            "total": items.count,
            "items": items.map { item -> MCPObject in
                var entry: MCPObject = [
                    "id": item.id,
                    "name": item.name,
                    "description": item.description,
                    "iconUrl": item.iconUrl,
                    "hidden": item.hidden,
                    "unlocked": item.unlocked,
                ]
                if let date = item.unlockDate { entry["unlockedAt"] = MCPJSON.epoch(date) }
                return entry
            },
        ]
        if !items.isEmpty { data["fraction"] = Double(unlocked) / Double(items.count) }
        MCPGameReadCache.storeAchievements(model, raw: raw, value: data)
        return data
    }

    // MARK: Builds

    private func mcpBuildsNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) async throws -> MCPNode {
        let identity = try mcpGameIdentity(target, model: model)
        guard let game = identity.game else {
            throw MCPFailure.unavailable("Game \(identity.raw) is not in the loaded library")
        }
        let query = try MCPListQuery(target.query, allowed: ["platform"])
        let platformFilter: GamePlatform?
        if let raw = target.query["platform"] {
            guard let parsed = MCPGameConvert.platform(named: raw) else {
                throw MCPFailure.invalid("platform must be \"mac\" or \"windows\"")
            }
            platformFilter = parsed
        } else {
            platformFilter = nil
        }
        let platforms: [GamePlatform] = [.mac, .windows].filter { platformFilter == nil || $0 == platformFilter }
        var builds: [MCPObject] = []
        let installed = model.installations.receipts.filter { $0.gameID == identity.id }
        if Model.Store.offersVersions {
            guard model.installations.isConnected else {
                throw MCPFailure.unavailable("Sign in to the storefront to look up this game's builds and versions")
            }
            let shipped = mcpShippedPlatforms(game)
            for platform in platforms {
                if game is GogGame, !shipped.contains(platform) { continue }
                let versions: [OfferedVersion]
                do {
                    versions = try await model.versions(of: game, platform: platform)
                } catch {
                    throw MCPFailure.unavailable(Model.Store.describe(error))
                }
                for offered in versions {
                    let receipts = installed.filter { $0.platform == platform && $0.version == offered.version }
                        .map(\.id)
                    builds.append(MCPGameConvert.offeredVersion(offered, platform: platform, receipts: receipts))
                }
            }
        } else {
            let shipped = mcpShippedPlatforms(game)
            for platform in platforms where shipped.contains(platform) {
                let current = GameVersion()
                let receipts = installed.filter { $0.platform == platform && $0.version == current }.map(\.id)
                var entry: MCPObject = [
                    "platform": MCPGameConvert.platformName(platform),
                    "version": MCPGameConvert.version(current),
                    "buildName": "",
                    "installed": !receipts.isEmpty,
                    "receipts": receipts,
                ]
                if let xbox = game as? XboxGame, platform == .windows, let size = xbox.installationBytes {
                    entry["sizeBytes"] = MCPJSON.size(size)
                }
                builds.append(entry)
            }
        }
        let filtered = builds.filter { item in
            guard query.text != nil else { return true }
            return [item["platform"] as? String, item["buildName"] as? String,
                    item["buildId"] as? String, item["description"] as? String,
                    (item["version"] as? MCPObject)?["branch"] as? String,
                    ((item["version"] as? MCPObject)?["build"] as? MCPObject)?["name"] as? String,
                    ((item["version"] as? MCPObject)?["build"] as? MCPObject)?["id"] as? String]
                .compactMap { $0 }
                .contains { query.matches($0) }
        }
        let page = query.slice(filtered)
        var data: MCPObject = [
            "store": Model.Store.storefront.siteName,
            "account": target.ids[1],
            "game": identity.raw,
            "title": identity.name,
            "uri": target.uri,
            "gameUri": MCPTarget.uri(.game, Array(target.ids.prefix(3))),
            "builds": page,
            "versionsOffered": Model.Store.offersVersions,
            "platforms": platforms.map { MCPGameConvert.platformName($0) },
        ]
        data.merge(query.metadata(total: filtered.count)) { _, new in new }
        if let platformFilter { data["platformFilter"] = MCPGameConvert.platformName(platformFilter) }
        if let text = query.text { data["query"] = text }
        var actions: [MCPAction] = []
        let offerAvailable = model.libraryOffer(of: game) != nil
        if model.installations.isConnected, offerAvailable, model.installations.canModify(identity.id) {
            actions.append(MCPAction(
                "install", "Download an offered version of the game's chosen build",
                properties: [
                    "platform": MCPSchema.platform,
                    "version": MCPSchema.version,
                ],
                required: ["platform", "version"]
            ) { arguments in
                let args = MCPArguments(arguments)
                try args.rejectUnknown(["platform", "version"])
                let platform = try MCPGameConvert.platform(arguments["platform"])
                let version = try MCPGameConvert.version(arguments["version"])
                let currentName = identity.name
                guard model.installations.isConnected else {
                    throw MCPFailure.unavailable("This account is not signed in")
                }
                let currentGame = model.library.game(identity.id) ?? game
                guard let offer = model.libraryOffer(of: currentGame) else {
                    throw MCPFailure.unavailable("The storefront offers no build of \(currentName) to install")
                }
                guard model.installations.canModify(identity.id) else {
                    throw MCPFailure.unavailable("Another operation holds \(currentName) on this storefront")
                }
                guard model.installations.canInstall(identity.id, build: platform, version: version) else {
                    throw MCPFailure.unavailable("\(currentName) already has this version installed for this build")
                }
                model.installations.install(offer, of: identity.id, build: platform, version: version)
                return [
                    "status": "requested",
                    "game": identity.raw,
                    "platform": MCPGameConvert.platformName(platform),
                    "version": MCPGameConvert.version(version),
                ]
            })
        }
        return MCPNode(data, actions: actions)
    }

    private func mcpShippedPlatforms(_ game: Any) -> Set<GamePlatform> {
        var platforms: Set<GamePlatform> = []
        if let epic = game as? EpicGame {
            if epic.macos { platforms.insert(.mac) }
            if epic.windows { platforms.insert(.windows) }
        } else if let gog = game as? GogGame {
            if gog.macos { platforms.insert(.mac) }
            if gog.windows { platforms.insert(.windows) }
        } else if game is XboxGame {
            platforms.insert(.windows)
        }
        return platforms
    }

    // MARK: Installations

    private func mcpInstallationsNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) throws -> MCPNode {
        let identity = try mcpGameIdentity(target, model: model)
        let query = try MCPListQuery(target.query, allowed: ["platform"])
        let platformFilter: GamePlatform?
        if let raw = target.query["platform"] {
            guard let parsed = MCPGameConvert.platform(named: raw) else {
                throw MCPFailure.invalid("platform must be \"mac\" or \"windows\"")
            }
            platformFilter = parsed
        } else {
            platformFilter = nil
        }
        let receipts = model.installations.receipts.filter { receipt in
            receipt.gameID == identity.id && (platformFilter == nil || receipt.platform == platformFilter)
                && (query.text == nil || query.matches(receipt.name) || query.matches(receipt.directory)
                    || query.matches(receipt.id) || query.matches(receipt.version.title))
        }
        let incomplete = model.installations.incompleteReceipts.filter { receipt in
            receipt.gameID == identity.id && (platformFilter == nil || receipt.platform == platformFilter)
                && (query.text == nil || query.matches(receipt.name) || query.matches(receipt.directory)
                    || query.matches(receipt.id) || query.matches(receipt.version.title))
        }
        let page = query.slice(receipts)
        func summary(_ receipt: InstallationReceipt<Model.Store.GameID>, incomplete flag: Bool) -> MCPObject {
            var item = mcpReceiptSummary(receipt, game: Model.Store.name(receipt.gameID), target: target,
                                         incomplete: flag)
            item["uri"] = target.child(.installation, receipt.id)
            return item
        }
        var data: MCPObject = [
            "store": Model.Store.storefront.siteName,
            "account": target.ids[1],
            "game": identity.raw,
            "title": identity.name,
            "uri": target.uri,
            "gameUri": MCPTarget.uri(.game, Array(target.ids.prefix(3))),
            "installations": page.map { summary($0, incomplete: false) },
            "incomplete": query.slice(incomplete).map { summary($0, incomplete: true) },
            "connected": model.installations.isConnected,
        ]
        data.merge(query.metadata(total: receipts.count)) { _, new in new }
        if let platformFilter { data["platformFilter"] = MCPGameConvert.platformName(platformFilter) }
        if let text = query.text { data["query"] = text }
        data.merge(mcpInstallationsState(model, id: identity.id)) { _, new in new }
        var actions: [MCPAction] = []
        if let game = identity.game {
            actions.append(contentsOf: mcpInstallActions(model, game: game, id: identity.id, raw: identity.raw))
            actions.append(contentsOf: mcpUpdateActions(model, game: game, id: identity.id, raw: identity.raw))
        }
        if let cancel = mcpCancelAction(model, id: identity.id, raw: identity.raw) { actions.append(cancel) }
        return MCPNode(data, actions: actions)
    }

    private func mcpInstallationsState<Model: LibraryStorefront>(_ model: Model, id: Model.Store.GameID) -> MCPObject {
        let installations = model.installations
        var data: MCPObject = [:]
        if let transfer = installations.transfer(for: id) { data["transfer"] = mcpTransfer(transfer) }
        data["downloading"] = installations.activeTransferGame == id
        data["launching"] = installations.isLaunching && installations.launchGame == id
        data["verifyingBeforeLaunch"] = installations.isLaunching && installations.isVerifyingBeforeLaunch
            && installations.launchGame == id
        data["uninstalling"] = installations.uninstallGame == id
        data["queued"] = installations.queuedGames.contains(id)
        if installations.resumableGame == id {
            var resumable: MCPObject = [:]
            if let build = installations.resumableBuild { resumable["platform"] = MCPGameConvert.platformName(build) }
            if let version = installations.resumableVersion { resumable["version"] = MCPGameConvert.version(version) }
            data["resumable"] = resumable
        }
        let gate: MCPObject = [
            "modify": MCPGameConvert.opening(installations.gate.modify) { Model.Store.name($0) },
            "uninstall": MCPGameConvert.opening(installations.gate.uninstall) { Model.Store.name($0) },
            "launch": MCPGameConvert.opening(installations.gate.launch) { Model.Store.name($0) },
            "maintain": MCPGameConvert.opening(installations.gate.maintain) { Model.Store.name($0) },
        ]
        data["gate"] = gate
        data["availability"] = mcpGameAvailability(model, id: id, raw: Model.Store.name(id))
        return data
    }

    private func mcpReceiptSummary<GameID: Hashable & Sendable>(_ receipt: InstallationReceipt<GameID>,
                                                                 game raw: String, target: MCPTarget,
                                                                 incomplete: Bool) -> MCPObject {
        var data: MCPObject = [
            "id": receipt.id,
            "game": raw,
            "name": receipt.name,
            "directory": receipt.directory,
            "platform": MCPGameConvert.platformName(receipt.platform),
            "totalBytes": MCPJSON.size(receipt.totalBytes),
            "needsVerification": receipt.needsVerification,
            "updateAvailable": receipt.updateAvailable,
            "version": MCPGameConvert.version(receipt.version),
            "installed": !incomplete,
            "incomplete": incomplete,
        ]
        if !incomplete, receipt.platform == .windows {
            data["launchSettings"] = MCPTarget.uri(.launchSettings, Array(target.ids.prefix(3)) + [receipt.id])
        }
        return data
    }

    // MARK: Installation

    private func mcpInstallationNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) throws -> MCPNode {
        let identity = try mcpGameIdentity(target, model: model)
        let resolved = try mcpReceipt(target, game: identity.raw, id: identity.id, model: model)
        let receipt = resolved.receipt
        let incomplete = resolved.incomplete
        let installations = model.installations
        var data = mcpReceiptSummary(receipt, game: identity.raw, target: target, incomplete: incomplete)
        data["uri"] = target.uri
        data["store"] = Model.Store.storefront.siteName
        data["account"] = target.ids[1]
        data["gameUri"] = MCPTarget.uri(.game, Array(target.ids.prefix(3)))
        data["installations"] = MCPTarget.uri(.installations, Array(target.ids.prefix(3)))
        let inFolder = gamesFolder.holds(receipt.directory)
        data["inGamesFolder"] = inFolder
        let complete = !incomplete
        let offer = identity.game.flatMap { model.libraryOffer(of: $0) }
        let canLaunch = complete && installations.isConnected && installations.canLaunch(identity.id)
        let canVerify = complete && installations.isConnected && installations.canModify(identity.id)
        let canUpdate = canVerify && receipt.updateAvailable
        let canUninstall = complete && installations.isConnected && installations.gate.uninstall.allows(identity.id)
        let canDiscard = incomplete && installations.isConnected && installations.gate.uninstall.allows(identity.id)
        let canMove = complete && installations.isConnected && !inFolder && gamesFolder.isConnected
        let canSettings = complete && receipt.platform == .windows && installations.isConnected
        let canResume = incomplete && installations.isConnected && offer != nil
            && installations.canModify(identity.id)
            && installations.canInstall(identity.id, build: receipt.platform, version: receipt.version)
        let availability: MCPObject = [
            "connected": installations.isConnected,
            "canLaunch": canLaunch,
            "canVerify": canVerify,
            "canUpdate": canUpdate,
            "canUninstall": canUninstall,
            "canDiscard": canDiscard,
            "canMove": canMove,
            "canResume": canResume,
            "canSetLaunchSettings": canSettings,
            "canCancel": mcpCanCancel(model, id: identity.id),
        ]
        data["availability"] = availability
        var actions: [MCPAction] = []
        let id = identity.id
        let raw = identity.raw
        let receiptID = receipt.id
        if complete {
            if canLaunch {
                actions.append(MCPAction("launch", "Launch this installed build") { _ in
                    guard installations.isConnected,
                          let current = installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id })
                    else { throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded") }
                    guard installations.canLaunch(id) else {
                        throw MCPFailure.unavailable("This game cannot launch now")
                    }
                    installations.launch(current)
                    return ["status": "requested", "game": raw, "receipt": receiptID]
                })
            }
            if canUpdate {
                actions.append(MCPAction("update", "Update this installation to the storefront's newer build") { _ in
                    guard installations.isConnected,
                          let current = installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id })
                    else { throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded") }
                    guard current.updateAvailable, installations.canModify(id) else {
                        throw MCPFailure.unavailable("This installation cannot update now")
                    }
                    installations.verify(current)
                    return ["status": "requested", "game": raw, "receipt": receiptID]
                })
            }
            if canVerify {
                actions.append(MCPAction("verify", "Verify this installation's files, repairing them in place") { _ in
                    guard installations.isConnected,
                          let current = installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id })
                    else { throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded") }
                    guard installations.canModify(id) else {
                        throw MCPFailure.unavailable("Another operation holds this game")
                    }
                    installations.verify(current)
                    return ["status": "requested", "game": raw, "receipt": receiptID]
                })
            }
            if canUninstall {
                actions.append(MCPAction("uninstall", "Uninstall this installation and remove its files") { _ in
                    guard installations.isConnected,
                          let current = installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id })
                    else { throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded") }
                    guard installations.gate.uninstall.allows(id) else {
                        throw MCPFailure.unavailable("This installation cannot be uninstalled now")
                    }
                    installations.uninstall(current)
                    return ["status": "requested", "game": raw, "receipt": receiptID]
                })
            }
            if canMove {
                actions.append(MCPAction("move", "Move games outside the games folder into it through the download queue") { _ in
                    guard installations.isConnected,
                          let current = installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id })
                    else { throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded") }
                    guard !self.gamesFolder.holds(current.directory) else {
                        throw MCPFailure.unavailable("This installation is already inside the games folder")
                    }
                    guard self.gamesFolder.isConnected else {
                        throw MCPFailure.unavailable("The games folder's disk is not connected")
                    }
                    self.gamesFolder.gather()
                    return [
                        "status": "requested",
                        "game": raw,
                        "receipt": receiptID,
                        "gamesFolder": self.gamesFolder.path,
                    ]
                })
            }
        } else {
            if canDiscard {
                actions.append(MCPAction("discard", "Delete the files of this incomplete download and forget it") { _ in
                    guard installations.isConnected,
                          let current = installations.incompleteReceipts.first(where: { $0.id == receiptID && $0.gameID == id })
                    else { throw MCPFailure.notFound("Incomplete installation \(receiptID) is no longer recorded") }
                    guard installations.gate.uninstall.allows(id) else {
                        throw MCPFailure.unavailable("This download cannot be deleted now")
                    }
                    installations.discard(current)
                    return ["status": "requested", "game": raw, "receipt": receiptID]
                })
            }
            if canResume {
                actions.append(MCPAction("resume", "Resume this interrupted download") { _ in
                    guard installations.isConnected,
                          let current = installations.incompleteReceipts.first(where: { $0.id == receiptID && $0.gameID == id })
                    else { throw MCPFailure.notFound("Incomplete installation \(receiptID) is no longer recorded") }
                    let currentGame = model.library.game(id) ?? identity.game
                    guard let currentGame, let currentOffer = model.libraryOffer(of: currentGame) else {
                        throw MCPFailure.unavailable("The storefront offers no build of this game to resume")
                    }
                    guard installations.canModify(id) else {
                        throw MCPFailure.unavailable("Another operation holds this game")
                    }
                    installations.install(currentOffer, of: id, build: current.platform, version: current.version)
                    return ["status": "requested", "game": raw, "receipt": receiptID]
                })
            }
        }
        if let cancel = mcpCancelAction(model, id: id, raw: raw) { actions.append(cancel) }
        actions.append(MCPAction("reveal", "Show this installation's folder in Finder") { _ in
            guard let current = installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id })
                    ?? installations.incompleteReceipts.first(where: { $0.id == receiptID && $0.gameID == id }) else {
                throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded")
            }
            NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: current.directory)
            return ["status": "requested", "game": raw, "receipt": receiptID, "directory": current.directory]
        })
        return MCPNode(data, actions: actions)
    }

    // MARK: Launch settings

    private func mcpLaunchSettingsNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) async throws -> MCPNode {
        let identity = try mcpGameIdentity(target, model: model)
        let resolved = try mcpReceipt(target, game: identity.raw, id: identity.id, model: model)
        guard !resolved.incomplete else {
            throw MCPFailure.unavailable("An incomplete download has no launch settings")
        }
        let receipt = resolved.receipt
        guard receipt.platform == .windows else {
            throw MCPFailure.unavailable("Mac builds have no launch settings")
        }
        guard model.installations.isConnected else {
            throw MCPFailure.unavailable("This account is not signed in")
        }
        let settings: LaunchSettings
        do {
            guard let loaded = try await model.installations.launchSettings(receipt) else {
                throw MCPFailure.unavailable("Launch settings are unavailable for this installation")
            }
            settings = loaded
        } catch let failure as MCPFailure {
            throw failure
        } catch {
            throw MCPFailure.unavailable(Model.Store.describe(error))
        }
        var data = mcpLaunchSettingsData(settings)
        data["uri"] = target.uri
        data["store"] = Model.Store.storefront.siteName
        data["account"] = target.ids[1]
        data["game"] = identity.raw
        data["receipt"] = receipt.id
        data["gameUri"] = MCPTarget.uri(.game, Array(target.ids.prefix(3)))
        data["installation"] = MCPTarget.uri(.installation, Array(target.ids.prefix(4)))
        let properties: MCPObject = [
            "arguments": MCPSchema.nullable(MCPSchema.string),
            "engine": MCPSchema.enumeration(["rosetta", "linux", "arm64"]),
            "graphics": MCPSchema.enumeration(["d3dMetal", "dxmt"]),
            "rayTracing": MCPSchema.nullable(MCPSchema.boolean),
            "compatibility": MCPSchema.boolean,
            "renderPercent": MCPSchema.nullable(MCPSchema.integer),
            "metalfxSpatial": MCPSchema.boolean,
            "lowLatency": MCPSchema.boolean,
            "emulateModes": MCPSchema.boolean,
            "scrollPercent": MCPSchema.nullable(MCPSchema.integer),
            "performanceHud": MCPSchema.boolean,
            "gameMode": MCPSchema.nullable(MCPSchema.boolean),
            "frameCap": MCPSchema.nullable(MCPSchema.integer),
        ]
        let id = identity.id
        let raw = identity.raw
        let receiptID = receipt.id
        let setAction = MCPAction(
            "set", "Change this installation's launch settings; only named fields change",
            properties: properties
        ) { arguments in
            let args = MCPArguments(arguments)
            try args.rejectUnknown(Set(properties.keys))
            guard !args.values.isEmpty else { throw MCPFailure.invalid("No launch settings were provided") }
            guard model.installations.isConnected else {
                throw MCPFailure.unavailable("This account is not signed in")
            }
            guard let currentReceipt = model.installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id }) else {
                throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded")
            }
            let current: LaunchSettings
            do {
                guard let loaded = try await model.installations.launchSettings(currentReceipt) else {
                    throw MCPFailure.unavailable("Launch settings are unavailable for this installation")
                }
                current = loaded
            } catch let failure as MCPFailure {
                throw failure
            } catch {
                throw MCPFailure.unavailable(Model.Store.describe(error))
            }
            var choices = current.choices
            var explicit: Set<String> = []
            if args.contains("arguments") {
                if args.isNull("arguments") {
                    choices.arguments = nil
                } else if let rawArguments = try args.string("arguments") {
                    let trimmed = rawArguments.trimmingCharacters(in: .whitespacesAndNewlines)
                    choices.arguments = trimmed.isEmpty ? nil : trimmed
                }
                explicit.insert("arguments")
            }
            if args.contains("engine") {
                choices.engine = try MCPGameConvert.engine(arguments["engine"])
                explicit.insert("engine")
            }
            if args.contains("graphics") {
                choices.graphics = try MCPGameConvert.graphics(arguments["graphics"])
                explicit.insert("graphics")
            }
            if let rayTracing = try args.nullableBool("rayTracing") {
                choices.rayTracing = rayTracing
                explicit.insert("rayTracing")
            }
            if args.contains("compatibility") {
                choices.compatibility = try args.bool("compatibility") ?? false
                explicit.insert("compatibility")
            }
            if args.contains("renderPercent") {
                if args.isNull("renderPercent") {
                    choices.renderPercent = nil
                } else {
                    let percent = try args.requiredInt("renderPercent")
                    guard (1...100).contains(percent) else {
                        throw MCPFailure.invalid("renderPercent must be between 1 and 100")
                    }
                    choices.renderPercent = UInt32(percent)
                }
                explicit.insert("renderPercent")
            }
            if let value = try args.bool("metalfxSpatial") {
                choices.metalfxSpatial = value
                explicit.insert("metalfxSpatial")
            }
            if let value = try args.bool("lowLatency") {
                choices.lowLatency = value
                explicit.insert("lowLatency")
            }
            if let value = try args.bool("emulateModes") {
                choices.emulateModes = value
                explicit.insert("emulateModes")
            }
            if args.contains("scrollPercent") {
                if args.isNull("scrollPercent") {
                    choices.scrollPercent = nil
                } else {
                    let percent = try args.requiredInt("scrollPercent")
                    guard (1...1000).contains(percent) else {
                        throw MCPFailure.invalid("scrollPercent must be between 1 and 1000")
                    }
                    choices.scrollPercent = UInt16(percent)
                }
                explicit.insert("scrollPercent")
            }
            if let value = try args.bool("performanceHud") {
                choices.performanceHud = value
                explicit.insert("performanceHud")
            }
            if let gameMode = try args.nullableBool("gameMode") {
                choices.gameMode = gameMode
                explicit.insert("gameMode")
            }
            if args.contains("frameCap") {
                if args.isNull("frameCap") {
                    choices.frameCap = nil
                } else {
                    let cap = try args.requiredInt("frameCap")
                    guard (0...1000).contains(cap) else {
                        throw MCPFailure.invalid("frameCap must be 0 (the display's refresh rate), 1 to 1000, or null")
                    }
                    choices.frameCap = UInt32(cap)
                }
                explicit.insert("frameCap")
            }
            try self.mcpValidateLaunchChoices(choices, explicit: explicit, current: current)
            guard model.installations.isConnected,
                  let savingReceipt = model.installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id })
            else {
                throw MCPFailure.unavailable("This installation is no longer available to save settings")
            }
            let saved: LaunchSettings?
            do {
                saved = try await model.installations.setLaunchSettings(savingReceipt, choices: choices)
            } catch {
                throw MCPFailure.unavailable(Model.Store.describe(error))
            }
            guard let saved else {
                throw MCPFailure.unavailable("Launch settings could not be saved for this installation")
            }
            return [
                "status": "saved",
                "game": raw,
                "receipt": receiptID,
                "settings": self.mcpLaunchSettingsData(saved),
            ]
        }
        let resetAction = MCPAction(
            "reset", "Clear this installation's launch settings back to Obelisk's defaults"
        ) { _ in
            guard model.installations.isConnected else {
                throw MCPFailure.unavailable("This account is not signed in")
            }
            guard let currentReceipt = model.installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id }) else {
                throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded")
            }
            let saved: LaunchSettings?
            do {
                saved = try await model.installations.setLaunchSettings(currentReceipt, choices: LaunchChoices())
            } catch {
                throw MCPFailure.unavailable(Model.Store.describe(error))
            }
            guard let saved else {
                throw MCPFailure.unavailable("Launch settings could not be reset for this installation")
            }
            return [
                "status": "reset",
                "game": raw,
                "receipt": receiptID,
                "settings": self.mcpLaunchSettingsData(saved),
            ]
        }
        return MCPNode(data, actions: [setAction, resetAction])
    }

    private func mcpValidateLaunchChoices(_ choices: LaunchChoices, explicit: Set<String>,
                                          current: LaunchSettings) throws {
        let engine = choices.engine ?? current.engine
        guard let engineOffer = current.engines.first(where: { $0.engine == engine }) else {
            throw MCPFailure.invalid("Engine \(MCPGameConvert.engineName(engine)) is not offered for this game")
        }
        let graphics = choices.graphics ?? current.graphics
        guard let graphicsOffer = engineOffer.graphics.first(where: { $0.graphics == graphics }) else {
            throw MCPFailure.invalid(
                "Graphics backend \(MCPGameConvert.graphicsName(graphics)) is not offered on \(MCPGameConvert.engineName(engine))")
        }
        if choices.compatibility, !engineOffer.compatibility {
            throw MCPFailure.invalid("Compatibility mode is not offered on \(MCPGameConvert.engineName(engine))")
        }
        if explicit.contains("renderPercent"), let percent = choices.renderPercent, percent != 100 {
            if let lowest = engineOffer.lowestRenderPercent, percent < lowest {
                throw MCPFailure.invalid("renderPercent must be at least \(lowest) on \(MCPGameConvert.engineName(engine))")
            }
        }
        if explicit.contains("gameMode"), choices.gameMode != nil, !engineOffer.gameMode {
            throw MCPFailure.invalid("Game Mode control is not offered on \(MCPGameConvert.engineName(engine))")
        }
        if explicit.contains("emulateModes"), choices.emulateModes, !engineOffer.emulateModes {
            throw MCPFailure.invalid("Display mode emulation is not offered on \(MCPGameConvert.engineName(engine))")
        }
        let options = graphicsOffer.options
        if explicit.contains("rayTracing"), choices.rayTracing == true {
            guard !choices.compatibility, options.contains(.rayTracing) else {
                throw MCPFailure.invalid("Ray tracing is not offered by this configuration")
            }
        }
        if explicit.contains("metalfxSpatial"), choices.metalfxSpatial {
            guard !choices.compatibility, options.contains(.metalFxSpatial) else {
                throw MCPFailure.invalid("MetalFX Spatial is not offered by this configuration")
            }
        }
        if explicit.contains("lowLatency"), choices.lowLatency {
            guard !choices.compatibility, options.contains(.lowLatency) else {
                throw MCPFailure.invalid("Low latency is not offered by this configuration")
            }
        }
        if explicit.contains("frameCap"), choices.frameCap != nil {
            guard !choices.compatibility, options.contains(.frameCap) else {
                throw MCPFailure.invalid("A frame cap is not offered by this configuration")
            }
        }
    }

    private func mcpLaunchSettingsData(_ settings: LaunchSettings) -> MCPObject {
        var data: MCPObject = [
            "engine": MCPGameConvert.engineName(settings.engine),
            "graphics": MCPGameConvert.graphicsName(settings.graphics),
            "rayTracing": settings.rayTracing,
            "compatibility": settings.compatibility,
            "renderPercent": Int(settings.renderPercent),
            "metalfxSpatial": settings.metalfxSpatial,
            "lowLatency": settings.lowLatency,
            "emulateModes": settings.emulateModes,
            "scrollPercent": Int(settings.scrollPercent),
            "performanceHud": settings.performanceHud,
            "gameMode": settings.gameMode,
            "defaultEngine": MCPGameConvert.engineName(settings.defaultEngine),
            "customized": settings.choices != LaunchChoices(),
            "choices": mcpLaunchChoicesData(settings.choices),
            "engines": settings.engines.map { offer -> MCPObject in
                var entry: MCPObject = [
                    "engine": MCPGameConvert.engineName(offer.engine),
                    "translator": MCPGameConvert.translatorName(offer.translator),
                    "defaultGraphics": MCPGameConvert.graphicsName(offer.defaultGraphics),
                    "gameMode": offer.gameMode,
                    "compatibility": offer.compatibility,
                    "emulateModes": offer.emulateModes,
                    "graphics": offer.graphics.map { graphics -> MCPObject in
                        [
                            "graphics": MCPGameConvert.graphicsName(graphics.graphics),
                            "options": graphics.options.map { MCPGameConvert.graphicsOptionName($0) },
                        ]
                    },
                ]
                if let lowest = offer.lowestRenderPercent { entry["lowestRenderPercent"] = Int(lowest) }
                return entry
            },
        ]
        if let cap = settings.frameCap { data["frameCap"] = Int(cap) }
        if let arguments = settings.choices.arguments { data["arguments"] = arguments }
        return data
    }

    private func mcpLaunchChoicesData(_ choices: LaunchChoices) -> MCPObject {
        var data: MCPObject = [
            "compatibility": choices.compatibility,
            "metalfxSpatial": choices.metalfxSpatial,
            "lowLatency": choices.lowLatency,
            "emulateModes": choices.emulateModes,
            "performanceHud": choices.performanceHud,
        ]
        if let arguments = choices.arguments { data["arguments"] = arguments }
        if let engine = choices.engine { data["engine"] = MCPGameConvert.engineName(engine) }
        if let graphics = choices.graphics { data["graphics"] = MCPGameConvert.graphicsName(graphics) }
        if let rayTracing = choices.rayTracing { data["rayTracing"] = rayTracing }
        if let renderPercent = choices.renderPercent { data["renderPercent"] = Int(renderPercent) }
        if let scrollPercent = choices.scrollPercent { data["scrollPercent"] = Int(scrollPercent) }
        if let gameMode = choices.gameMode { data["gameMode"] = gameMode }
        if let frameCap = choices.frameCap { data["frameCap"] = Int(frameCap) }
        return data
    }

    // MARK: Game actions

    private func mcpInstallActions<Model: LibraryStorefront>(_ model: Model, game: Model.Game,
                                                              id: Model.Store.GameID, raw: String) -> [MCPAction] {
        var actions: [MCPAction] = []
        let installations = model.installations
        guard installations.isConnected, installations.canModify(id), model.libraryOffer(of: game) != nil else {
            return actions
        }
        actions.append(MCPAction(
            "install", "Install a build or version of this game; resumes an interrupted Transfer",
            properties: ["platform": MCPSchema.platform, "version": MCPSchema.version]
        ) { arguments in
            let args = MCPArguments(arguments)
            try args.rejectUnknown(["platform", "version"])
            let platform: GamePlatform?
            if args.contains("platform"), !args.isNull("platform") {
                platform = try MCPGameConvert.platform(arguments["platform"])
            } else {
                platform = nil
            }
            let version = try MCPGameConvert.version(arguments["version"])
            guard installations.isConnected else { throw MCPFailure.unavailable("This account is not signed in") }
            let currentGame = model.library.game(id) ?? game
            guard let offer = model.libraryOffer(of: currentGame) else {
                throw MCPFailure.unavailable("The storefront offers no build of this game to install")
            }
            guard installations.canModify(id) else {
                throw MCPFailure.unavailable("Another operation holds this game on this storefront")
            }
            guard installations.canInstall(id, build: platform, version: version) else {
                throw MCPFailure.unavailable("This version is already installed for the chosen build")
            }
            installations.install(offer, of: id, build: platform, version: version)
            var result: MCPObject = [
                "status": "requested",
                "game": raw,
                "version": MCPGameConvert.version(version),
            ]
            if let platform { result["platform"] = MCPGameConvert.platformName(platform) }
            return result
        })
        let incomplete = installations.incompleteReceipts.filter { $0.gameID == id }
        if installations.resumableGame == id || !incomplete.isEmpty {
            actions.append(MCPAction(
                "resume", "Resume this game's interrupted download",
                properties: ["platform": MCPSchema.platform]
            ) { arguments in
                let args = MCPArguments(arguments)
                try args.rejectUnknown(["platform"])
                let requestedPlatform: GamePlatform?
                if args.contains("platform"), !args.isNull("platform") {
                    requestedPlatform = try MCPGameConvert.platform(arguments["platform"])
                } else {
                    requestedPlatform = nil
                }
                guard installations.isConnected else { throw MCPFailure.unavailable("This account is not signed in") }
                let currentGame = model.library.game(id) ?? game
                guard let offer = model.libraryOffer(of: currentGame) else {
                    throw MCPFailure.unavailable("The storefront offers no build of this game to resume")
                }
                guard installations.canModify(id) else {
                    throw MCPFailure.unavailable("Another operation holds this game on this storefront")
                }
                var build: GamePlatform?
                var version = GameVersion()
                if installations.resumableGame == id {
                    build = requestedPlatform ?? installations.resumableBuild
                    version = installations.resumableVersion ?? GameVersion()
                } else {
                    var candidates = incomplete
                    if let requestedPlatform {
                        candidates = candidates.filter { $0.platform == requestedPlatform }
                    }
                    if candidates.isEmpty {
                        throw MCPFailure.unavailable("No interrupted download of this platform remains")
                    }
                    if candidates.count > 1 {
                        throw MCPFailure.invalid("Several interrupted downloads remain; pass platform to choose one")
                    }
                    let receipt = candidates[0]
                    build = receipt.platform
                    version = receipt.version
                }
                installations.install(offer, of: id, build: build, version: version)
                var result: MCPObject = ["status": "requested", "game": raw, "version": MCPGameConvert.version(version)]
                if let build { result["platform"] = MCPGameConvert.platformName(build) }
                return result
            })
        }
        return actions
    }

    private func mcpUpdateActions<Model: LibraryStorefront>(_ model: Model, game: Model.Game,
                                                             id: Model.Store.GameID, raw: String) -> [MCPAction] {
        let installations = model.installations
        let updateReceipts = installations.receipts.filter { $0.gameID == id && $0.updateAvailable }
        guard installations.isConnected, installations.canModify(id), !updateReceipts.isEmpty else { return [] }
        return [MCPAction(
            "update", "Update an installation of this game to the storefront's newer build",
            properties: ["receipt": MCPSchema.string]
        ) { arguments in
            let args = MCPArguments(arguments)
            try args.rejectUnknown(["receipt"])
            guard installations.isConnected else { throw MCPFailure.unavailable("This account is not signed in") }
            guard installations.canModify(id) else {
                throw MCPFailure.unavailable("Another operation holds this game on this storefront")
            }
            let current: InstallationReceipt<Model.Store.GameID>
            if let receiptID = try args.string("receipt") {
                guard let found = installations.receipts.first(where: { $0.id == receiptID && $0.gameID == id }) else {
                    throw MCPFailure.notFound("Installation \(receiptID) is no longer recorded for this game")
                }
                current = found
            } else {
                let preferred = installations.receiptToLaunch(for: id, preferring: self.mcpPreferredPlatform(game))
                let candidates = installations.receipts.filter { $0.gameID == id && $0.updateAvailable }
                guard let chosen = preferred.flatMap({ found in
                    candidates.first { $0.id == found.id }
                }) ?? candidates.first else {
                    throw MCPFailure.unavailable("No installation of this game has an update")
                }
                current = chosen
            }
            guard current.updateAvailable else {
                throw MCPFailure.unavailable("Installation \(current.id) has no newer build to install")
            }
            installations.verify(current)
            return ["status": "requested", "game": raw, "receipt": current.id]
        }]
    }

    private func mcpLaunchAction<Model: LibraryStorefront>(_ model: Model, game: Model.Game?,
                                                            id: Model.Store.GameID, raw: String) -> MCPAction? {
        let installations = model.installations
        let receipts = installations.receipts.filter { $0.gameID == id }
        guard installations.isConnected, !receipts.isEmpty, installations.canLaunch(id) else { return nil }
        let fallback = game.map { self.mcpPreferredPlatform($0) } ?? .windows
        guard installations.receiptToLaunch(for: id, preferring: fallback) != nil else { return nil }
        return MCPAction(
            "launch", "Launch an installed build of this game",
            properties: ["receipt": MCPSchema.string, "platform": MCPSchema.platform]
        ) { arguments in
            let args = MCPArguments(arguments)
            try args.rejectUnknown(["receipt", "platform"])
            guard installations.isConnected else { throw MCPFailure.unavailable("This account is not signed in") }
            let requestedReceipt = try args.string("receipt")
            let requestedPlatform: GamePlatform?
            if args.contains("platform"), !args.isNull("platform") {
                requestedPlatform = try MCPGameConvert.platform(arguments["platform"])
            } else {
                requestedPlatform = nil
            }
            let current: InstallationReceipt<Model.Store.GameID>
            if let requestedReceipt {
                guard let found = installations.receipts.first(where: { $0.id == requestedReceipt && $0.gameID == id }) else {
                    throw MCPFailure.notFound("Installation \(requestedReceipt) is no longer recorded for this game")
                }
                current = found
            } else {
                guard let preferred = installations.receiptToLaunch(for: id, preferring: requestedPlatform ?? fallback) else {
                    throw MCPFailure.unavailable("This game has no installed build to launch")
                }
                current = preferred
            }
            guard installations.canLaunch(id) else {
                throw MCPFailure.unavailable("This game cannot launch now; another operation or game session holds it")
            }
            installations.launch(current)
            return ["status": "requested", "game": raw, "receipt": current.id]
        }
    }

    private func mcpCancelAction<Model: LibraryStorefront>(_ model: Model, id: Model.Store.GameID,
                                                            raw: String) -> MCPAction? {
        guard mcpCanCancel(model, id: id) else { return nil }
        return MCPAction("cancel", "Stop this game's Transfer, pending launch or Cloud sync check") { _ in
            let installations = model.installations
            if model.cloud.canCancelSynchronization(for: id) {
                model.cloud.cancelSynchronization(for: id)
                return ["status": "requested", "game": raw, "kind": "cloudSync"]
            }
            guard installations.activeTransferGame == id
                    || (installations.isLaunching && installations.launchGame == id)
                    || installations.queuedGames.contains(id) else {
                throw MCPFailure.unavailable("Nothing is running for this game to cancel")
            }
            installations.cancel(id)
            return ["status": "requested", "game": raw]
        }
    }

    private func mcpSessionActions<Model: LibraryStorefront>(_ model: Model, id: Model.Store.GameID,
                                                              raw: String) -> [MCPAction] {
        var actions: [MCPAction] = []
        let installations = model.installations
        let sessions = model.gameSessions
        guard let session = installations.accountSession, session.game == id else { return actions }
        let stage = sessions.quitStage
        if stage == .quit {
            actions.append(MCPAction("quit", "Ask the running game to quit") { _ in
                guard let current = installations.accountSession, current.game == id,
                      sessions.quitStage == .quit else {
                    throw MCPFailure.unavailable("The game is not waiting to quit")
                }
                installations.quitRunningGame()
                return ["status": "requested", "game": raw]
            })
        }
        if stage == .forceQuit {
            actions.append(MCPAction("forceQuit", "Force the running game to quit now") { _ in
                guard let current = installations.accountSession, current.game == id,
                      sessions.quitStage == .forceQuit else {
                    throw MCPFailure.unavailable("Force Quit is not offered for the game now")
                }
                installations.forceQuitRunningGame()
                return ["status": "requested", "game": raw]
            })
        }
        actions.append(MCPAction("stop", "End this game's Game session and settle its Cloud saves") { _ in
            guard let current = installations.accountSession, current.game == id,
                  sessions.active != nil else {
                throw MCPFailure.unavailable("This game has no active Game session")
            }
            await sessions.stop()
            return ["status": "requested", "game": raw]
        })
        return actions
    }

    func mcpPreferredPlatform(_ game: Any) -> GamePlatform {
        if let epic = game as? EpicGame { return epic.preferredPlatform }
        if let gog = game as? GogGame { return gog.preferredPlatform }
        if let xbox = game as? XboxGame { return xbox.preferredPlatform }
        return .windows
    }

    // MARK: Serializers

    private func mcpTransfer(_ transfer: GameTransfer) -> MCPObject {
        var data: MCPObject = [
            "game": transfer.game,
            "state": MCPGameConvert.transferState(transfer.state),
            "completedBytes": MCPJSON.size(transfer.completedBytes),
            "totalBytes": MCPJSON.size(transfer.totalBytes),
            "networkBytes": MCPJSON.size(transfer.networkBytes),
            "contentBytes": MCPJSON.size(transfer.contentBytes),
            "currentFile": transfer.currentFile,
            "message": transfer.message,
        ]
        if transfer.totalBytes > 0 {
            data["progress"] = Double(min(transfer.completedBytes, transfer.totalBytes)) / Double(transfer.totalBytes)
        }
        return data
    }

    private func mcpCloudStatus(_ status: CloudStatus) -> MCPObject {
        var data: MCPObject = [
            "phase": MCPGameConvert.cloudPhase(status.phase),
            "decisionId": String(status.decisionId),
            "allowedChoices": status.allowedChoices.map { MCPGameConvert.cloudChoice($0) },
        ]
        if let error = status.error { data["error"] = error }
        return data
    }

    func mcpCloudSync<GameID: Hashable>(_ sync: GameCloudSync<GameID>, raw: String) -> MCPObject {
        var data: MCPObject = [
            "game": raw,
            "kind": MCPGameConvert.cloudSyncKind(sync.kind),
            "decisionId": String(sync.decisionId),
            "working": sync.working,
            "reconnecting": sync.reconnecting,
            "cancellable": sync.cancellable,
        ]
        if let question = sync.question { data["question"] = mcpCloudQuestion(question) }
        return data
    }

    func mcpCloudQuestion(_ question: CloudQuestion) -> MCPObject {
        var data: MCPObject = [
            "decisionId": String(question.decisionId),
            "kind": MCPGameConvert.cloudQuestionKind(question.kind),
            "choices": question.choices.map { MCPGameConvert.cloudChoice($0) },
        ]
        if let error = question.error { data["error"] = error }
        return data
    }

    private func mcpSession<Store: InstallationStorefront>(_ session: GameSessions<Store>.Session,
                                                            account: String) -> MCPObject {
        var data: MCPObject = [
            "id": session.id,
            "game": Store.name(session.game),
            "account": account,
            "phase": MCPGameConvert.gamePhase(session.phase),
            "reconnecting": session.reconnecting,
            "cloud": mcpCloudStatus(session.cloud),
            "observed": session.observed,
        ]
        if let host = session.host { data["host"] = MCPGameConvert.steamHostState(host) }
        if let startedAt = session.startedAt { data["startedAt"] = MCPJSON.epoch(startedAt) }
        if let runtime = session.runtimeInstall {
            let install: MCPObject = [
                "component": MCPGameConvert.runtimeComponent(runtime.component),
                "fraction": runtime.fraction,
            ]
            data["runtimeInstall"] = install
        }
        if let lobby = session.lobbyId { data["lobbyId"] = String(lobby) }
        return data
    }
}

/// Short-lived cache of remote game-page reads, so re-resolving a game target
/// before an action does not repeat network work. A refresh or fresh read
/// replaces it.
@MainActor
private enum MCPGameReadCache {
    private struct Entry {
        let value: MCPObject
        let expiry: Date
    }

    private static var steamDetails: [String: Entry] = [:]
    private static var achievements: [String: Entry] = [:]

    private static func key<Model: LibraryStorefront>(_ model: Model, raw: String) -> String {
        "\(ObjectIdentifier(model))|\(model.slot.section.rawValue)|\(model.slot.id)|\(model.accountID ?? "")|\(raw)"
    }

    static func steam<Model: LibraryStorefront>(_ model: Model, raw: String) -> MCPObject? {
        guard let entry = steamDetails[key(model, raw: raw)], entry.expiry > .now else { return nil }
        return entry.value
    }

    static func storeSteam<Model: LibraryStorefront>(_ model: Model, raw: String, value: MCPObject) {
        if steamDetails.count >= 64 { steamDetails = steamDetails.filter { $0.value.expiry > .now } }
        steamDetails[key(model, raw: raw)] = Entry(value: value, expiry: .now.addingTimeInterval(120))
    }

    static func achievements<Model: LibraryStorefront>(_ model: Model, raw: String) -> MCPObject? {
        guard let entry = achievements[key(model, raw: raw)], entry.expiry > .now else { return nil }
        return entry.value
    }

    static func storeAchievements<Model: LibraryStorefront>(_ model: Model, raw: String, value: MCPObject) {
        if achievements.count >= 64 { achievements = achievements.filter { $0.value.expiry > .now } }
        achievements[key(model, raw: raw)] = Entry(value: value, expiry: .now.addingTimeInterval(20))
    }

    static func invalidate<Model: LibraryStorefront>(_ model: Model, raw: String) {
        let prefix = key(model, raw: raw)
        steamDetails.removeValue(forKey: prefix)
        achievements.removeValue(forKey: prefix)
    }
}
