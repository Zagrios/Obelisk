import CoreFoundation
import Foundation

/// The MCP resources of Obelisk's storefront accounts: stores, their accounts,
/// one account, and the social surface reached through it. Each reads the same
/// live models the window reads and calls their existing operations.
@MainActor
extension AppModel {
    func mcpStore(_ target: MCPTarget) async throws -> MCPNode {
        switch target.area {
        case .stores:
            return try mcpStoresNode(target)
        case .store:
            return try mcpStorefrontNode(target)
        case .accounts:
            return try mcpAccountsNode(target)
        case .account:
            return try mcpAccountSurfaceNode(target)
        case .friends:
            return try mcpFriendsNode(target)
        case .chat:
            return try mcpChatNode(target)
        default:
            throw MCPFailure.notFound("Target \(target.uri) is outside the storefront subtree")
        }
    }
}

// MARK: - JSON and arguments

@MainActor
enum MCPStoresJSON {
    static func set(_ key: String, _ value: Any?, in data: inout MCPObject) {
        if let value { data[key] = value }
    }

    /// Counts and epoch seconds stay inside JSON's exact integer range.
    static func epoch(_ value: UInt64) -> Int64 { Int64(clamping: value) }
}

@MainActor
enum MCPStoresSchema {
    static let string: MCPObject = ["type": "string"]
    static let boolean: MCPObject = ["type": "boolean"]
    static func enumeration(_ values: [String]) -> MCPObject {
        ["type": "string", "enum": values]
    }
}

@MainActor
struct MCPStoresArguments {
    let values: MCPObject

    init(_ values: MCPObject = [:]) { self.values = values }

    func has(_ key: String) -> Bool {
        guard let value = values[key] else { return false }
        return !(value is NSNull)
    }

    func string(_ key: String) throws -> String? {
        guard let raw = values[key], !(raw is NSNull) else { return nil }
        guard let string = raw as? String else { throw MCPFailure.invalid("\(key) must be a string") }
        return string
    }

    func requiredString(_ key: String) throws -> String {
        guard let value = try string(key), !value.isEmpty else {
            throw MCPFailure.invalid("\(key) is required")
        }
        return value
    }

    private static func isBoolean(_ value: Any) -> Bool {
        if type(of: value) == Bool.self { return true }
        guard let number = value as? NSNumber else { return false }
        return CFGetTypeID(number) == CFBooleanGetTypeID()
    }

    func bool(_ key: String) throws -> Bool? {
        guard has(key), let raw = values[key] else { return nil }
        guard Self.isBoolean(raw), let value = raw as? Bool else {
            throw MCPFailure.invalid("\(key) must be a boolean")
        }
        return value
    }
}

// MARK: - Storefront model surface

/// The parts of a web storefront account, Epic, GOG and Xbox alike, that the
/// MCP surface reads or drives. They forward to the existing model operations.
@MainActor
protocol MCPStoresWebSurface: AnyObject {
    var mcpIsConnected: Bool { get }
    var mcpIsRestoring: Bool { get }
    var mcpIsConnecting: Bool { get }
    var mcpIsLoadingGames: Bool { get }
    var mcpIsSigningOut: Bool { get }
    var mcpCanRetryRestore: Bool { get }
    var mcpRememberSession: Bool { get set }
    var mcpAvatarUrl: URL? { get }
    var mcpOnlineStatus: OnlineStatusChoice? { get }
    var mcpVoileUpdate: VoileUpdateOffer? { get }
    var mcpRosettaInstalling: Bool { get }
    var mcpRosettaInstallationFailed: Bool { get }
    var mcpCloudQuestion: CloudQuestion? { get }
    var mcpCloudGame: String? { get }
    var mcpCloudWorking: Bool { get }
    var mcpCloudCanLaunchAnyway: Bool { get }
    var mcpCloudMessage: String { get }
    func mcpSignIn()
    func mcpCancelSignIn()
    func mcpRetryRestore()
    func mcpRefresh()
    func mcpRetryFriends()
    func mcpOpenFriends()
    func mcpStorePage() async -> WebPageStart
}

