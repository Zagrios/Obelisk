import Foundation

@MainActor
extension AppModel {
    // MARK: Cloud

    func mcpCloudNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) async throws -> MCPNode {
        let identity = try mcpGameIdentity(target, model: model)
        let id = identity.id
        let raw = identity.raw
        let installations = model.installations
        let cloud = model.cloud
        let supported = Model.Store.syncsCloud
        let query = try MCPListQuery(target.query)
        var data: MCPObject = [
            "store": Model.Store.storefront.siteName,
            "account": target.ids[1],
            "game": raw,
            "title": identity.name,
            "uri": target.uri,
            "gameUri": MCPTarget.uri(.game, Array(target.ids.prefix(3))),
            "supported": supported,
            "connected": installations.isConnected,
            "canSync": installations.canMaintainCloud(id),
            "synchronizing": cloud.isSynchronizing(for: id),
            "canCancelSync": cloud.canCancelSynchronization(for: id),
            "promptBusy": cloud.promptBusy,
        ]
        if supported, let indicator = cloud.indicator(for: id) {
            var saved: MCPObject = [
                "state": MCPGameConvert.cloudSavedState(indicator.state),
                "gameSession": indicator.gameSession,
                "pendingUpload": indicator.pendingUpload,
                "installationRemoved": indicator.installationRemoved,
            ]
            if let syncedAt = indicator.syncedAt { saved["syncedAt"] = MCPJSON.epoch(syncedAt) }
            if let uploadedAt = indicator.uploadedAt { saved["uploadedAt"] = MCPJSON.epoch(uploadedAt) }
            if let failureKey = indicator.failureKey { saved["failureKey"] = failureKey }
            data["indicator"] = saved
        }
        if let sync = cloud.sync, sync.game == id {
            data["sync"] = mcpCloudSync(sync, raw: raw)
            if let question = sync.question { data["question"] = mcpCloudQuestion(question) }
        }
        if cloud.isMaintaining { data["maintaining"] = true }
        if cloud.promptPresented { data["promptPresented"] = true }
        if cloud.failurePresented { data["failurePresented"] = true }

        var archiveVersions: [CloudSaveVersion] = []
        var archiveError: String?
        if supported, model.accountID != nil {
            do {
                archiveVersions = try mcpCloudArchiveVersions(model, raw: raw)
            } catch {
                archiveError = error.localizedDescription
            }
        }
        let summaries = archiveVersions.map { mcpCloudVersionSummary($0, target: target) }
        let filtered = summaries.filter { item in
            guard query.text != nil else { return true }
            let paths = (item["paths"] as? [String]) ?? []
            return [item["id"] as? String, item["kind"] as? String, item["revision"] as? String]
                .compactMap { $0 }
                .contains { query.matches($0) }
                || paths.contains { query.matches($0) }
        }
        let page = query.slice(filtered)
        data["versions"] = page.map { item in
            var summary = item
            summary.removeValue(forKey: "paths")
            return summary
        }
        data.merge(query.metadata(total: filtered.count)) { _, new in new }
        if let text = query.text { data["query"] = text }
        if let archiveError { data["archiveError"] = archiveError }

        var actions: [MCPAction] = []
        if supported, cloud.account != nil {
            actions.append(MCPAction("refresh", "Refresh this game's Cloud indicator and pending work") { _ in
                cloud.refreshIndicators(for: [id])
                return ["status": "requested", "game": raw]
            })
        }
        if supported, installations.canMaintainCloud(id) {
            actions.append(MCPAction("sync", "Sync this game's Cloud saves without launching it") { _ in
                guard installations.isConnected, installations.canMaintainCloud(id) else {
                    throw MCPFailure.unavailable("This game's Cloud saves cannot sync now")
                }
                installations.syncCloud(for: id)
                return ["status": "requested", "game": raw]
            })
        }
        if supported, cloud.canCancelSynchronization(for: id) {
            actions.append(MCPAction("cancel", "Cancel this game's launch Cloud check still in progress") { _ in
                guard cloud.canCancelSynchronization(for: id) else {
                    throw MCPFailure.unavailable("This game's Cloud check can no longer be cancelled")
                }
                cloud.cancelSynchronization(for: id)
                return ["status": "requested", "game": raw]
            })
        }
        if supported, let sync = cloud.sync, sync.game == id, let question = sync.question {
            let choices = question.choices.map { MCPGameConvert.cloudChoice($0) }
            actions.append(MCPAction(
                "answer", "Answer this game's Cloud question with one of its offered choices",
                properties: [
                    "choice": MCPSchema.enumeration(choices),
                    "decisionId": MCPSchema.string,
                ],
                required: ["choice"]
            ) { arguments in
                let args = MCPArguments(arguments)
                try args.rejectUnknown(["choice", "decisionId"])
                guard installations.isConnected else { throw MCPFailure.unavailable("This account is not signed in") }
                guard let currentSync = cloud.sync, currentSync.game == id, let current = currentSync.question else {
                    throw MCPFailure.unavailable("This game has no Cloud question waiting")
                }
                let choice = try MCPGameConvert.cloudChoice(arguments["choice"])
                guard current.choices.contains(choice) else {
                    throw MCPFailure.invalid("That choice is not offered by the current Cloud question")
                }
                if let decisionID = try args.string("decisionId") {
                    guard let parsed = UInt64(decisionID), parsed == current.decisionId else {
                        throw MCPFailure.invalid("decisionId does not match the current Cloud question")
                    }
                }
                guard cloud.answer(id, decisionId: current.decisionId, choice: choice) else {
                    throw MCPFailure.unavailable("The Cloud question is no longer waiting or is busy")
                }
                return [
                    "status": "requested",
                    "game": raw,
                    "choice": MCPGameConvert.cloudChoice(choice),
                ]
            })
        }
        return MCPNode(data, actions: actions)
    }

    // MARK: Save

    func mcpSaveNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) async throws -> MCPNode {
        guard target.ids.count >= 4 else { throw MCPFailure.invalid("Save target is missing a version") }
        let versionID = target.ids[3]
        guard Model.Store.syncsCloud else {
            throw MCPFailure.unavailable("Cloud saves are not archived for this storefront")
        }
        let identity = try mcpGameIdentity(target, model: model)
        guard model.accountID != nil else {
            throw MCPFailure.unavailable("This account is not signed in to read its Cloud archive")
        }
        let versions: [CloudSaveVersion]
        do {
            versions = try mcpCloudArchiveVersions(model, raw: identity.raw)
        } catch {
            throw MCPFailure.unavailable("Cloud archive unavailable: \(error.localizedDescription)")
        }
        guard let version = versions.first(where: { $0.id == versionID }) else {
            throw MCPFailure.notFound("Cloud save version \(versionID) is not in this game's archive")
        }
        let files: [MCPObject] = version.files.map { file -> MCPObject in
            [
                "path": file.path,
                "hash": file.hash,
                "sizeBytes": MCPJSON.size(file.size),
                "platforms": Int(file.platforms),
            ]
        }
        var data: MCPObject = [
            "store": Model.Store.storefront.siteName,
            "account": target.ids[1],
            "game": identity.raw,
            "title": identity.name,
            "id": version.id,
            "kind": version.kind,
            "uri": target.uri,
            "gameUri": MCPTarget.uri(.game, Array(target.ids.prefix(3))),
            "cloud": MCPTarget.uri(.cloud, Array(target.ids.prefix(3))),
            "files": files,
            "fileCount": files.count,
            "totalBytes": MCPJSON.size(version.files.reduce(UInt64(0)) { $0 + $1.size }),
        ]
        if let revision = version.revision { data["revision"] = revision }
        return MCPNode(data)
    }

    private func mcpCloudArchiveVersions<Model: LibraryStorefront>(_ model: Model, raw: String) throws
        -> [CloudSaveVersion] {
        guard let account = model.accountID else { return [] }
        do {
            return try cloudSaveVersions(library: libraryDirectory, store: Model.Store.storefront,
                                         account: account, game: raw)
        } catch {
            throw MCPFailure.unavailable(error.localizedDescription)
        }
    }

    private func mcpCloudVersionSummary(_ version: CloudSaveVersion, target: MCPTarget) -> MCPObject {
        var data: MCPObject = [
            "id": version.id,
            "kind": version.kind,
            "uri": target.child(.save, version.id),
            "fileCount": version.files.count,
            "totalBytes": MCPJSON.size(version.files.reduce(UInt64(0)) { $0 + $1.size }),
            "paths": version.files.map(\.path),
        ]
        if let revision = version.revision { data["revision"] = revision }
        return data
    }

    // MARK: Compatibility

    func mcpCompatibilityNode<Model: LibraryStorefront>(_ model: Model, target: MCPTarget) async throws -> MCPNode {
        for key in target.query.keys where key != "platform" {
            throw MCPFailure.invalid("Unknown query parameter \(key)")
        }
        let identity = try mcpGameIdentity(target, model: model)
        guard let storeGameID = Model.Store.storeGameID(identity.id) else {
            throw MCPFailure.unavailable("This game has no storefront identity for compatibility ratings")
        }
        let platform: GamePlatform
        if let raw = target.query["platform"] {
            guard let parsed = MCPGameConvert.platform(named: raw) else {
                throw MCPFailure.invalid("platform must be \"mac\" or \"windows\"")
            }
            platform = parsed
        } else if let game = identity.game {
            let preferred = mcpPreferredPlatform(game)
            platform = model.installations.receiptToLaunch(for: identity.id, preferring: preferred)?.platform ?? preferred
        } else {
            platform = .windows
        }
        let rated = RatedGame(store: Model.Store.storefront, id: storeGameID, platform: platform)
        let ratings = self.ratings
        let score = ratings.scores[rated].flatMap { $0.isValid ? $0 : nil }
        let lastRun = ratings.lastRun(rated)
        let windowsReceipt = mcpWindowsReceipt(model, id: identity.id)
        let canApplyProfile = rated.platform == "windows" && model.installations.isConnected && windowsReceipt != nil
        var data: MCPObject = [
            "store": Model.Store.storefront.siteName,
            "account": target.ids[1],
            "game": identity.raw,
            "title": identity.name,
            "uri": target.uri,
            "gameUri": MCPTarget.uri(.game, Array(target.ids.prefix(3))),
            "ratedGame": [
                "store": rated.store,
                "id": rated.id,
                "platform": rated.platform,
            ] as MCPObject,
            "tableState": mcpRatingsTableState(ratings.tableState),
            "promptsEnabled": ratings.promptsEnabled,
            "canRate": lastRun != nil,
            "canApplyProfile": canApplyProfile,
        ]
        if let score { data["score"] = MCPGameConvert.score(score) }
        if let lastRun { data["lastRun"] = mcpRatedRun(lastRun) }
        if let windowsReceipt { data["windowsReceipt"] = windowsReceipt.id }

        var actions: [MCPAction] = [
            MCPAction("refresh", "Refresh the compatibility score table") { _ in
                if ratings.tableState == .failed { ratings.retryRefresh() } else { ratings.refresh() }
                return ["status": "requested", "store": rated.store, "id": rated.id, "platform": rated.platform]
            },
            MCPAction("reviews", "Read a page of player compatibility reviews for this game and platform",
                      properties: ["before": MCPSchema.string]) { arguments in
                let args = MCPArguments(arguments)
                try args.rejectUnknown(["before"])
                let before = try args.string("before")
                do {
                    let page = try await CompatibilityAPI.reviews(rated, before: before)
                    var result: MCPObject = [
                        "status": "ok",
                        "store": rated.store,
                        "id": rated.id,
                        "platform": rated.platform,
                        "reviews": page.reviews.map { self.mcpPlayerRating($0) },
                    ]
                    if let next = page.next { result["next"] = next }
                    if let score = ratings.scores[rated], score.isValid {
                        result["score"] = MCPGameConvert.score(score)
                    }
                    return result
                } catch {
                    throw MCPFailure.unavailable("Compatibility reviews are unavailable for this game")
                }
            },
        ]
        if lastRun != nil {
            actions.append(MCPAction(
                "rate", "Submit or update the player's rating for the last recorded run",
                properties: [
                    "rating": ["type": "integer", "minimum": 1, "maximum": 5],
                    "comment": ["type": "string", "maxLength": RatingDraft.commentLimit],
                ],
                required: ["rating"]
            ) { arguments in
                let args = MCPArguments(arguments)
                try args.rejectUnknown(["rating", "comment"])
                let rating = try args.requiredInt("rating")
                guard (1...5).contains(rating) else {
                    throw MCPFailure.invalid("rating must be between 1 and 5")
                }
                let comment = try args.string("comment")
                if let comment, comment.count > RatingDraft.commentLimit {
                    throw MCPFailure.invalid("comment must be at most \(RatingDraft.commentLimit) characters")
                }
                do {
                    let updated = try await ratings.rate(rated, rating: rating, comment: comment)
                    return ["status": "submitted", "score": MCPGameConvert.score(updated)]
                } catch let failure as CompatibilityRatingFailure {
                    switch failure {
                    case .noRun:
                        throw MCPFailure.unavailable("No recorded run of this game and platform can be rated")
                    case .invalid:
                        throw MCPFailure.invalid("The rating or comment is not valid")
                    case .unchanged:
                        throw MCPFailure.invalid("The rating and comment are unchanged")
                    case .tooMany:
                        throw MCPFailure.unavailable("Too many ratings were sent; try again later")
                    case .refused:
                        throw MCPFailure.unavailable("The compatibility service refused this rating")
                    }
                } catch {
                    throw MCPFailure.unavailable("The compatibility service could not be reached")
                }
            })
        }
        if canApplyProfile {
            actions.append(MCPAction(
                "applyProfile", "Apply a player's launch configuration to a Windows installation of this game",
                properties: [
                    "receipt": MCPSchema.string,
                    "configuration": mcpProfileSchema,
                ],
                required: ["configuration"]
            ) { arguments in
                let args = MCPArguments(arguments)
                try args.rejectUnknown(["receipt", "configuration"])
                guard model.installations.isConnected else {
                    throw MCPFailure.unavailable("This account is not signed in")
                }
                let receipt = try self.mcpApplyReceipt(model, id: identity.id, requested: try args.string("receipt"))
                guard let configurationObject = try args.object("configuration") else {
                    throw MCPFailure.invalid("configuration is required")
                }
                let configuration = try self.mcpRatingConfiguration(configurationObject)
                let installationID = receipt.id
                let installation = RatingInstallation(
                    load: {
                        guard model.installations.isConnected,
                              let current = model.installations.receipts.first(where: {
                                  $0.id == installationID && $0.gameID == identity.id && $0.platform == .windows
                              }) else { return nil }
                        return try await model.installations.launchSettings(current)
                    },
                    save: { choices in
                        guard model.installations.isConnected,
                              let current = model.installations.receipts.first(where: {
                                  $0.id == installationID && $0.gameID == identity.id && $0.platform == .windows
                              }) else { return nil }
                        return try await model.installations.setLaunchSettings(current, choices: choices)
                    }
                )
                let profile = RatingProfile(configuration: configuration, installation: installation)
                await profile.preview()
                switch profile.phase {
                case .failed(let message):
                    throw MCPFailure.unavailable(message)
                case .unavailable:
                    throw MCPFailure.unavailable("This configuration cannot be applied to the selected installation")
                case .ready:
                    let changes = profile.changes
                    if changes.isEmpty {
                        return [
                            "status": "unchanged",
                            "game": identity.raw,
                            "receipt": receipt.id,
                            "changes": [MCPObject](),
                            "skippedArguments": profile.skippedArguments,
                        ]
                    }
                    await profile.apply()
                    switch profile.phase {
                    case .saved:
                        var result: MCPObject = [
                            "status": "applied",
                            "game": identity.raw,
                            "receipt": receipt.id,
                            "changes": changes.map { change in
                                [
                                    "key": change.id,
                                    "before": change.before,
                                    "after": change.after,
                                ] as MCPObject
                            },
                            "skippedArguments": profile.skippedArguments,
                        ]
                        if let fitted = profile.fittedFrameCap { result["fittedFrameCap"] = Int(fitted) }
                        return result
                    case .failed(let message):
                        throw MCPFailure.unavailable(message)
                    case .unavailable:
                        throw MCPFailure.unavailable("The installation's settings changed while applying the profile")
                    default:
                        throw MCPFailure.unavailable("The configuration profile could not be applied")
                    }
                default:
                    throw MCPFailure.unavailable("The configuration profile could not be prepared")
                }
            })
        }
        return MCPNode(data, actions: actions)
    }

    private var mcpProfileSchema: MCPObject {
        let renderPercent: MCPObject = ["type": "integer", "minimum": 1, "maximum": 100]
        let scrollPercent: MCPObject = ["type": "integer", "minimum": 25, "maximum": 400]
        let frameCap: MCPObject = ["type": "integer", "minimum": 1, "maximum": 1000]
        let profileArguments: MCPObject = ["type": "array", "items": MCPSchema.string]
        let customArguments: MCPObject = ["type": "array", "items": MCPSchema.string]
        let properties: MCPObject = [
            "engine": MCPSchema.enumeration(["rosetta", "linux", "arm64"]),
            "graphics": MCPSchema.enumeration(["d3dMetal", "dxmt"]),
            "rayTracing": MCPSchema.boolean,
            "compatibility": MCPSchema.boolean,
            "renderPercent": renderPercent,
            "metalfxSpatial": MCPSchema.boolean,
            "lowLatency": MCPSchema.boolean,
            "emulateModes": MCPSchema.boolean,
            "scrollPercent": scrollPercent,
            "performanceHud": MCPSchema.boolean,
            "gameMode": MCPSchema.boolean,
            "frameCap": frameCap,
            "profileArguments": profileArguments,
            "customArguments": customArguments,
            "chip": MCPSchema.string,
            "macosVersion": MCPSchema.string,
            "obeliskVersion": MCPSchema.string,
            "voileVersion": MCPSchema.string,
        ]
        return [
            "type": "object",
            "properties": properties,
            "required": ["engine", "graphics", "renderPercent", "scrollPercent"],
        ]
    }

    private func mcpRatingConfiguration(_ object: MCPObject) throws -> RatingConfiguration {
        let args = MCPArguments(object)
        try args.rejectUnknown(Set([
            "engine", "graphics", "rayTracing", "compatibility", "renderPercent", "metalfxSpatial",
            "lowLatency", "emulateModes", "scrollPercent", "performanceHud", "gameMode", "frameCap",
            "profileArguments", "customArguments", "chip", "macosVersion", "obeliskVersion", "voileVersion",
        ]))
        guard let rawEngine = object["engine"] else { throw MCPFailure.invalid("engine is required") }
        let engine = MCPGameConvert.engineName(try MCPGameConvert.engine(rawEngine))
        guard let rawGraphics = object["graphics"] else { throw MCPFailure.invalid("graphics is required") }
        let parsedGraphics = try MCPGameConvert.graphics(rawGraphics)
        let graphics = parsedGraphics == .dxmt ? "dxmt" : "d3dmetal"
        let renderPercent = try args.requiredInt("renderPercent")
        guard (1...100).contains(renderPercent) else {
            throw MCPFailure.invalid("renderPercent must be between 1 and 100")
        }
        let scrollPercent = try args.requiredInt("scrollPercent")
        guard (25...400).contains(scrollPercent) else {
            throw MCPFailure.invalid("scrollPercent must be between 25 and 400")
        }
        var frameCap: UInt32?
        if args.has("frameCap") {
            let cap = try args.requiredInt("frameCap")
            guard (1...1000).contains(cap) else { throw MCPFailure.invalid("frameCap must be between 1 and 1000") }
            frameCap = UInt32(cap)
        }
        let options = RatingOptions(
            engine: engine,
            graphics: graphics,
            rayTracing: try args.bool("rayTracing") ?? false,
            compatibility: try args.bool("compatibility") ?? false,
            renderPercent: UInt32(renderPercent),
            metalfxSpatial: try args.bool("metalfxSpatial") ?? false,
            lowLatency: try args.bool("lowLatency") ?? false,
            emulateModes: try args.bool("emulateModes") ?? false,
            scrollPercent: UInt16(scrollPercent),
            performanceHud: try args.bool("performanceHud") ?? false,
            gameMode: try args.bool("gameMode") ?? true,
            frameCap: frameCap,
            profileArguments: try args.stringArray("profileArguments"),
            customArguments: try args.stringArray("customArguments")
        )
        return RatingConfiguration(
            chip: try args.string("chip") ?? MacHardware.current.chip,
            launchOptions: options,
            macosVersion: try args.string("macosVersion") ?? MacHardware.current.macOSVersion,
            obeliskVersion: try args.string("obeliskVersion") ?? AppIdentity.version,
            voileVersion: try args.string("voileVersion")
        )
    }

    private func mcpWindowsReceipt<Model: LibraryStorefront>(_ model: Model, id: Model.Store.GameID)
        -> InstallationReceipt<Model.Store.GameID>? {
        let receipts = model.installations.receipts.filter { $0.gameID == id && $0.platform == .windows }
        guard !receipts.isEmpty else { return nil }
        if let preferred = model.installations.receiptToLaunch(for: id, preferring: .windows),
           preferred.platform == .windows, receipts.contains(where: { $0.id == preferred.id }) {
            return receipts.first { $0.id == preferred.id }
        }
        let current = receipts.filter(\.version.isCurrent)
        return (current.isEmpty ? receipts : current).first
    }

    private func mcpApplyReceipt<Model: LibraryStorefront>(_ model: Model, id: Model.Store.GameID,
                                                            requested: String?) throws
        -> InstallationReceipt<Model.Store.GameID> {
        if let requested {
            guard let found = model.installations.receipts.first(where: { $0.id == requested && $0.gameID == id }) else {
                throw MCPFailure.notFound("Installation \(requested) is no longer recorded for this game")
            }
            guard found.platform == .windows else {
                throw MCPFailure.invalid("Compatibility profiles apply to Windows installations only")
            }
            return found
        }
        guard let receipt = mcpWindowsReceipt(model, id: id) else {
            throw MCPFailure.unavailable("No Windows installation of this game is available")
        }
        return receipt
    }

    private func mcpRatedRun(_ run: RatedRun) -> MCPObject {
        var data: MCPObject = [
            "store": run.game.store,
            "id": run.game.id,
            "platform": run.game.platform,
            "name": run.name,
            "reviewId": run.reviewId.uuidString,
            "rating": run.rating,
            "chip": run.chip,
            "macosVersion": run.macosVersion,
            "obeliskVersion": run.obeliskVersion,
            "configuration": MCPGameConvert.configuration(run.configuration),
        ]
        if let comment = run.comment { data["comment"] = comment }
        if let options = run.options, let launchOptions = MCPGameConvert.ratingOptions(options) {
            data["launchOptions"] = launchOptions
        }
        if let voile = run.voile { data["voileVersion"] = voile }
        if let before = run.ratingBeforeChange { data["ratingBeforeChange"] = before }
        return data
    }

    private func mcpPlayerRating(_ review: PlayerRating) -> MCPObject {
        var data: MCPObject = [
            "rating": review.rating,
            "receivedAt": Int64(review.receivedAt.rounded()),
            "configuration": MCPGameConvert.configuration(review.configuration),
        ]
        if let comment = review.comment { data["comment"] = comment }
        return data
    }

    private func mcpRatingsTableState(_ state: CompatibilityRatings.TableState) -> String {
        switch state {
        case .idle: "idle"
        case .loading: "loading"
        case .available: "available"
        case .failed: "failed"
        }
    }
}
