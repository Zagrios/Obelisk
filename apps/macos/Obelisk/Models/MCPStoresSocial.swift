import Foundation

// MARK: - Friends and chat resources

@MainActor
extension AppModel {
    func mcpFriendsNode(_ target: MCPTarget) throws -> MCPNode {
        guard target.ids.count == 2 else { throw MCPFailure.invalid("Invalid account identity") }
        let account = try mcpAccount(target)
        let ids = mcpIDs(account)
        let store = account.slot.section.rawValue
        let supported = mcpStoresFriendsSupported(account)
        let steam = account as? SteamModel
        let chat = steam?.chat
        let invitations = steam?.invitations
        let state = account.friends
        let friends: [MCPObject] = state?.friends.map {
            mcpStoresFriendSummary($0, accountIDs: ids, chat: chat, invitations: invitations)
        } ?? []
        var data: MCPObject = [
            "uri": target.uri,
            "store": store,
            "accountId": ids[1],
            "account": MCPTarget.uri(.account, ids),
            "supported": supported,
            "isPresented": account.isFriendsPresented,
            "friends": friends,
            "onlineCount": state?.onlineCount ?? 0,
            "totalCount": state?.friends.count ?? 0,
            "features": [
                "presence": supported,
                "chat": chat != nil,
                "invites": chat != nil && invitations != nil,
                "status": mcpStoresOnlineStatusChoice(account) != nil,
            ] as MCPObject,
        ]
        if let state {
            data["connection"] = mcpStoresConnectionString(state.connection)
            data["summary"] = state.summary
            data["headerSummary"] = state.headerSummary
            MCPStoresJSON.set("lastKnownOnlineCount", state.lastKnownOnlineCount, in: &data)
        } else if !supported {
            data["connection"] = "unsupported"
        } else {
            data["connection"] = mcpStoresIsConnected(account) ? "loading" : "signedOut"
        }
        if let choice = mcpStoresOnlineStatusChoice(account) {
            data["onlineStatus"] = mcpStoresOnlineStatusString(choice.status)
        }
        if let chat, let invitations {
            data["chatConnected"] = chat.isConnected
            data["unreadMessages"] = chat.totalUnread
            data["invites"] = invitations.invites.map {
                mcpStoresInvitationSummary($0, chat: chat, invitations: invitations, accountIDs: ids)
            }
            if let ownGame = chat.ownGame {
                data["ownGame"] = [
                    "appId": String(ownGame.appId),
                    "connected": ownGame.connected,
                    "inviteKind": mcpStoresInviteKind(ownGame.invite),
                ] as MCPObject
            }
            if let picker = mcpStoresInvitePickerSummary(chat) { data["invitePicker"] = picker }
            MCPStoresJSON.set("friendJoinFailure", invitations.friendJoinFailure, in: &data)
        }

        var actions: [MCPAction] = []
        if supported, let state {
            let accountId = ids[1]
            let friendsURI = target.uri
            if !account.isFriendsPresented {
                actions.append(MCPAction("open", L10n.string("mcp.friends.open")) { _ in
                    guard mcpStoresOpenFriends(account) else {
                        throw MCPFailure.unavailable(L10n.string("ui.friends.unavailable"))
                    }
                    return ["status": "opened", "store": store, "account": accountId, "friends": friendsURI]
                })
            } else {
                actions.append(MCPAction("close", L10n.string("ui.friends.close")) { _ in
                    self.closeFriends()
                    return ["status": "closed", "store": store, "account": accountId]
                })
            }
            switch state.connection {
            case .interrupted, .failed:
                actions.append(MCPAction("retry", L10n.string("ui.friends.retry")) { _ in
                    account.retryFriends()
                    return ["status": "requested", "store": store, "account": accountId]
                })
            case .authenticationRequired:
                actions.append(MCPAction("signIn", L10n.string("ui.friends.signIn")) { _ in
                    account.signOut()
                    account.closeFriends()
                    self.closeFriends()
                    return ["status": "signedOut", "store": store,
                            "account": MCPTarget.uri(.account, self.mcpIDs(account))]
                })
            case .loading, .connected:
                break
            }
        }
        if let chat, chat.invitePicker != nil {
            actions.append(MCPAction("closeInvitePicker", L10n.string("mcp.friends.closeInvitePicker")) { _ in
                chat.closeInvitePicker()
                return ["status": "closed", "store": store, "account": ids[1]]
            })
        }
        if let invitations, invitations.friendJoinFailure != nil {
            actions.append(MCPAction("dismissJoinFailure", L10n.string("mcp.friends.dismissJoinFailure")) { _ in
                invitations.friendJoinFailure = nil
                return ["status": "dismissed", "store": store, "account": ids[1]]
            })
        }
        return MCPNode(data, actions: actions)
    }