extension WebAccountModel: MCPStoresWebSurface {
    var mcpIsConnected: Bool { isConnected }
    var mcpIsRestoring: Bool { isRestoring }
    var mcpIsConnecting: Bool { isConnecting }
    var mcpIsLoadingGames: Bool { isLoadingGames }
    var mcpIsSigningOut: Bool { isSigningOut }
    var mcpCanRetryRestore: Bool { canRetryRestore }
    var mcpRememberSession: Bool {
        get { rememberSession }
        set { rememberSession = newValue }
    }
    var mcpAvatarUrl: URL? { avatarURL }
    var mcpOnlineStatus: OnlineStatusChoice? { onlineStatus }
    var mcpVoileUpdate: VoileUpdateOffer? { gameSessions.voileUpdate }
    var mcpRosettaInstalling: Bool { rosetta.isInstalling }
    var mcpRosettaInstallationFailed: Bool { rosetta.installationFailed }
    var mcpCloudQuestion: CloudQuestion? { cloud.question }
    var mcpCloudGame: String? { cloud.promptGame }
    var mcpCloudWorking: Bool { cloud.promptWorking }
    var mcpCloudCanLaunchAnyway: Bool { cloud.canLaunchAnyway }
    var mcpCloudMessage: String { cloud.promptMessage }
    func mcpSignIn() { signIn() }
    func mcpCancelSignIn() { cancelSignIn() }
    func mcpRetryRestore() { retryRestore() }
    func mcpRefresh() { refresh() }
    func mcpRetryFriends() { retryFriends() }
    func mcpOpenFriends() { openFriends() }
    func mcpStorePage() async -> WebPageStart { await storePage() }
}

@MainActor
func mcpStoresWeb(_ account: any StorefrontAccount) -> (any MCPStoresWebSurface)? {
    account as? any MCPStoresWebSurface
}

@MainActor
func mcpStoresIsConnected(_ account: any StorefrontAccount) -> Bool {
    if let steam = account as? SteamModel { return steam.isConnected }
    return mcpStoresWeb(account)?.mcpIsConnected ?? false
}

@MainActor
func mcpStoresIsRestoring(_ account: any StorefrontAccount) -> Bool {
    if let steam = account as? SteamModel { return steam.isRestoring }
    return mcpStoresWeb(account)?.mcpIsRestoring ?? false
}

@MainActor
func mcpStoresIsConnecting(_ account: any StorefrontAccount) -> Bool {
    if let steam = account as? SteamModel { return steam.isConnecting }
    return mcpStoresWeb(account)?.mcpIsConnecting ?? false
}

@MainActor
func mcpStoresIsLoadingGames(_ account: any StorefrontAccount) -> Bool {
    if let steam = account as? SteamModel { return steam.isLoadingGames }
    return mcpStoresWeb(account)?.mcpIsLoadingGames ?? false
}

@MainActor
func mcpStoresAvatarUrl(_ account: any StorefrontAccount) -> URL? {
    if let steam = account as? SteamModel { return steam.avatarURL }
    return mcpStoresWeb(account)?.mcpAvatarUrl
}

@MainActor
func mcpStoresRememberSession(_ account: any StorefrontAccount) -> Bool {
    if let steam = account as? SteamModel { return steam.rememberSession }
    return mcpStoresWeb(account)?.mcpRememberSession ?? true
}

@MainActor
func mcpStoresOnlineStatusChoice(_ account: any StorefrontAccount) -> OnlineStatusChoice? {
    if let steam = account as? SteamModel { return steam.onlineStatus }
    return mcpStoresWeb(account)?.mcpOnlineStatus
}

@MainActor
func mcpStoresFriendsSupported(_ account: any StorefrontAccount) -> Bool {
    account.slot.section == .steam || account.slot.section == .epic
}

@MainActor
func mcpStoresIsSteam(_ account: any StorefrontAccount) -> Bool {
    account is SteamModel
}

@MainActor
func mcpStoresStoreSection(_ target: MCPTarget, identityCount: Int) throws -> LibrarySection {
    guard target.ids.count == identityCount else {
        throw MCPFailure.invalid("Invalid identity for \(target.area.rawValue)")
    }
    if identityCount > 0 {
        guard let section = LibrarySection(rawValue: target.ids[0]), section.isStorefront else {
            throw MCPFailure.notFound("Unknown storefront")
        }
        return section
    }
    return .home
}

@MainActor
func mcpStoresOpenFriends(_ account: any StorefrontAccount) -> Bool {
    if let steam = account as? SteamModel {
        guard steam.friends != nil else { return false }
        steam.openFriends()
        return true
    }
    if let epic = account as? EpicModel {
        guard epic.friends != nil else { return false }
        epic.openFriends()
        return true
    }
    return false
}

private func mcpStoresPromptKind(_ kind: AccountPrompt.Kind) -> String {
    switch kind {
    case .voile: "voile"
    case .rosetta: "rosetta"
    case .cloud: "cloud"
    }
}

private func mcpStoresCloudQuestionKind(_ kind: CloudQuestionKind) -> String {
    switch kind {
    case .conflict: "conflict"
    case .failed: "failed"
    }
}

