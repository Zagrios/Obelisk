import Foundation

/// Who answers a Rosetta prompt for one launch, and whether its native
/// installer is already working.
@MainActor
struct MCPRuntimeRosettaAccess {
    let present: @MainActor () -> Bool
    let installing: @MainActor () -> Bool
    let failed: @MainActor () -> Bool
    let install: @MainActor () throws -> Void
    let cancel: @MainActor () throws -> Void
}

/// The actions one session handle can offer, each already checking the live
/// session before it reaches Rust.
@MainActor
struct MCPRuntimeSessionActions {
    let quit: (@MainActor () async throws -> Void)?
    let forceQuit: (@MainActor () async throws -> Void)?
    let stop: (@MainActor () async throws -> Void)?
    let answerVoileUpdate: (@MainActor (VoileUpdateAnswer) throws -> Void)?
    let installRosetta: (@MainActor () throws -> Void)?
    let cancelRosetta: (@MainActor () throws -> Void)?
    let answerCloud: (@MainActor (CloudChoice) throws -> Void)?
    let cancelCloudSync: (@MainActor () throws -> Void)?
    let acceptInvite: (@MainActor (SteamReceivedInvite) async throws -> Void)?
    let dismissInvite: (@MainActor (SteamReceivedInvite) throws -> Void)?
    let answerPurchase: (@MainActor (Bool, UInt64) async throws -> Void)?
}

/// One active or last Game session, its live data and its actions.
@MainActor
struct MCPRuntimeSessionHandle {
    let storefront: String
    let id: String
    let isActive: Bool
    let isLast: Bool
    let game: String
    let account: String
    let phase: GamePhase
    let isRunning: Bool
    let quitStage: GameQuitStage?
    let runtimeInstall: RuntimeInstallState?
    let voileUpdate: VoileUpdateOffer?
    let rosettaPresent: Bool
    let rosettaInstalling: Bool
    let rosettaFailed: Bool
    let cloudAllowedChoices: [CloudChoice]
    let canCancelCloudSync: Bool
    let receivedInvites: [SteamReceivedInvite]
    let microTxn: SteamMicroTxn?
    let data: MCPObject
    let actions: MCPRuntimeSessionActions
}

/// Every storefront's Game sessions, their live state, and the player's
/// actions on the active one.
@MainActor
extension AppModel {
    func mcpRuntimeSessionsNode(_ target: MCPTarget) throws -> MCPNode {
        try MCPRuntimeSupport.rootTarget(target)
        let handles = mcpRuntimeSessionHandles()
        var seen = Set<String>()
        let children = handles.compactMap { handle -> String? in
            guard seen.insert(handle.id).inserted else { return nil }
            return target.child(.session, handle.id)
        }
        let storefronts = [
            mcpRuntimeStorefrontSummary("steam", steam.gameSessions),
            mcpRuntimeStorefrontSummary("epic", epic.gameSessions),
            mcpRuntimeStorefrontSummary("gog", gog.gameSessions),
            mcpRuntimeStorefrontSummary("xbox", xbox.gameSessions),
            mcpRuntimeStorefrontSummary("added", added.gameSessions),
        ]
        var data: MCPObject = [
            "uri": target.uri,
            "children": children,
            "count": children.count,
            "activeCount": handles.count(where: \.isActive),
            "lastCount": handles.count(where: \.isLast),
            "runsGame": runsGame,
            "storefronts": storefronts,
        ]
        MCPRuntimeSupport.put(&data, "recoveryError", storefronts.compactMap { $0["recoveryError"] as? String }.first)
        return MCPNode(data)
    }