    func mcpChatNode(_ target: MCPTarget) throws -> MCPNode {
        guard target.ids.count == 3 else { throw MCPFailure.invalid("Invalid chat identity") }
        let account = try mcpAccount(target)
        let ids = mcpIDs(account)
        let friendID = target.ids[2]
        guard let steam = account as? SteamModel else {
            throw MCPFailure.unavailable("Chat is only available for Steam accounts")
        }
        guard let state = steam.friends else {
            throw MCPFailure.unavailable("Friends are not loaded while this account is signed out")
        }
        guard let friend = state.friends.first(where: { $0.id.friendID == friendID }) else {
            throw MCPFailure.notFound("This friend is not in the account's friends list")
        }
        guard let steamID = friend.steamID, UInt64(friendID) == steamID else {
            throw MCPFailure.notFound("This friend is not a Steam friend")
        }
        let chat = steam.chat
        let invitations = steam.invitations
        let conversation = chat.conversations[steamID]
        var data: MCPObject = [
            "uri": target.uri,
            "store": LibrarySection.steam.rawValue,
            "accountId": ids[1],
            "account": MCPTarget.uri(.account, ids),
            "friend": mcpStoresFriendSummary(friend, accountIDs: ids, chat: chat, invitations: invitations),
            "connected": chat.isConnected,
            "visible": chat.visibleFriend == steamID,
            "unread": chat.unread[steamID] ?? 0,
            "draft": chat.draft(for: steamID),
            "conversation": mcpStoresConversationSummary(conversation, chat: chat),
        ]
        if let invite = invitations.invite(from: steamID) {
            data["invite"] = mcpStoresInvitationSummary(invite, chat: chat, invitations: invitations, accountIDs: ids)
        }
        if let offer = chat.inviteOffer(for: friend) {
            data["inviteOffer"] = mcpStoresOfferSummary(offer)
        }
        if let join = friend.steamJoin {
            data["join"] = mcpStoresJoinSummary(join, invitations: invitations)
        }
        if let picker = chat.pickerOffer(for: friend) {
            var offer = mcpStoresOfferSummary(picker)
            offer["invited"] = chat.pickerInvited.contains(steamID)
            MCPStoresJSON.set("failure", chat.pickerFailures[steamID], in: &offer)
            data["pickerOffer"] = offer
        }
        return MCPNode(data, actions: mcpChatActions(steam: steam, friend: friend, steamID: steamID, target: target))
    }