private func mcpStoresCloudChoiceString(_ choice: CloudChoice) -> String {
    switch choice {
    case .retry: "retry"
    case .cancel: "cancel"
    case .launchAnyway: "launchAnyway"
    case .local: "local"
    case .cloud: "cloud"
    }
}

func mcpStoresOnlineStatusString(_ status: OnlineStatus) -> String {
    switch status {
    case .online: "online"
    case .away: "away"
    case .invisible: "invisible"
    }
}

private func mcpStoresOnlineStatus(from raw: String) -> OnlineStatus? {
    switch raw {
    case "online": .online
    case "away": .away
    case "invisible": .invisible
    default: nil
    }
}

func mcpStoresGuardKindString(_ kind: SteamGuardKind) -> String {
    switch kind {
    case .none: "none"
    case .emailCode: "emailCode"
    case .deviceCode: "deviceCode"
    case .deviceConfirmation: "deviceConfirmation"
    case .emailConfirmation: "emailConfirmation"
    case .machineToken: "machineToken"
    case .unknown: "unknown"
    }
}

private func mcpStoresCodeGuardKind(from raw: String) -> SteamGuardKind? {
    switch raw {
    case "emailCode": .emailCode
    case "deviceCode": .deviceCode
    default: nil
    }
}

@MainActor
private func mcpStoresProfile(_ account: any StorefrontAccount) -> MCPObject {
    var profile: MCPObject = [:]
    MCPStoresJSON.set("name", account.accountName, in: &profile)
    MCPStoresJSON.set("accountId", account.accountID, in: &profile)
    MCPStoresJSON.set("avatarUrl", mcpStoresAvatarUrl(account)?.absoluteString, in: &profile)
    return profile
}

@MainActor
private func mcpStoresState(_ account: any StorefrontAccount) -> MCPObject {
    let web = mcpStoresWeb(account)
    let signingOut = web?.mcpIsSigningOut ?? false
    let canRetryRestore = web?.mcpCanRetryRestore ?? false
    var state: MCPObject = [
        "connected": mcpStoresIsConnected(account),
        "restoring": mcpStoresIsRestoring(account),
        "connecting": mcpStoresIsConnecting(account),
        "loadingGames": mcpStoresIsLoadingGames(account),
        "signingOut": signingOut,
        "canRetryRestore": canRetryRestore,
        "vacant": account.isVacant,
        "showsLibrary": account.showsLibrary,
        "rememberSession": mcpStoresRememberSession(account),
        "fetchingFirstGames": account.isFetchingFirstGames,
    ]
    if let steam = account as? SteamModel {
        state["isCredentialChallenge"] = steam.isCredentialChallenge
        state["isSubmittingCredentials"] = steam.isSubmittingCredentials
        state["isSubmittingGuard"] = steam.isSubmittingGuard
        state["guardKind"] = mcpStoresGuardKindString(steam.guardKind)
        if steam.qrURL != nil { state["qrAvailable"] = true }
    }
    return state
}

@MainActor
private func mcpStoresSignInState(_ account: any StorefrontAccount) -> MCPObject {
    var state: MCPObject = [
        "connected": mcpStoresIsConnected(account),
        "restoring": mcpStoresIsRestoring(account),
        "connecting": mcpStoresIsConnecting(account),
    ]
    if let steam = account as? SteamModel {
        state["methods"] = ["qr", "credentials"]
        state["isCredentialChallenge"] = steam.isCredentialChallenge
        state["isSubmittingCredentials"] = steam.isSubmittingCredentials
        state["isSubmittingGuard"] = steam.isSubmittingGuard
        state["guardKind"] = mcpStoresGuardKindString(steam.guardKind)
        if steam.qrURL != nil { state["qrAvailable"] = true }
        MCPStoresJSON.set("qrError", steam.qrError, in: &state)
        if let challenge = steam.challenge {
            var summary: MCPObject = [
                "remoteInteraction": challenge.remoteInteraction,
                "pollIntervalMs": Int(challenge.pollIntervalMs),
                "confirmations": challenge.confirmations.map {
                    ["kind": mcpStoresGuardKindString($0.kind)] as MCPObject
                },
            ]
            if challenge.qrUrl != nil { summary["qrAvailable"] = true }
            state["challenge"] = summary
        }
    } else if let web = mcpStoresWeb(account) {
        state["methods"] = ["oauth"]
        state["signingOut"] = web.mcpIsSigningOut
        state["canRetryRestore"] = web.mcpCanRetryRestore
    }
    MCPStoresJSON.set("errorMessage", account.errorMessage, in: &state)
    return state
}