    func mcpRuntimeSessionNode(_ target: MCPTarget) throws -> MCPNode {
        let id = try MCPRuntimeSupport.leafID(target)
        let handles = mcpRuntimeSessionHandles()
        guard let handle = handles.first(where: { $0.id == id }) else {
            throw MCPFailure.notFound("Game session '\(id)' was not found.")
        }
        var data = handle.data
        data["uri"] = target.uri
        data["children"] = []

        var actions: [MCPAction] = []
        if handle.isActive {
            if let stop = handle.actions.stop {
                actions.append(MCPAction(
                    "stop",
                    "Stops the running game as quitting Obelisk does, letting its session settle Cloud saves."
                ) { _ in
                    try await stop()
                    return ["status": "stopRequested", "session": id]
                })
            }
            if handle.quitStage == .quit, let quit = handle.actions.quit {
                actions.append(MCPAction(
                    "quit",
                    "Asks the running game to quit; a Mac game is asked as its own Quit menu would."
                ) { _ in
                    try await quit()
                    return ["status": "quitRequested", "session": id]
                })
            }
            if handle.quitStage == .forceQuit, let forceQuit = handle.actions.forceQuit {
                actions.append(MCPAction(
                    "forceQuit",
                    "Force quits the running game after it ignored Quit; unsaved progress is lost."
                ) { _ in
                    try await forceQuit()
                    return ["status": "forceQuitRequested", "session": id]
                })
            }
            if handle.voileUpdate != nil, let answer = handle.actions.answerVoileUpdate {
                actions.append(MCPAction(
                    "answerVoileUpdate",
                    "Answers the newer Voile release the launch waits for: update, skip, or cancel the launch.",
                    properties: ["answer": MCPRuntimeSupport.enumSchema(["update", "skip", "cancel"])],
                    required: ["answer"]
                ) { args in
                    let raw = try MCPRuntimeSupport.string(args, "answer")
                    let answerValue: VoileUpdateAnswer = switch raw {
                    case "update": .update
                    case "skip": .skip
                    case "cancel": .cancel
                    default: throw MCPFailure.invalid("Argument 'answer' must be update, skip or cancel.")
                    }
                    try answer(answerValue)
                    return ["status": "answered", "session": id, "answer": raw]
                })
            }
            if handle.rosettaPresent, !handle.rosettaInstalling, let install = handle.actions.installRosetta {
                actions.append(MCPAction(
                    "installRosetta",
                    "Asks macOS to install Rosetta for the waiting launch; macOS keeps its own consent prompt."
                ) { _ in
                    try install()
                    return ["status": "rosettaInstallRequested", "session": id]
                })
            }
            if handle.rosettaPresent, let cancel = handle.actions.cancelRosetta {
                actions.append(MCPAction(
                    "cancelRosetta",
                    "Declines the Rosetta requirement and stops the waiting launch."
                ) { _ in
                    try cancel()
                    return ["status": "rosettaDeclined", "session": id]
                })
            }
            if !handle.cloudAllowedChoices.isEmpty, let answerCloud = handle.actions.answerCloud {
                actions.append(MCPAction(
                    "answerCloud",
                    "Answers the Cloud question the launch or exit waits on.",
                    properties: ["choice": MCPRuntimeSupport.enumSchema(handle.cloudAllowedChoices.map(MCPRuntimeSupport.cloudChoice))],
                    required: ["choice"]
                ) { args in
                    let raw = try MCPRuntimeSupport.string(args, "choice")
                    let choice = try MCPRuntimeSupport.parseCloudChoice(raw)
                    try answerCloud(choice)
                    return ["status": "requested", "session": id, "choice": raw]
                })
            }
            if handle.canCancelCloudSync, let cancelCloudSync = handle.actions.cancelCloudSync {
                actions.append(MCPAction(
                    "cancelCloudSync",
                    "Cancels the Cloud launch check still in progress for the active game."
                ) { _ in
                    try cancelCloudSync()
                    return ["status": "requested", "session": id]
                })
            }
            if !handle.receivedInvites.isEmpty, let acceptInvite = handle.actions.acceptInvite {
                actions.append(MCPAction(
                    "acceptInvite",
                    "Joins the friend's invitation into the running Steam game.",
                    properties: [
                        "friendSteamId": MCPRuntimeSupport.stringSchema,
                        "appId": MCPRuntimeSupport.integerSchema,
                    ],
                    required: ["friendSteamId"]
                ) { args in
                    let invite = try self.mcpRuntimeFindInvite(args, in: handle)
                    try await acceptInvite(invite)
                    return [
                        "status": "accepted",
                        "session": id,
                        "friendSteamId": String(invite.friendSteamId),
                        "appId": Int(invite.appId),
                    ]
                })
            }
            if !handle.receivedInvites.isEmpty, let dismissInvite = handle.actions.dismissInvite {
                actions.append(MCPAction(
                    "dismissInvite",
                    "Dismisses the friend's invitation until they send it again.",
                    properties: [
                        "friendSteamId": MCPRuntimeSupport.stringSchema,
                        "appId": MCPRuntimeSupport.integerSchema,
                    ],
                    required: ["friendSteamId"]
                ) { args in
                    let invite = try self.mcpRuntimeFindInvite(args, in: handle)
                    try dismissInvite(invite)
                    return [
                        "status": "dismissed",
                        "session": id,
                        "friendSteamId": String(invite.friendSteamId),
                        "appId": Int(invite.appId),
                    ]
                })
            }
            if let txn = handle.microTxn, let answerPurchase = handle.actions.answerPurchase {
                actions.append(MCPAction(
                    "answerPurchase",
                    "Approves or denies the purchase the running Steam game waits on.",
                    properties: ["approve": MCPRuntimeSupport.booleanSchema],
                    required: ["approve"]
                ) { args in
                    let approve = try MCPRuntimeSupport.bool(args, "approve")
                    try await answerPurchase(approve, txn.orderId)
                    return [
                        "status": approve ? "approved" : "denied",
                        "session": id,
                        "orderId": String(txn.orderId),
                    ]
                })
            }
        }
        return MCPNode(data, actions: actions)
    }