    func mcpChatActions(steam: SteamModel, friend: FriendPresentation, steamID: UInt64,
                        target: MCPTarget) -> [MCPAction] {
        let chat = steam.chat
        let invitations = steam.invitations
        let friendID = String(steamID)
        let base: MCPObject = [
            "uri": target.uri,
            "store": LibrarySection.steam.rawValue,
            "account": target.ids[1],
            "friend": friendID,
        ]
        func result(_ status: String, extra: MCPObject = [:]) -> MCPObject {
            var value = base
            value["status"] = status
            value.merge(extra) { _, new in new }
            return value
        }
        var actions: [MCPAction] = []
        let conversation = chat.conversations[steamID]

        if chat.visibleFriend != steamID {
            actions.append(MCPAction("open", L10n.string("mcp.chat.open")) { _ in
                chat.show(steamID)
                return result("opened")
            })
        }
        if chat.visibleFriend == steamID {
            actions.append(MCPAction("close", L10n.string("ui.chat.back")) { _ in
                chat.hide(steamID)
                return result("closed")
            })
        }

        if chat.isConnected && conversation?.isSending != true {
            actions.append(MCPAction(
                "send", L10n.string("ui.chat.sendMessage"),
                properties: ["text": MCPStoresSchema.string], required: ["text"]
            ) { arguments in
                let input = MCPStoresArguments(arguments)
                let text = try input.requiredString("text")
                guard chat.isConnected else {
                    throw MCPFailure.unavailable(L10n.string("ui.chat.unavailable"))
                }
                guard chat.conversations[steamID]?.isSending != true else {
                    throw MCPFailure.unavailable("A message is already being sent")
                }
                let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else { throw MCPFailure.invalid("Message text is empty") }
                chat.setDraft(text, for: steamID)
                chat.send(to: steamID)
                return result("requested")
            })
        }

        if let conversation, conversation.isLoaded, conversation.hasOlder, !conversation.isLoadingOlder {
            actions.append(MCPAction("loadOlder", L10n.string("mcp.chat.loadOlder")) { _ in
                guard let conversation = chat.conversations[steamID], conversation.isLoaded,
                      conversation.hasOlder, !conversation.isLoadingOlder else {
                    throw MCPFailure.unavailable("This conversation has no older page to load now")
                }
                chat.loadOlder(steamID)
                return result("requested")
            })
        }

        if conversation?.error != nil {
            actions.append(MCPAction("dismissError", L10n.string("ui.chat.dismissError")) { _ in
                chat.dismissError(for: steamID)
                return result("dismissed")
            })
        }

        let inviteOffer = chat.inviteOffer(for: friend)
        if chat.isConnected, let inviteOffer, conversation?.isInviting != true {
            actions.append(MCPAction("invite", inviteOffer.buttonTitle) { _ in
                guard chat.isConnected else {
                    throw MCPFailure.unavailable(L10n.string("ui.chat.unavailable"))
                }
                guard let current = steam.friends?.friends.first(where: { $0.steamID == steamID }),
                      let offer = chat.inviteOffer(for: current) else {
                    throw MCPFailure.unavailable("The account has no game to invite this friend into")
                }
                guard chat.conversations[steamID]?.isInviting != true else {
                    throw MCPFailure.unavailable("An invitation to this friend is already being sent")
                }
                chat.invite(steamID, to: offer)
                return result("requested")
            })
        }
        if chat.isConnected, chat.invitePicker != nil, let picker = chat.pickerOffer(for: friend),
           !chat.pickerInvited.contains(steamID), conversation?.isInviting != true {
            actions.append(MCPAction("inviteFromPicker", L10n.string("ui.chat.invitePicker.invite")) { _ in
                guard chat.isConnected, let picker = chat.pickerOffer(for: friend) else {
                    throw MCPFailure.unavailable("The game's invite picker is no longer waiting for this friend")
                }
                guard !chat.pickerInvited.contains(steamID) else {
                    throw MCPFailure.unavailable("This friend was already invited from the picker")
                }
                guard chat.conversations[steamID]?.isInviting != true else {
                    throw MCPFailure.unavailable("An invitation to this friend is already being sent")
                }
                chat.invite(steamID, to: picker)
                return result("requested")
            })
        }

        if let invite = invitations.invite(from: steamID) {
            let availability = invitations.availability(appId: invite.appId)
            if invitations.isCurrent(invite), availability.canJoin, invitations.accepting == nil {
                actions.append(MCPAction("acceptInvite", L10n.string("ui.invites.joinGame")) { _ in
                    guard let current = invitations.invite(from: steamID) else {
                        throw MCPFailure.notFound("This invitation is no longer available")
                    }
                    guard invitations.isCurrent(current) else {
                        throw MCPFailure.unavailable(L10n.string("ui.invites.expired"))
                    }
                    let availability = invitations.availability(appId: current.appId)
                    guard availability.canJoin else {
                        throw MCPFailure.unavailable(availability.reason ?? L10n.string("ui.invites.unavailable"))
                    }
                    guard invitations.accepting == nil else {
                        throw MCPFailure.unavailable("Another invitation is already being joined")
                    }
                    let joined = await invitations.accept(current)
                    guard joined else {
                        let key = SteamReceivedInvitations.Key(current)
                        throw MCPFailure.unavailable(invitations.failures[key]
                            ?? availability.reason ?? L10n.string("ui.invites.unavailable"))
                    }
                    return result("joined", extra: ["appId": String(current.appId)])
                })
            }
            actions.append(MCPAction("dismissInvite", L10n.string("mcp.chat.dismissInvite")) { _ in
                guard let current = invitations.invite(from: steamID) else {
                    throw MCPFailure.notFound("This invitation is no longer available")
                }
                invitations.dismiss(current)
                return result("dismissed", extra: ["appId": String(current.appId)])
            })
        }

        if let join = friend.steamJoin {
            actions.append(MCPAction("joinFriend", L10n.string("ui.invites.joinGame")) { _ in
                guard let current = steam.friends?.friends.first(where: { $0.steamID == steamID }),
                      let join = current.steamJoin else {
                    throw MCPFailure.notFound("This friend is not playing a joinable game now")
                }
                let availability = invitations.availability(appId: join.appId)
                guard availability.canJoin else {
                    throw MCPFailure.unavailable(availability.reason ?? L10n.string("ui.invites.unavailable"))
                }
                guard invitations.accepting == nil else {
                    throw MCPFailure.unavailable("Another invitation is already being joined")
                }
                invitations.joinFriend(steamID, target: join)
                return result("requested", extra: ["appId": String(join.appId)])
            })
        }
        return actions
    }
}