@MainActor
private func mcpStoresPrompt(_ account: any StorefrontAccount) -> MCPObject? {
    guard let kind = account.pendingPrompt else { return nil }
    var data: MCPObject = ["kind": mcpStoresPromptKind(kind)]
    let voile: VoileUpdateOffer?
    let rosettaInstalling: Bool
    let rosettaFailed: Bool
    let cloud: CloudQuestion?
    let cloudGame: String?
    let cloudWorking: Bool
    let cloudCanLaunchAnyway: Bool
    let cloudMessage: String
    if let steam = account as? SteamModel {
        voile = steam.gameSessions.voileUpdate
        rosettaInstalling = steam.rosetta.isInstalling
        rosettaFailed = steam.rosetta.installationFailed
        cloud = steam.cloud.question
        cloudGame = steam.cloud.promptGame.map(String.init)
        cloudWorking = steam.cloud.promptWorking
        cloudCanLaunchAnyway = steam.cloud.canLaunchAnyway
        cloudMessage = steam.cloud.promptMessage
    } else if let web = mcpStoresWeb(account) {
        voile = web.mcpVoileUpdate
        rosettaInstalling = web.mcpRosettaInstalling
        rosettaFailed = web.mcpRosettaInstallationFailed
        cloud = web.mcpCloudQuestion
        cloudGame = web.mcpCloudGame
        cloudWorking = web.mcpCloudWorking
        cloudCanLaunchAnyway = web.mcpCloudCanLaunchAnyway
        cloudMessage = web.mcpCloudMessage
    } else {
        return data
    }
    if let voile {
        data["version"] = voile.version
        data["required"] = voile.required
    }
    data["rosettaInstalling"] = rosettaInstalling
    data["rosettaInstallationFailed"] = rosettaFailed
    if let cloud {
        var question: MCPObject = [
            "kind": mcpStoresCloudQuestionKind(cloud.kind),
            "choices": cloud.choices.map(mcpStoresCloudChoiceString),
        ]
        MCPStoresJSON.set("error", cloud.error.map(L10n.message), in: &question)
        MCPStoresJSON.set("gameId", cloudGame, in: &question)
        question["working"] = cloudWorking
        question["canLaunchAnyway"] = cloudCanLaunchAnyway
        question["message"] = L10n.message(cloudMessage)
        data["cloud"] = question
    }
    return data
}

// MARK: - Store and account resources

@MainActor
private extension AppModel {
    func mcpStoresNode(_ target: MCPTarget) throws -> MCPNode {
        guard target.ids.isEmpty else { throw MCPFailure.invalid("The stores collection takes no identity") }
        let stores: [MCPObject] = LibrarySection.storefronts.map { section in
            let store = section.rawValue
            let accounts = (try? mcpAccounts(store)) ?? []
            var item: MCPObject = [
                "id": store,
                "name": section.storeTitle,
                "uri": target.child(.store, store),
                "accounts": target.child(.accounts, store),
                "accountCount": accounts.count,
                "signedInCount": accounts.filter { $0.accountID != nil }.count,
            ]
            if let selected = accounts.first(where: { selection == $0.tab }) {
                item["selectedAccount"] = MCPTarget.uri(.account, mcpIDs(selected))
            }
            return item
        }
        return MCPNode(["stores": stores, "storeCount": stores.count, "uri": target.uri])
    }

    func mcpStorefrontNode(_ target: MCPTarget) throws -> MCPNode {
        let section = try mcpStoresStoreSection(target, identityCount: 1)
        let store = section.rawValue
        let accounts = try mcpAccounts(store)
        var data: MCPObject = [
            "id": store,
            "name": section.storeTitle,
            "uri": target.uri,
            "accounts": target.child(.accounts),
            "accountCount": accounts.count,
            "signedInCount": accounts.filter { $0.accountID != nil }.count,
        ]
        if let selected = accounts.first(where: { selection == $0.tab }) {
            data["selectedAccount"] = target.child(.account, mcpIDs(selected)[1])
        }
        return MCPNode(data)
    }