    // MARK: Session handles

    func mcpRuntimeSessionHandles() -> [MCPRuntimeSessionHandle] {
        mcpRuntimeSteamSessionHandles()
            + mcpRuntimeWebSessionHandles("epic", accounts: epic)
            + mcpRuntimeWebSessionHandles("gog", accounts: gog)
            + mcpRuntimeWebSessionHandles("xbox", accounts: xbox)
            + mcpRuntimeAddedSessionHandles()
    }

    private func mcpRuntimeFindInvite(_ args: MCPObject, in handle: MCPRuntimeSessionHandle) throws -> SteamReceivedInvite {
        let rawFriend = try MCPRuntimeSupport.string(args, "friendSteamId")
        guard let friend = UInt64(rawFriend) else {
            throw MCPFailure.invalid("Argument 'friendSteamId' must be a Steam ID.")
        }
        let appID = try MCPRuntimeSupport.optionalInt(args, "appId")
        if let appID {
            guard appID >= 0, appID <= Int(UInt32.max) else {
                throw MCPFailure.invalid("Argument 'appId' is out of range.")
            }
        }
        let matching = handle.receivedInvites.filter { invite in
            invite.friendSteamId == friend && (appID == nil || Int(invite.appId) == appID)
        }
        guard let invite = matching.first else {
            throw MCPFailure.notFound("No invitation from Steam friend \(rawFriend) is waiting.")
        }
        return invite
    }

    private func mcpRuntimeStorefrontSummary<Store: GameStorefront>(
        _ name: String, _ sessions: GameSessions<Store>
    ) -> MCPObject {
        var data: MCPObject = [
            "storefront": name,
            "isRecovering": sessions.isRecovering,
            "isBusy": sessions.isBusy,
            "revokedAccounts": sessions.revokedAccounts.map { String(describing: $0) },
        ]
        MCPRuntimeSupport.put(&data, "recoveryError", sessions.recoveryError)
        MCPRuntimeSupport.put(&data, "activeSession", sessions.active?.id)
        MCPRuntimeSupport.put(&data, "lastSession", sessions.last?.id)
        MCPRuntimeSupport.put(&data, "quitStage", sessions.quitStage.map { MCPRuntimeSupport.quitStageName($0) })
        return data
    }

