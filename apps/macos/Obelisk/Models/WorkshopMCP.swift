import Foundation

/// The Steam Workshop as MCP resources and actions. Every read re-resolves the
/// target's account and game, and every action uses the same `WorkshopModel`
/// as the window: the same subscriptions, staged versions and stale-job rules.
@MainActor
extension AppModel {
    private static let workshopAreas: Set<MCPArea> = [
        .workshop, .workshopItems, .workshopItem, .workshopSubscriptions, .workshopContent,
    ]

    /// Whether a game target has the Workshop subtree. Steam games do; the
    /// account must be signed in so the subtree can be used.
    func mcpWorkshopAvailable(_ target: MCPTarget) -> Bool {
        guard target.area == .game || Self.workshopAreas.contains(target.area),
              target.ids.count >= 3, target.ids[0] == "steam",
              let appId = UInt32(target.ids[2]), appId != 0,
              let account = try? mcpAccount(target), let steam = account as? SteamModel,
              steam.accountID != nil, steam.workshop.isBound,
              steam.library.game(appId) != nil else { return false }
        return true
    }

    func mcpWorkshop(_ target: MCPTarget) async throws -> MCPNode {
        guard Self.workshopAreas.contains(target.area) else {
            throw MCPFailure.invalid("Not a Workshop resource")
        }
        let (steam, appId) = try workshopContext(target)
        let workshop = steam.workshop
        workshop.prepare(appId: appId)
        do {
            switch target.area {
            case .workshop:
                return try workshopRootNode(target: target, steam: steam, appId: appId)
            case .workshopItems:
                return try await workshopItemsNode(target: target, steam: steam, appId: appId)
            case .workshopItem:
                let fileId = try workshopFileID(target)
                return try await workshopItemNode(target: target, steam: steam, appId: appId, fileId: fileId)
            case .workshopSubscriptions:
                return try await workshopSubscriptionsNode(target: target, steam: steam, appId: appId)
            case .workshopContent:
                let fileId = try workshopFileID(target)
                return workshopContentNode(target: target, steam: steam, appId: appId, fileId: fileId)
            default:
                throw MCPFailure.invalid("Not a Workshop resource")
            }
        } catch {
            throw Self.workshopFailure(error)
        }
    }

    // MARK: Context

    private func workshopContext(_ target: MCPTarget) throws -> (SteamModel, UInt32) {
        guard target.ids.count >= 3, target.ids[0] == "steam" else {
            throw MCPFailure.invalid("Workshop requires a Steam game target")
        }
        let account: any StorefrontAccount
        do { account = try mcpAccount(target) } catch { throw Self.workshopFailure(error) }
        guard let steam = account as? SteamModel else {
            throw MCPFailure.notFound("Steam account not found")
        }
        guard let appId = UInt32(target.ids[2]), appId != 0 else {
            throw MCPFailure.invalid("Invalid game ID")
        }
        guard steam.accountID != nil, steam.workshop.isBound else {
            throw MCPFailure.unavailable("Steam account is not connected")
        }
        guard steam.accountID == target.ids[1] else {
            throw MCPFailure.unavailable("The Steam account changed")
        }
        guard steam.library.game(appId) != nil else {
            throw MCPFailure.notFound("Game not found in the account library")
        }
        return (steam, appId)
    }

    private func workshopFileID(_ target: MCPTarget) throws -> UInt64 {
        guard target.ids.count >= 4, let fileId = UInt64(target.ids[3]), fileId != 0 else {
            throw MCPFailure.invalid("Invalid published file ID")
        }
        return fileId
    }

    // MARK: Nodes