    func mcpAccountsNode(_ target: MCPTarget) throws -> MCPNode {
        let section = try mcpStoresStoreSection(target, identityCount: 1)
        let store = section.rawValue
        let accounts = try mcpAccounts(store)
        let summaries: [MCPObject] = accounts.map { account in
            var item = mcpStoresAccountSummary(account)
            item["uri"] = target.child(.account, mcpIDs(account)[1])
            return item
        }
        var data: MCPObject = [
            "store": store,
            "name": section.storeTitle,
            "uri": target.uri,
            "accounts": summaries,
            "accountCount": accounts.count,
            "signedInCount": accounts.filter { $0.accountID != nil }.count,
        ]
        if let selected = accounts.first(where: { selection == $0.tab }) {
            data["selectedAccount"] = target.child(.account, mcpIDs(selected)[1])
        }
        var actions: [MCPAction] = [
            MCPAction("add", L10n.string("ui.account.add_another")) { _ in
                self.addAccount(to: section)
                guard let slot = self.selection.slot,
                      let account = try self.mcpAccounts(store).first(where: { $0.slot == slot }) else {
                    throw MCPFailure.unavailable("No account became selected")
                }
                return ["status": "added", "store": store, "account": self.mcpStoresAccountURI(account),
                        "slot": slot.id]
            },
            MCPAction("select", L10n.string("mcp.accounts.select"),
                      properties: ["account": MCPStoresSchema.string], required: ["account"]) { arguments in
                let input = MCPStoresArguments(arguments)
                let id = try input.requiredString("account")
                guard let account = try self.mcpAccounts(store).first(where: { self.mcpIDs($0)[1] == id }) else {
                    throw MCPFailure.notFound("This account is not part of this storefront")
                }
                self.show(account.tab)
                return ["status": "selected", "store": store, "account": self.mcpStoresAccountURI(account),
                        "slot": account.slot.id]
            },
            MCPAction("remove", L10n.string("mcp.accounts.remove"),
                      properties: ["account": MCPStoresSchema.string], required: ["account"]) { arguments in
                let input = MCPStoresArguments(arguments)
                let id = try input.requiredString("account")
                let existing = try self.mcpAccounts(store)
                guard let account = existing.first(where: { self.mcpIDs($0)[1] == id }) else {
                    throw MCPFailure.notFound("This account is not part of this storefront")
                }
                let removed = existing.count > 1
                self.signOut(account)
                var result: MCPObject = ["status": removed ? "removed" : "signedOut", "store": store,
                                         "removed": removed, "accounts": target.uri]
                if !removed {
                    result["account"] = self.mcpStoresAccountURI(account)
                    result["slot"] = account.slot.id
                }
                return result
            },
        ]
        if accounts.contains(where: { mcpStoresIsConnected($0) }) {
            actions.append(MCPAction("refresh", L10n.string("mcp.accounts.refresh")) { _ in
                let accounts = try self.mcpAccounts(store)
                guard !accounts.isEmpty else { throw MCPFailure.unavailable("This storefront has no accounts") }
                for account in accounts where mcpStoresIsConnected(account) { account.refresh() }
                return ["status": "requested", "store": store, "accountCount": accounts.count]
            })
        }
        return MCPNode(data, actions: actions)
    }

    func mcpStoresAccountSummary(_ account: any StorefrontAccount) -> MCPObject {
        let ids = mcpIDs(account)
        let store = account.slot.section.rawValue
        var data: MCPObject = [
            "id": ids[1],
            "store": store,
            "slot": account.slot.id,
            "uri": mcpStoresAccountURI(account),
            "signedIn": account.accountID != nil,
            "isVacant": account.isVacant,
            "isConnected": mcpStoresIsConnected(account),
            "selected": selection == account.tab,
            "standing": mcpStoresStanding(account),
            "library": mcpStoresLibraryURI(account),
            "friends": mcpStoresFriendsURI(account),
        ]
        MCPStoresJSON.set("accountId", account.accountID, in: &data)
        MCPStoresJSON.set("name", mcpStoresAccountName(account), in: &data)
        MCPStoresJSON.set("avatarUrl", mcpStoresAvatarUrl(account)?.absoluteString, in: &data)
        MCPStoresJSON.set("errorMessage", account.errorMessage, in: &data)
        MCPStoresJSON.set("storageWarning", account.storageWarning, in: &data)
        if let prompt = account.pendingPrompt {
            data["pendingPrompt"] = mcpStoresPromptKind(prompt)
        }
        return data
    }

    func mcpStoresAccountName(_ account: any StorefrontAccount) -> String? {
        if let name = account.accountName, !name.isEmpty { return name }
        guard let listing = accounts(of: account.slot.section),
              let name = listing.rememberedName(of: account.slot), !name.isEmpty else { return nil }
        return name
    }

    func mcpStoresAccountURI(_ account: any StorefrontAccount) -> String {
        MCPTarget.uri(.account, mcpIDs(account))
    }

    func mcpStoresFriendsURI(_ account: any StorefrontAccount) -> String {
        MCPTarget.uri(.friends, mcpIDs(account))
    }

    func mcpStoresLibraryURI(_ account: any StorefrontAccount) -> String {
        MCPTarget.uri(.library, mcpIDs(account))
    }