    private func mcpRuntimeSteamSessionHandles() -> [MCPRuntimeSessionHandle] {
        let steam = self.steam
        let sessions = steam.gameSessions
        var handles: [MCPRuntimeSessionHandle] = []
        func append(_ session: GameSessions<SteamGames>.Session, isActive: Bool, isLast: Bool) {
            let id = session.id
            let gameID = session.game
            let accountID = session.account
            let accountString = String(accountID)
            let macApps: @MainActor () -> [String] = {
                guard let model = steam.account(signedInAs: accountString) else { return [] }
                return model.installations.receipts
                    .filter { $0.gameID == gameID && $0.platform == .mac }.map(\.directory)
            }
            let rosetta = MCPRuntimeRosettaAccess(
                present: { sessions.rosettaPrompt(accountId: accountID) != nil },
                installing: { steam.accounts.first { $0.rosetta.prompt?.id == id }?.rosetta.isInstalling ?? false },
                failed: {
                    steam.accounts.first { $0.rosetta.prompt?.id == id }?.rosetta.installationFailed ?? false
                },
                install: {
                    guard let model = steam.accounts.first(where: { $0.rosetta.prompt?.id == id }) else {
                        throw MCPFailure.unavailable("Rosetta installation is not available for this launch.")
                    }
                    model.rosetta.install()
                },
                cancel: {
                    if let model = steam.accounts.first(where: { $0.rosetta.prompt?.id == id }) {
                        model.rosetta.cancel()
                    } else if let prompt = sessions.rosettaPrompt(accountId: accountID) {
                        sessions.cancelRosetta(prompt)
                    }
                }
            )
            let cloud: @MainActor (CloudChoice) -> Bool = { choice in
                guard let account = steam.account(signedInAs: accountString), account.cloud.question != nil else {
                    return false
                }
                account.cloud.respond(choice)
                return true
            }
            let acceptInvite: @MainActor (SteamReceivedInvite) async throws -> Void = { invite in
                try await sessions.acceptInvite(sessionId: id, friendSteamId: invite.friendSteamId,
                                                invite: invite.invite)
            }
            let dismissInvite: @MainActor (SteamReceivedInvite) -> Void = { invite in
                let account = steam.account(signedInAs: accountString) ?? steam.first
                account.invitations.dismiss(invite)
            }
            let answerPurchase: @MainActor (Bool, UInt64) async throws -> Void = { approve, orderId in
                try await sessions.authorizeMicroTxn(sessionId: id, orderId: orderId, approve: approve)
            }
            handles.append(mcpRuntimeSessionHandle(
                sessions: sessions, storefront: "steam", game: String(gameID), account: accountString,
                session: session, isActive: isActive, isLast: isLast, macApps: macApps, rosetta: rosetta,
                answerCloud: cloud,
                canCancelCloud: {
                    steam.account(signedInAs: accountString)?.cloud.canCancelSynchronization(for: gameID) ?? false
                },
                cancelCloud: {
                    guard let account = steam.account(signedInAs: accountString),
                          account.cloud.canCancelSynchronization(for: gameID) else {
                        throw MCPFailure.unavailable("The Cloud launch check cannot be cancelled now.")
                    }
                    account.cloud.cancelSynchronization(for: gameID)
                },
                acceptInvite: acceptInvite, dismissInvite: dismissInvite,
                answerPurchase: answerPurchase
            ))
        }
        if let active = sessions.active {
            append(active, isActive: true, isLast: sessions.last?.id == active.id)
        }
        if let last = sessions.last, last.id != sessions.active?.id {
            append(last, isActive: false, isLast: true)
        }
        return handles
    }

    private func mcpRuntimeWebSessionHandles<Store: WebStorefront>(
        _ name: String, accounts: AccountList<WebAccountModel<Store>>
    ) -> [MCPRuntimeSessionHandle] {
        let sessions = accounts.gameSessions
        var handles: [MCPRuntimeSessionHandle] = []
        func append(_ session: GameSessions<Store>.Session, isActive: Bool, isLast: Bool) {
            let id = session.id
            let game = session.game
            let account = session.account
            let macApps: @MainActor () -> [String] = {
                guard let model = accounts.account(signedInAs: account) else { return [] }
                return model.installations.receipts
                    .filter { $0.gameID == game && $0.platform == .mac }.map(\.directory)
            }
            let rosetta = MCPRuntimeRosettaAccess(
                present: { sessions.rosettaPrompt(accountId: account) != nil },
                installing: {
                    accounts.accounts.first { $0.rosetta.prompt?.id == id }?.rosetta.isInstalling ?? false
                },
                failed: {
                    accounts.accounts.first { $0.rosetta.prompt?.id == id }?.rosetta.installationFailed ?? false
                },
                install: {
                    guard let model = accounts.accounts.first(where: { $0.rosetta.prompt?.id == id }) else {
                        throw MCPFailure.unavailable("Rosetta installation is not available for this launch.")
                    }
                    model.rosetta.install()
                },
                cancel: {
                    if let model = accounts.accounts.first(where: { $0.rosetta.prompt?.id == id }) {
                        model.rosetta.cancel()
                    } else if let prompt = sessions.rosettaPrompt(accountId: account) {
                        sessions.cancelRosetta(prompt)
                    }
                }
            )
            let cloud: @MainActor (CloudChoice) -> Bool = { choice in
                guard let model = accounts.account(signedInAs: account), model.cloud.question != nil else {
                    return false
                }
                model.cloud.respond(choice)
                return true
            }
            handles.append(mcpRuntimeSessionHandle(
                sessions: sessions, storefront: name, game: game, account: account, session: session,
                isActive: isActive, isLast: isLast, macApps: macApps, rosetta: rosetta, answerCloud: cloud,
                canCancelCloud: {
                    accounts.account(signedInAs: account)?.cloud.canCancelSynchronization(for: game) ?? false
                },
                cancelCloud: {
                    guard let model = accounts.account(signedInAs: account),
                          model.cloud.canCancelSynchronization(for: game) else {
                        throw MCPFailure.unavailable("The Cloud launch check cannot be cancelled now.")
                    }
                    model.cloud.cancelSynchronization(for: game)
                },
                acceptInvite: nil, dismissInvite: nil, answerPurchase: nil
            ))
        }
        if let active = sessions.active {
            append(active, isActive: true, isLast: sessions.last?.id == active.id)
        }
        if let last = sessions.last, last.id != sessions.active?.id {
            append(last, isActive: false, isLast: true)
        }
        return handles
    }