    private func workshopRootNode(target: MCPTarget, steam: SteamModel, appId: UInt32) throws -> MCPNode {
        let workshop = steam.workshop
        let account = steam.accountID ?? ""
        let data: MCPObject = [
            "store": "steam",
            "account": account,
            "appId": String(appId),
            "game": steam.gameName(appId: appId) ?? "",
            "items": target.child(.workshopItems),
            "subscriptions": target.child(.workshopSubscriptions),
            "subscriptionCount": NSNumber(value: workshop.subscriptions(appId: appId).count),
        ]
        let actions = [
            MCPAction("refresh", "Reload this account's Steam Workshop subscriptions") { [weak self] _ in
                guard let self else { throw MCPFailure.unavailable("Workshop unavailable") }
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    _ = try await workshop.syncSubscriptions(appId: appId)
                    return try self.workshopRootData(target: target, steam: steam, appId: appId)
                } catch { throw Self.workshopFailure(error) }
            },
        ]
        return MCPNode(data, actions: actions)
    }

    private func workshopRootData(target: MCPTarget, steam: SteamModel, appId: UInt32) throws -> MCPObject {
        let workshop = steam.workshop
        return [
            "store": "steam",
            "account": steam.accountID ?? "",
            "appId": String(appId),
            "game": steam.gameName(appId: appId) ?? "",
            "items": target.child(.workshopItems),
            "subscriptions": target.child(.workshopSubscriptions),
            "subscriptionCount": NSNumber(value: workshop.subscriptions(appId: appId).count),
        ]
    }

    private func workshopItemsNode(target: MCPTarget, steam: SteamModel, appId: UInt32) async throws -> MCPNode {
        let query = target.query["query"] ?? ""
        let page = try Self.workshopPage(target.query["page"])
        let data = try await workshopItemsData(target: target, steam: steam, appId: appId, query: query, page: page)
        let actions = [
            MCPAction(
                "search",
                "Search Steam Workshop items for this game",
                properties: [
                    "query": ["type": "string"],
                    "page": ["type": "integer", "minimum": NSNumber(value: 1)],
                ]
            ) { [weak self] arguments in
                guard let self else { throw MCPFailure.unavailable("Workshop unavailable") }
                try Self.ensureWorkshopIdentity(steam, target)
                let nextQuery = (arguments["query"] as? String) ?? query
                let nextPage = try Self.workshopPage(arguments["page"], fallback: page)
                do {
                    return try await self.workshopItemsData(target: target, steam: steam, appId: appId,
                                                            query: nextQuery, page: nextPage)
                } catch { throw Self.workshopFailure(error) }
            },
            MCPAction("refresh", "Reload the current Workshop search page") { [weak self] _ in
                guard let self else { throw MCPFailure.unavailable("Workshop unavailable") }
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    return try await self.workshopItemsData(target: target, steam: steam, appId: appId,
                                                            query: query, page: page)
                } catch { throw Self.workshopFailure(error) }
            },
        ]
        return MCPNode(data, actions: actions)
    }

    private func workshopItemsData(target: MCPTarget, steam: SteamModel, appId: UInt32, query: String,
                                   page: UInt32) async throws -> MCPObject {
        let items = try await steam.workshop.browse(appId: appId, query: query, page: page)
        let entries = items.map { item -> MCPObject in
            var object = Self.workshopItemData(item, appId: appId,
                                               itemURI: Self.workshopItemURI(target, item.fileId))
            let state = steam.workshop.contentState(appId: appId, fileId: item.fileId)
            object["contentState"] = Self.workshopContentData(state)
            return object
        }
        return [
            "store": "steam",
            "account": steam.accountID ?? "",
            "appId": String(appId),
            "game": steam.gameName(appId: appId) ?? "",
            "query": query,
            "page": NSNumber(value: page),
            "items": entries,
        ]
    }

    private func workshopItemNode(target: MCPTarget, steam: SteamModel, appId: UInt32,
                                  fileId: UInt64) async throws -> MCPNode {
        let workshop = steam.workshop
        let item = try await workshop.item(appId: appId, fileId: fileId)
        let state = workshop.contentState(appId: appId, fileId: fileId)
        let data = Self.workshopItemDetailData(item, appId: appId, fileId: fileId,
                                               state: state, itemURI: target.uri,
                                               contentURI: target.child(.workshopContent))
        let actions = [
            MCPAction("refresh", "Reload the Workshop item details from Steam") { _ in
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    let item = try await workshop.item(appId: appId, fileId: fileId)
                    let state = workshop.contentState(appId: appId, fileId: fileId)
                    return Self.workshopItemDetailData(item, appId: appId, fileId: fileId,
                                                       state: state, itemURI: target.uri,
                                                       contentURI: target.child(.workshopContent))
                } catch { throw Self.workshopFailure(error) }
            },
            MCPAction("subscribe", "Subscribe this Steam account to the Workshop item") { _ in
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    let state = try await workshop.subscribe(appId: appId, fileId: fileId)
                    return Self.workshopSubscriptionResult(fileId: fileId, state: state, target: target)
                } catch { throw Self.workshopFailure(error) }
            },
            MCPAction("unsubscribe", "Unsubscribe this Steam account from the Workshop item") { _ in
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    let state = try await workshop.unsubscribe(appId: appId, fileId: fileId)
                    return Self.workshopSubscriptionResult(fileId: fileId, state: state, target: target)
                } catch { throw Self.workshopFailure(error) }
            },
        ]
        return MCPNode(data, actions: actions)
    }

    private func workshopSubscriptionsNode(target: MCPTarget, steam: SteamModel, appId: UInt32) async throws -> MCPNode {
        let data = try await workshopSubscriptionsData(target: target, steam: steam, appId: appId)
        let actions = [
            MCPAction("refresh", "Reload this account's Steam Workshop subscriptions") { [weak self] _ in
                guard let self else { throw MCPFailure.unavailable("Workshop unavailable") }
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    return try await self.workshopSubscriptionsData(target: target, steam: steam, appId: appId)
                } catch { throw Self.workshopFailure(error) }
            },
        ]
        return MCPNode(data, actions: actions)
    }

    private func workshopSubscriptionsData(target: MCPTarget, steam: SteamModel, appId: UInt32) async throws -> MCPObject {
        let workshop = steam.workshop
        let remote = try await workshop.syncSubscriptions(appId: appId)
        let remoteMap = Dictionary(remote.map { ($0.fileId, $0) }, uniquingKeysWith: { first, _ in first })
        let entries = workshop.subscriptions(appId: appId)
        let subscriptions: [MCPObject] = entries.map { entry in
            let item = remoteMap[entry.fileId] ?? workshop.detail(appId: appId, fileId: entry.fileId)
            let itemURI = Self.workshopItemURI(target, entry.fileId)
            let contentURI = Self.workshopContentURI(target, entry.fileId)
            var object: MCPObject
            if let item {
                object = Self.workshopItemData(item, appId: appId, itemURI: itemURI)
            } else {
                object = [
                    "publishedFileId": String(entry.fileId),
                    "appId": String(appId),
                    "title": entry.title,
                    "description": "",
                    "previewUrl": entry.previewUrl,
                    "revision": entry.content.wantedRevision ?? NSNull(),
                    "sizeBytes": NSNumber(value: entry.sizeBytes ?? 0),
                    "subscribed": true,
                    "uri": itemURI,
                ]
            }
            object["uri"] = itemURI
            object["content"] = contentURI
            object["contentState"] = Self.workshopContentData(entry.content)
            return object
        }
        return [
            "store": "steam",
            "account": steam.accountID ?? "",
            "appId": String(appId),
            "game": steam.gameName(appId: appId) ?? "",
            "subscriptions": subscriptions,
        ]
    }

    private func workshopContentNode(target: MCPTarget, steam: SteamModel, appId: UInt32,
                                     fileId: UInt64) -> MCPNode {
        let workshop = steam.workshop
        let data = workshopContentData(steam: steam, appId: appId, fileId: fileId)
        let actions = [
            MCPAction("refresh", "Reload this account's subscriptions and local content state") { [weak self] _ in
                guard let self else { throw MCPFailure.unavailable("Workshop unavailable") }
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    _ = try await workshop.syncSubscriptions(appId: appId)
                    return self.workshopContentData(steam: steam, appId: appId, fileId: fileId)
                } catch { throw Self.workshopFailure(error) }
            },
            MCPAction("download", "Download the subscribed Workshop revision into local staging") { [weak self] _ in
                guard let self else { throw MCPFailure.unavailable("Workshop unavailable") }
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    let state = try workshop.download(appId: appId, fileId: fileId)
                    return self.workshopContentData(steam: steam, appId: appId, fileId: fileId, state: state)
                } catch { throw Self.workshopFailure(error) }
            },
            MCPAction("update", "Download the subscribed Workshop update into local staging") { [weak self] _ in
                guard let self else { throw MCPFailure.unavailable("Workshop unavailable") }
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    let state = try workshop.update(appId: appId, fileId: fileId)
                    return self.workshopContentData(steam: steam, appId: appId, fileId: fileId, state: state)
                } catch { throw Self.workshopFailure(error) }
            },
            MCPAction("retry", "Retry the failed Workshop download for the current revision") { [weak self] _ in
                guard let self else { throw MCPFailure.unavailable("Workshop unavailable") }
                try Self.ensureWorkshopIdentity(steam, target)
                do {
                    let state = try workshop.retry(appId: appId, fileId: fileId)
                    return self.workshopContentData(steam: steam, appId: appId, fileId: fileId, state: state)
                } catch { throw Self.workshopFailure(error) }
            },
        ]
        return MCPNode(data, actions: actions)
    }

    private func workshopContentData(steam: SteamModel, appId: UInt32,
                                     fileId: UInt64) -> MCPObject {
        let state = steam.workshop.contentState(appId: appId, fileId: fileId)
        return workshopContentData(steam: steam, appId: appId, fileId: fileId, state: state)
    }

    private func workshopContentData(steam: SteamModel, appId: UInt32,
                                     fileId: UInt64, state: WorkshopContentState) -> MCPObject {
        var data = Self.workshopContentData(state)
        data["store"] = "steam"
        data["account"] = steam.accountID ?? ""
        data["appId"] = String(appId)
        data["publishedFileId"] = String(fileId)
        if let item = steam.workshop.detail(appId: appId, fileId: fileId) {
            data["title"] = item.title
            data["revision"] = item.revision
        }
        return data
    }

    private static func ensureWorkshopIdentity(_ steam: SteamModel, _ target: MCPTarget) throws {
        guard target.ids.count >= 2, steam.accountID == target.ids[1], steam.workshop.isBound else {
            throw MCPFailure.unavailable("The Steam account changed")
        }
    }

    // MARK: JSON shapes

    private static func workshopItemData(_ item: WorkshopItemRecord, appId: UInt32,
                                         itemURI: String) -> MCPObject {
        [
            "publishedFileId": String(item.fileId),
            "appId": String(appId),
            "title": item.title,
            "description": item.description,
            "previewUrl": item.previewUrl,
            "revision": item.revision,
            "sizeBytes": NSNumber(value: item.size),
            "subscribed": item.subscribed,
            "uri": itemURI,
        ]
    }

    private static func workshopItemDetailData(_ item: WorkshopItemRecord, appId: UInt32, fileId: UInt64,
                                               state: WorkshopContentState,
                                               itemURI: String, contentURI: String) -> MCPObject {
        var data = workshopItemData(item, appId: appId, itemURI: itemURI)
        data["publishedFileId"] = String(fileId)
        data["content"] = contentURI
        data["contentState"] = workshopContentData(state)
        return data
    }

    private static func workshopContentData(_ state: WorkshopContentState) -> MCPObject {
        let failure: Any = state.failure.map { failure in
            ["revision": failure.revision, "message": failure.message] as MCPObject
        } ?? NSNull()
        return [
            "publishedFileId": String(state.fileId),
            "status": state.status.rawValue,
            "subscribed": state.subscribed,
            "isReady": state.isReady,
            "hasReadyContent": state.hasReadyContent,
            "isDownloading": state.isDownloading,
            "wantedRevision": state.wantedRevision ?? NSNull(),
            "readyRevision": state.readyRevision ?? NSNull(),
            "failure": failure,
        ]
    }

    private static func workshopSubscriptionResult(fileId: UInt64, state: WorkshopContentState,
                                                   target: MCPTarget) -> MCPObject {
        [
            "publishedFileId": String(fileId),
            "uri": target.uri,
            "subscribed": state.subscribed,
            "status": state.status.rawValue,
            "contentState": workshopContentData(state),
        ]
    }

    private static func workshopItemURI(_ target: MCPTarget, _ fileId: UInt64) -> String {
        MCPTarget.uri(.workshopItem, Array(target.ids.prefix(3)) + [String(fileId)])
    }

    private static func workshopContentURI(_ target: MCPTarget, _ fileId: UInt64) -> String {
        MCPTarget.uri(.workshopContent, Array(target.ids.prefix(3)) + [String(fileId)])
    }

    // MARK: Arguments and failures

    private static func workshopPage(_ raw: Any?, fallback: UInt32 = 1) throws -> UInt32 {
        guard let raw else { return fallback }
        let number: Int?
        if let string = raw as? String {
            number = Int(string)
        } else if raw is Bool {
            number = nil
        } else if let value = raw as? NSNumber {
            number = value.intValue
        } else if let value = raw as? Int {
            number = value
        } else {
            number = nil
        }
        guard let number, number >= 1, number <= Int(UInt32.max) else {
            throw MCPFailure.invalid("page must be a positive integer")
        }
        return UInt32(number)
    }

    private static func workshopFailure(_ error: Error) -> MCPFailure {
        if let failure = error as? MCPFailure { return failure }
        if let workshop = error as? WorkshopError {
            switch workshop {
            case .notFound:
                return .notFound(WorkshopModel.message(workshop))
            case .unavailable, .stale, .storage:
                return .unavailable(WorkshopModel.message(workshop))
            case .notSubscribed, .busy, .alreadyReady:
                return .invalid(WorkshopModel.message(workshop))
            }
        }
        return .unavailable(SteamModel.message(error))
    }
}