    func mcpStoresStanding(_ account: any StorefrontAccount) -> MCPObject {
        switch standing(of: account.slot) {
        case .signedIn(let accountName, let avatarURL, let games, let installed):
            var data: MCPObject = ["kind": "signedIn", "games": games, "installed": installed]
            MCPStoresJSON.set("account", accountName, in: &data)
            MCPStoresJSON.set("avatarUrl", avatarURL?.absoluteString, in: &data)
            return data
        case .restoring:
            return ["kind": "restoring"]
        case .signedOut(let connecting):
            return ["kind": "signedOut", "connecting": connecting]
        }
    }

    func mcpAccountSurfaceNode(_ target: MCPTarget) throws -> MCPNode {
        guard target.ids.count == 2 else { throw MCPFailure.invalid("Invalid account identity") }
        let account = try mcpAccount(target)
        let ids = mcpIDs(account)
        let store = account.slot.section.rawValue
        var data = mcpStoresAccountSummary(account)
        data["uri"] = target.uri
        data["storeUri"] = MCPTarget.uri(.store, [store])
        data["accounts"] = MCPTarget.uri(.accounts, [store])
        data["state"] = mcpStoresState(account)
        data["profile"] = mcpStoresProfile(account)
        data["signIn"] = mcpStoresSignInState(account)
        data["friendsPresented"] = account.isFriendsPresented
        data["friendsSupported"] = mcpStoresFriendsSupported(account)
        data["chatSupported"] = mcpStoresIsSteam(account)
        if let steam = account as? SteamModel {
            data["unreadMessages"] = steam.chat.totalUnread
        }
        if let status = mcpStoresOnlineStatusChoice(account)?.status {
            data["onlineStatus"] = mcpStoresOnlineStatusString(status)
            data["onlineStatusOptions"] = ["online", "away", "invisible"]
        }
        if let prompt = mcpStoresPrompt(account) { data["prompt"] = prompt }
        return MCPNode(data, actions: mcpAccountSurfaceActions(account, ids: ids))
    }