    private func mcpRuntimeAddedSessionHandles() -> [MCPRuntimeSessionHandle] {
        let added = self.added
        let sessions = added.gameSessions
        var handles: [MCPRuntimeSessionHandle] = []
        func append(_ session: GameSessions<AddedGames>.Session, isActive: Bool, isLast: Bool) {
            let id = session.id
            let programID = session.game
            let macApps: @MainActor () -> [String] = {
                guard let program = added.program(programID), program.kind == .mac else { return [] }
                return [program.path]
            }
            let rosetta = MCPRuntimeRosettaAccess(
                present: { added.rosetta.prompt?.id == id },
                installing: { added.rosetta.isInstalling },
                failed: { added.rosetta.installationFailed },
                install: {
                    guard added.rosetta.prompt?.id == id else {
                        throw MCPFailure.unavailable("No Rosetta prompt is waiting for this launch.")
                    }
                    added.rosetta.install()
                },
                cancel: {
                    if added.rosetta.prompt?.id == id {
                        added.rosetta.cancel()
                    } else if let prompt = sessions.rosettaPrompt(accountId: AddedGames.player) {
                        sessions.cancelRosetta(prompt)
                    }
                }
            )
            handles.append(mcpRuntimeSessionHandle(
                sessions: sessions, storefront: "added", game: programID, account: AddedGames.player,
                session: session, isActive: isActive, isLast: isLast, macApps: macApps, rosetta: rosetta,
                answerCloud: nil, canCancelCloud: nil, cancelCloud: nil, acceptInvite: nil, dismissInvite: nil,
                answerPurchase: nil
            ))
        }
        if let active = sessions.active {
            append(active, isActive: true, isLast: sessions.last?.id == active.id)
        }
        if let last = sessions.last, last.id != sessions.active?.id {
            append(last, isActive: false, isLast: true)
        }
        return handles
    }