// MARK: - Social snapshots

@MainActor
private func mcpStoresFriendSummary(_ friend: FriendPresentation, accountIDs: [String],
                                    chat: SteamChatModel?, invitations: SteamReceivedInvitations?) -> MCPObject {
    var data: MCPObject = [
        "id": friend.id.friendID,
        "displayName": friend.displayName,
        "initials": friend.initials,
        "presence": mcpStoresPresenceString(friend.presence),
        "online": friend.presence.isOnline,
        "status": friend.status,
    ]
    MCPStoresJSON.set("name", friend.name, in: &data)
    MCPStoresJSON.set("avatarUrl", friend.avatarURL?.absoluteString, in: &data)
    if let activity = friend.activity {
        var item: MCPObject = ["id": activity.id, "title": activity.title]
        MCPStoresJSON.set("name", activity.name, in: &item)
        data["activity"] = item
    }
    if let chat, let steamID = friend.steamID {
        data["chat"] = MCPTarget.uri(.chat, accountIDs + [friend.id.friendID])
        data["unread"] = chat.unread[steamID] ?? 0
        let conversation = chat.conversations[steamID]
        data["typing"] = conversation?.isFriendTyping ?? false
        data["isSending"] = conversation?.isSending ?? false
        data["isInviting"] = conversation?.isInviting ?? false
        if let offer = chat.inviteOffer(for: friend) {
            data["inviteOffer"] = mcpStoresOfferSummary(offer)
        }
        if let invite = invitations?.invite(from: steamID), let invitations {
            data["invite"] = mcpStoresInvitationSummary(invite, chat: chat, invitations: invitations,
                                                         accountIDs: accountIDs)
        }
        if let join = friend.steamJoin, let invitations {
            data["join"] = mcpStoresJoinSummary(join, invitations: invitations)
        }
        if let picker = chat.pickerOffer(for: friend) {
            var offer = mcpStoresOfferSummary(picker)
            offer["invited"] = chat.pickerInvited.contains(steamID)
            MCPStoresJSON.set("failure", chat.pickerFailures[steamID], in: &offer)
            data["pickerOffer"] = offer
        }
    }
    return data
}

@MainActor
private func mcpStoresOfferSummary(_ offer: SteamInviteOffer) -> MCPObject {
    var data: MCPObject = [
        "appId": String(offer.appId),
        "inviteKind": mcpStoresOfferInviteKind(offer.invite),
    ]
    MCPStoresJSON.set("gameName", offer.gameName, in: &data)
    if offer.request != 0 { data["request"] = String(offer.request) }
    return data
}

@MainActor
private func mcpStoresInvitationSummary(_ invite: SteamReceivedInvite, chat: SteamChatModel,
                                        invitations: SteamReceivedInvitations,
                                        accountIDs: [String]) -> MCPObject {
    let key = SteamReceivedInvitations.Key(invite)
    let availability = invitations.availability(appId: invite.appId)
    var data: MCPObject = [
        "id": "\(invite.friendSteamId):\(invite.appId)",
        "friend": String(invite.friendSteamId),
        "chat": MCPTarget.uri(.chat, accountIDs + [String(invite.friendSteamId)]),
        "appId": String(invite.appId),
        "kind": mcpStoresInviteKind(invite.invite),
        "receivedAt": MCPStoresJSON.epoch(invite.receivedAt),
        "isCurrent": invitations.isCurrent(invite),
        "canJoin": availability.canJoin,
        "availability": mcpStoresJoinAvailabilityString(availability),
        "isAccepting": invitations.accepting == key,
    ]
    MCPStoresJSON.set("gameName", chat.gameName(invite.appId), in: &data)
    MCPStoresJSON.set("reason", availability.reason, in: &data)
    MCPStoresJSON.set("failure", invitations.failures[key], in: &data)
    return data
}