    func mcpAccountSurfaceActions(_ account: any StorefrontAccount, ids: [String]) -> [MCPAction] {
        let store = account.slot.section.rawValue
        let accountId = ids[1]
        var actions: [MCPAction] = []

        actions.append(MCPAction("select", L10n.string("mcp.account.select")) { _ in
            self.show(account.tab)
            return ["status": "selected", "store": store, "account": accountId, "slot": account.slot.id]
        })

        if let steam = account as? SteamModel {
            actions.append(contentsOf: mcpStoresSteamSignInActions(steam, store: store, accountId: accountId))
        } else if let web = mcpStoresWeb(account) {
            actions.append(contentsOf: mcpStoresWebSignInActions(web, store: store, accountId: accountId))
        }

        let connected = mcpStoresIsConnected(account)
        if connected && !mcpStoresIsLoadingGames(account) {
            actions.append(MCPAction("refresh", L10n.string("mcp.account.refresh")) { _ in
                guard mcpStoresIsConnected(account), !mcpStoresIsLoadingGames(account) else {
                    throw MCPFailure.unavailable("The account cannot refresh while it is signed out or its library loads")
                }
                if let steam = account as? SteamModel { steam.refresh() }
                else { mcpStoresWeb(account)?.mcpRefresh() }
                return ["status": "requested", "store": store, "account": accountId]
            })
        }

        let reconnectAvailable: Bool
        if let steam = account as? SteamModel {
            reconnectAvailable = steam.isConnected
        } else if let web = mcpStoresWeb(account) {
            reconnectAvailable = web.mcpCanRetryRestore
                || (web.mcpIsConnected && mcpStoresFriendsSupported(account) && account.friends != nil)
        } else {
            reconnectAvailable = false
        }
        if reconnectAvailable {
            actions.append(MCPAction("reconnect", L10n.string("mcp.account.reconnect")) { _ in
                if let steam = account as? SteamModel {
                    guard steam.isConnected else { throw MCPFailure.unavailable("This account is not signed in") }
                    steam.retryFriends()
                } else if let web = mcpStoresWeb(account) {
                    if web.mcpCanRetryRestore {
                        web.mcpRetryRestore()
                    } else if web.mcpIsConnected, mcpStoresFriendsSupported(account), account.friends != nil {
                        web.mcpRetryFriends()
                    } else {
                        throw MCPFailure.unavailable("This account has no connection to reconnect")
                    }
                }
                return ["status": "requested", "store": store, "account": accountId]
            })
        }

        if account.friends != nil && mcpStoresFriendsSupported(account) {
            actions.append(MCPAction("openFriends", L10n.string("mcp.account.openFriends")) { _ in
                guard mcpStoresOpenFriends(account) else {
                    throw MCPFailure.unavailable(L10n.string("ui.friends.unavailable"))
                }
                return ["status": "opened", "store": store, "account": accountId,
                        "friends": self.mcpStoresFriendsURI(account)]
            })
        }

        if account.showsLibrary {
            actions.append(MCPAction("openStore", L10n.string("ui.store.openStore", account.slot.section.storeTitle)) { _ in
                guard account.showsLibrary else {
                    throw MCPFailure.unavailable("This account has no storefront view to open")
                }
                let section = account.slot.section
                if let steam = account as? SteamModel {
                    self.presentedStore = StorePresentation(section: section) { await steam.storePage() }
                } else if let web = mcpStoresWeb(account) {
                    self.presentedStore = StorePresentation(section: section) { await web.mcpStorePage() }
                } else {
                    throw MCPFailure.unavailable("This storefront has no store page")
                }
                return ["status": "requested", "store": store, "account": accountId]
            })
        }

        if let choice = mcpStoresOnlineStatusChoice(account), account.showsLibrary {
            actions.append(MCPAction(
                "setOnlineStatus", L10n.string("mcp.account.setOnlineStatus"),
                properties: ["status": MCPStoresSchema.enumeration(["online", "away", "invisible"])],
                required: ["status"]
            ) { arguments in
                let input = MCPStoresArguments(arguments)
                let raw = try input.requiredString("status")
                guard let status = mcpStoresOnlineStatus(from: raw) else {
                    throw MCPFailure.invalid("Unknown online status")
                }
                choice.choose(status)
                return ["status": "updated", "store": store, "account": accountId, "onlineStatus": raw]
            })
        }

        actions.append(MCPAction(
            "setRememberSession", L10n.string("ui.account.remember_me"),
            properties: ["enabled": MCPStoresSchema.boolean], required: ["enabled"]
        ) { arguments in
            let input = MCPStoresArguments(arguments)
            guard let enabled = try input.bool("enabled") else {
                throw MCPFailure.invalid("enabled is required")
            }
            if let steam = account as? SteamModel {
                steam.rememberSession = enabled
            } else if let web = mcpStoresWeb(account) {
                web.mcpRememberSession = enabled
            } else {
                throw MCPFailure.unavailable("This account cannot remember its session")
            }
            return ["status": "updated", "store": store, "account": accountId, "rememberSession": enabled]
        })

        if account.errorMessage != nil {
            actions.append(MCPAction("dismissError", L10n.string("mcp.account.dismissError")) { _ in
                account.errorMessage = nil
                return ["status": "dismissed", "store": store, "account": accountId]
            })
        }
        if account.storageWarning != nil {
            actions.append(MCPAction("dismissStorageWarning", L10n.string("mcp.account.dismissStorageWarning")) { _ in
                account.storageWarning = nil
                return ["status": "dismissed", "store": store, "account": accountId]
            })
        }

        actions.append(MCPAction("signOut", L10n.string("ui.account.sign_out")) { _ in
            let storeAccounts = try self.mcpAccounts(store)
            let removed = storeAccounts.count > 1
            self.signOut(account)
            var result: MCPObject = ["status": "signedOut", "store": store, "removed": removed,
                                     "accounts": MCPTarget.uri(.accounts, [store])]
            if !removed {
                result["account"] = self.mcpStoresAccountURI(account)
                result["slot"] = account.slot.id
            }
            return result
        })

        return actions
    }