    private func mcpRuntimeSessionHandle<Store: GameStorefront>(
        sessions: GameSessions<Store>,
        storefront: String,
        game: String,
        account: String,
        session: GameSessions<Store>.Session,
        isActive: Bool,
        isLast: Bool,
        macApps: @escaping @MainActor () -> [String],
        rosetta: MCPRuntimeRosettaAccess?,
        answerCloud: (@MainActor (CloudChoice) -> Bool)?,
        canCancelCloud: (@MainActor () -> Bool)?,
        cancelCloud: (@MainActor () throws -> Void)?,
        acceptInvite: (@MainActor (SteamReceivedInvite) async throws -> Void)?,
        dismissInvite: (@MainActor (SteamReceivedInvite) -> Void)?,
        answerPurchase: (@MainActor (Bool, UInt64) async throws -> Void)?
    ) -> MCPRuntimeSessionHandle {
        let id = session.id
        let running = isActive && session.running
        let quitStage = isActive ? sessions.quitStage : nil
        let quitRequest = isActive ? sessions.quitRequest.map { (requestedAt: $0.requestedAt, forceable: $0.forceable) } : nil
        let rosettaPresent = isActive && (rosetta?.present() ?? false)
        let rosettaInstalling = rosettaPresent && (rosetta?.installing() ?? false)
        let rosettaFailed = rosettaPresent && (rosetta?.failed() ?? false)
        let cloudAllowed = isActive ? session.cloud.allowedChoices : []
        let canCancelCloudSync = isActive && (canCancelCloud?() ?? false)

        let quitAction: (@MainActor () async throws -> Void)?
        if isActive {
            quitAction = { [sessions, id, macApps] in
                guard let active = sessions.active, active.id == id else {
                    throw MCPFailure.notFound("Game session '\(id)' is no longer active.")
                }
                guard active.running else {
                    throw MCPFailure.unavailable("The game is not running.")
                }
                guard sessions.quitStage == .quit else {
                    throw MCPFailure.unavailable("Quit is not available for the session now.")
                }
                await sessions.quit(macApps: macApps())
            }
        } else {
            quitAction = nil
        }
        let forceQuitAction: (@MainActor () async throws -> Void)?
        if isActive {
            forceQuitAction = { [sessions, id] in
                guard let active = sessions.active, active.id == id else {
                    throw MCPFailure.notFound("Game session '\(id)' is no longer active.")
                }
                guard active.running else {
                    throw MCPFailure.unavailable("The game is not running.")
                }
                guard sessions.quitStage == .forceQuit else {
                    throw MCPFailure.unavailable("Force Quit is not available for the session now.")
                }
                await sessions.forceQuit()
            }
        } else {
            forceQuitAction = nil
        }
        let stopAction: (@MainActor () async throws -> Void)?
        if isActive {
            stopAction = { [sessions, id] in
                guard let active = sessions.active, active.id == id else {
                    throw MCPFailure.notFound("Game session '\(id)' is no longer active.")
                }
                _ = active
                await sessions.stop()
            }
        } else {
            stopAction = nil
        }
        let voileAction: (@MainActor (VoileUpdateAnswer) throws -> Void)?
        if isActive {
            voileAction = { [sessions, id] answer in
                guard let active = sessions.active, active.id == id, let offer = active.voileUpdate else {
                    throw MCPFailure.unavailable("The session is not waiting for a Voile release decision.")
                }
                if answer == .skip && offer.required {
                    throw MCPFailure.invalid("The game requires the offered Voile release; it cannot be skipped.")
                }
                sessions.answerVoileUpdate(answer)
            }
        } else {
            voileAction = nil
        }
        let installRosettaAction: (@MainActor () throws -> Void)?
        if (isActive && rosettaPresent) {
            installRosettaAction = {
                guard let rosetta, rosetta.present() else {
                    throw MCPFailure.unavailable("No Rosetta prompt is waiting.")
                }
                try rosetta.install()
            }
        } else {
            installRosettaAction = nil
        }
        let cancelRosettaAction: (@MainActor () throws -> Void)?
        if (isActive && rosettaPresent) {
            cancelRosettaAction = {
                guard let rosetta, rosetta.present() else {
                    throw MCPFailure.unavailable("No Rosetta prompt is waiting.")
                }
                try rosetta.cancel()
            }
        } else {
            cancelRosettaAction = nil
        }
        let cloudAction: (@MainActor (CloudChoice) throws -> Void)?
        if isActive {
            cloudAction = { [sessions, id, answerCloud] choice in
                guard let active = sessions.active, active.id == id else {
                    throw MCPFailure.notFound("Game session '\(id)' is no longer active.")
                }
                let allowed = active.cloud.allowedChoices
                guard !allowed.isEmpty else {
                    throw MCPFailure.unavailable("No Cloud question is waiting.")
                }
                guard allowed.contains(choice) else {
                    throw MCPFailure.invalid("The Cloud question does not offer that answer.")
                }
                guard let answerCloud, answerCloud(choice) else {
                    throw MCPFailure.unavailable("No Cloud question is waiting.")
                }
            }
        } else {
            cloudAction = nil
        }
        let cancelCloudAction: (@MainActor () throws -> Void)?
        if (isActive && canCancelCloudSync) {
            cancelCloudAction = {
                guard let active = sessions.active, active.id == id else {
                    throw MCPFailure.notFound("Game session '\(id)' is no longer active.")
                }
                _ = active
                guard let cancelCloud else {
                    throw MCPFailure.unavailable("The Cloud launch check cannot be cancelled now.")
                }
                try cancelCloud()
            }
        } else {
            cancelCloudAction = nil
        }
        let acceptInviteAction: (@MainActor (SteamReceivedInvite) async throws -> Void)?
        if (isActive && acceptInvite != nil) {
            acceptInviteAction = { [sessions, id, acceptInvite] invite in
                guard let active = sessions.active, active.id == id else {
                    throw MCPFailure.notFound("Game session '\(id)' is no longer active.")
                }
                guard active.receivedInvites.contains(where: {
                    $0.friendSteamId == invite.friendSteamId && $0.appId == invite.appId
                        && $0.invite == invite.invite && $0.receivedAt == invite.receivedAt
                }) else {
                    throw MCPFailure.notFound("The invitation is no longer waiting.")
                }
                do { try await acceptInvite?(invite) } catch {
                    throw MCPRuntimeSupport.failure(error, fallback: "The invitation could not be accepted.")
                }
            }
        } else {
            acceptInviteAction = nil
        }
        let dismissInviteAction: (@MainActor (SteamReceivedInvite) throws -> Void)?
        if (isActive && dismissInvite != nil) {
            dismissInviteAction = { [sessions, id, dismissInvite] invite in
                guard let active = sessions.active, active.id == id else {
                    throw MCPFailure.notFound("Game session '\(id)' is no longer active.")
                }
                guard active.receivedInvites.contains(where: {
                    $0.friendSteamId == invite.friendSteamId && $0.appId == invite.appId
                        && $0.invite == invite.invite && $0.receivedAt == invite.receivedAt
                }) else {
                    throw MCPFailure.notFound("The invitation is no longer waiting.")
                }
                dismissInvite?(invite)
            }
        } else {
            dismissInviteAction = nil
        }
        let purchaseAction: (@MainActor (Bool, UInt64) async throws -> Void)?
        if (isActive && answerPurchase != nil) {
            purchaseAction = { [sessions, id, answerPurchase] approve, orderId in
                guard let active = sessions.active, active.id == id, let txn = active.microTxn,
                      txn.orderId == orderId else {
                    throw MCPFailure.notFound("The purchase is no longer waiting.")
                }
                do { try await answerPurchase?(approve, orderId) } catch {
                    throw MCPRuntimeSupport.failure(error, fallback: "The purchase answer could not be sent.")
                }
            }
        } else {
            purchaseAction = nil
        }

        var data = MCPRuntimeSupport.sessionData(session, game: game, account: account, storefront: storefront,
                                                 isActive: isActive, isLast: isLast, running: running,
                                                 quitStage: quitStage, quitRequest: quitRequest,
                                                 rosettaPresent: rosettaPresent,
                                                 rosettaInstalling: rosettaInstalling,
                                                 rosettaFailed: rosettaFailed)
        data["cloudAllowedChoices"] = cloudAllowed.map(MCPRuntimeSupport.cloudChoice)
        data["canCancelCloudSync"] = canCancelCloudSync
        let actions = MCPRuntimeSessionActions(
            quit: quitAction, forceQuit: forceQuitAction, stop: stopAction, answerVoileUpdate: voileAction,
            installRosetta: installRosettaAction, cancelRosetta: cancelRosettaAction, answerCloud: cloudAction,
            cancelCloudSync: cancelCloudAction,
            acceptInvite: acceptInviteAction, dismissInvite: dismissInviteAction, answerPurchase: purchaseAction
        )
        return MCPRuntimeSessionHandle(
            storefront: storefront, id: id, isActive: isActive, isLast: isLast, game: game, account: account,
            phase: session.phase, isRunning: running, quitStage: quitStage,
            runtimeInstall: session.runtimeInstall, voileUpdate: isActive ? session.voileUpdate : nil,
            rosettaPresent: rosettaPresent, rosettaInstalling: rosettaInstalling, rosettaFailed: rosettaFailed,
            cloudAllowedChoices: cloudAllowed, canCancelCloudSync: canCancelCloudSync,
            receivedInvites: session.receivedInvites,
            microTxn: session.microTxn, data: data, actions: actions
        )
    }
}