@MainActor
private func mcpStoresJoinSummary(_ target: SteamJoinTarget,
                                  invitations: SteamReceivedInvitations) -> MCPObject {
    let availability = invitations.availability(appId: target.appId)
    var data: MCPObject = [
        "appId": String(target.appId),
        "kind": mcpStoresInviteKind(target.invite),
        "canJoin": availability.canJoin,
        "availability": mcpStoresJoinAvailabilityString(availability),
    ]
    MCPStoresJSON.set("reason", availability.reason, in: &data)
    return data
}

@MainActor
private func mcpStoresInvitePickerSummary(_ chat: SteamChatModel) -> MCPObject? {
    guard let picker = chat.invitePicker else { return nil }
    var data = mcpStoresOfferSummary(picker)
    data["invited"] = chat.pickerInvited.sorted().map(String.init)
    if !chat.pickerFailures.isEmpty {
        var failures: MCPObject = [:]
        for (friend, message) in chat.pickerFailures { failures[String(friend)] = message }
        data["failures"] = failures
    }
    return data
}

@MainActor
private func mcpStoresConversationSummary(_ conversation: SteamConversation?,
                                          chat: SteamChatModel) -> MCPObject {
    let conversation = conversation ?? SteamConversation()
    var data: MCPObject = [
        "loaded": conversation.isLoaded,
        "loading": conversation.isLoading,
        "hasOlder": conversation.hasOlder,
        "loadingOlder": conversation.isLoadingOlder,
        "sending": conversation.isSending,
        "inviting": conversation.isInviting,
        "friendTyping": conversation.isFriendTyping,
        "messages": conversation.lines.map { mcpStoresChatLineSummary($0, chat: chat) },
    ]
    MCPStoresJSON.set("error", conversation.error, in: &data)
    if let latest = conversation.latestTimestamp { data["latestTimestamp"] = Int(latest) }
    return data
}

@MainActor
private func mcpStoresChatLineSummary(_ line: SteamChatLine, chat: SteamChatModel) -> MCPObject {
    let id: String
    switch line.id {
    case .message(let timestamp, let ordinal):
        id = "\(timestamp):\(ordinal)"
    case .note(let number):
        id = "note:\(number)"
    }
    var data: MCPObject = [
        "id": id,
        "timestamp": Int(line.timestamp),
        "fromMe": line.fromMe,
    ]
    switch line.content {
    case .message(_, let bbcode):
        data["kind"] = "message"
        data["bbcode"] = bbcode
        let text = line.contents.compactMap { content -> String? in
            if case .text(let attributed) = content { return String(attributed.characters) }
            return nil
        }.joined()
        if !text.isEmpty { data["text"] = text }
        let appIds = line.appIds
        if !appIds.isEmpty { data["appIds"] = appIds.map(String.init) }
        if let target = line.joinTarget {
            data["join"] = ["appId": String(target.appId),
                            "kind": mcpStoresInviteKind(target.invite)] as MCPObject
        }
    case .invitationSent(let appId):
        data["kind"] = "invitationSent"
        data["appId"] = String(appId)
        MCPStoresJSON.set("gameName", chat.gameName(appId), in: &data)
    }
    return data
}

private func mcpStoresPresenceString(_ presence: FriendPresence) -> String {
    switch presence {
    case .offline: "offline"
    case .online: "online"
    case .busy: "busy"
    case .away: "away"
    case .snooze: "snooze"
    case .lookingToTrade: "lookingToTrade"
    case .lookingToPlay: "lookingToPlay"
    case .invisible: "invisible"
    case .unknown: "unknown"
    }
}

private func mcpStoresConnectionString(_ connection: FriendsConnectionState) -> String {
    switch connection {
    case .loading: "loading"
    case .connected: "connected"
    case .interrupted: "interrupted"
    case .failed: "failed"
    case .authenticationRequired: "authenticationRequired"
    }
}

private func mcpStoresInviteKind(_ invite: SteamGameInvite) -> String {
    switch invite {
    case .none: "game"
    case .lobby: "lobby"
    case .connect: "connect"
    }
}

private func mcpStoresOfferInviteKind(_ invite: SteamGameInvite?) -> String {
    guard let invite else { return "persona" }
    return mcpStoresInviteKind(invite)
}

private func mcpStoresJoinAvailabilityString(_ availability: SteamJoinAvailability) -> String {
    switch availability {
    case .running: "running"
    case .launch: "launch"
    case .notInstalled: "notInstalled"
    case .unavailable: "unavailable"
    }
}