    func mcpStoresSteamSignInActions(_ steam: SteamModel, store: String, accountId: String) -> [MCPAction] {
        var actions: [MCPAction] = []
        let idle = !steam.isConnected && !steam.isRestoring && !steam.isConnecting
        if idle {
            if !steam.isCredentialChallenge && !steam.isSubmittingCredentials {
                actions.append(MCPAction(
                    "signIn", L10n.string("ui.account.sign_in"),
                    properties: [
                        "method": MCPStoresSchema.enumeration(["qr", "credentials"]),
                        "account": MCPStoresSchema.string,
                        "password": MCPStoresSchema.string,
                    ]
                ) { arguments in
                    let input = MCPStoresArguments(arguments)
                    let rawMethod = try input.string("method")
                        ?? ((input.has("account") || input.has("password")) ? "credentials" : "qr")
                    guard !steam.isConnected, !steam.isRestoring, !steam.isConnecting else {
                        throw MCPFailure.unavailable("Steam cannot begin a sign-in while another runs or the account is signed in")
                    }
                    switch rawMethod {
                    case "qr":
                        steam.beginQR()
                        return ["status": "requested", "store": store, "account": accountId, "method": "qr"]
                    case "credentials":
                        guard !steam.isSubmittingCredentials else {
                            throw MCPFailure.unavailable("Steam is already submitting credentials")
                        }
                        let accountName = try input.requiredString("account")
                            .trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !accountName.isEmpty else { throw MCPFailure.invalid("account is required") }
                        let password = try input.requiredString("password")
                        guard !password.isEmpty else { throw MCPFailure.invalid("password is required") }
                        steam.signIn(account: accountName, password: password)
                        return ["status": "requested", "store": store, "account": accountId, "method": "credentials"]
                    default:
                        throw MCPFailure.invalid("Unknown sign-in method")
                    }
                })
            }
            actions.append(MCPAction("beginQR", L10n.string("mcp.account.beginQR")) { _ in
                guard !steam.isConnected, !steam.isRestoring, !steam.isConnecting else {
                    throw MCPFailure.unavailable("Steam cannot show a QR code while signed in, restoring or connecting")
                }
                steam.beginQR()
                return ["status": "requested", "store": store, "account": accountId, "method": "qr"]
            })
        }
        let challenge = steam.challenge
        let hasCodeMethod = challenge?.confirmations.contains(where: { $0.kind == .emailCode || $0.kind == .deviceCode }) ?? false
        if steam.isCredentialChallenge && !steam.isSubmittingCredentials && challenge != nil && hasCodeMethod {
            actions.append(MCPAction(
                "submitGuard", L10n.string("ui.steam.guard_verify_code"),
                properties: ["code": MCPStoresSchema.string,
                             "kind": MCPStoresSchema.enumeration(["emailCode", "deviceCode"])],
                required: ["code"]
            ) { arguments in
                let input = MCPStoresArguments(arguments)
                let code = try input.requiredString("code").trimmingCharacters(in: .whitespacesAndNewlines)
                guard !code.isEmpty else { throw MCPFailure.invalid("code is required") }
                guard !steam.isConnected, steam.isCredentialChallenge, !steam.isSubmittingCredentials,
                      !steam.isSubmittingGuard, let challenge = steam.challenge else {
                    throw MCPFailure.unavailable("Steam Guard is not waiting for a code")
                }
                let requestedKind = try input.string("kind").map { raw -> SteamGuardKind in
                    guard let kind = mcpStoresCodeGuardKind(from: raw) else {
                        throw MCPFailure.invalid("Unknown Steam Guard method")
                    }
                    return kind
                }
                let kind: SteamGuardKind
                if let requestedKind {
                    kind = requestedKind
                } else if steam.guardKind == .emailCode || steam.guardKind == .deviceCode {
                    kind = steam.guardKind
                } else if let available = challenge.confirmations.first(where: {
                    $0.kind == .emailCode || $0.kind == .deviceCode
                })?.kind {
                    kind = available
                } else {
                    throw MCPFailure.unavailable("Steam Guard is not asking for a code")
                }
                steam.guardKind = kind
                steam.submitGuard(code)
                return ["status": "submitted", "store": store, "account": accountId,
                        "guardKind": mcpStoresGuardKindString(kind)]
            })
        }
        return actions
    }

    func mcpStoresWebSignInActions(_ web: any MCPStoresWebSurface, store: String,
                                   accountId: String) -> [MCPAction] {
        var actions: [MCPAction] = []
        let idle = !web.mcpIsConnected && !web.mcpIsRestoring && !web.mcpIsConnecting && !web.mcpIsSigningOut
        if idle {
            actions.append(MCPAction("signIn", L10n.string("ui.account.sign_in")) { _ in
                guard !web.mcpIsConnected, !web.mcpIsRestoring, !web.mcpIsConnecting, !web.mcpIsSigningOut else {
                    throw MCPFailure.unavailable("This account cannot begin a sign-in while another runs or it is signed in")
                }
                web.mcpSignIn()
                return ["status": "requested", "store": store, "account": accountId, "method": "oauth"]
            })
        }
        if web.mcpIsConnecting || web.mcpIsRestoring {
            actions.append(MCPAction("cancelSignIn", L10n.string("ui.common.cancel")) { _ in
                guard !web.mcpIsSigningOut, web.mcpIsConnecting || web.mcpIsRestoring else {
                    throw MCPFailure.unavailable("No sign-in or restoration is running")
                }
                web.mcpCancelSignIn()
                return ["status": "cancelled", "store": store, "account": accountId]
            })
        }
        if web.mcpCanRetryRestore {
            actions.append(MCPAction("retryRestore", L10n.string("ui.account.retry_saved_session")) { _ in
                guard web.mcpCanRetryRestore else {
                    throw MCPFailure.unavailable("No saved session is waiting to retry")
                }
                web.mcpRetryRestore()
                return ["status": "requested", "store": store, "account": accountId]
            })
        }
        return actions
    }
}
