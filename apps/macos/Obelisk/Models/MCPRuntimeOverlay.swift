import AppKit
import Carbon.HIToolbox
import Foundation

/// The in-game overlay: what it shows over the running game, its shortcut,
/// the friends and pages it navigates to, and the invitations and purchase it
/// asks the player to answer.
@MainActor
extension AppModel {
    func mcpRuntimeOverlayNode(_ target: MCPTarget) throws -> MCPNode {
        try MCPRuntimeSupport.rootTarget(target)
        let overlay = self.overlay
        var data: MCPObject = [
            "uri": target.uri,
            "children": [],
            "isPresented": overlay.isPresented,
            "request": mcpRuntimeOverlayRequestData(overlay.request),
            "shortcut": mcpRuntimeOverlayShortcutData(overlay.shortcut),
            "friendsAvailable": overlay.friends != nil,
            "chatAvailable": overlay.chat != nil,
            "receivedInvites": overlay.receivedInvites.map(MCPRuntimeSupport.receivedInvite),
        ]
        MCPRuntimeSupport.put(&data, "session", overlay.session.map(self.mcpRuntimeOverlaySessionData))
        MCPRuntimeSupport.put(&data, "gameTitle", overlay.session.map { _ in overlay.gameTitle })
        MCPRuntimeSupport.put(&data, "gameArtwork", overlay.gameArtwork)
        MCPRuntimeSupport.put(&data, "pendingPurchase", overlay.pendingPurchase.map(MCPRuntimeSupport.microTxn))
        MCPRuntimeSupport.put(&data, "invitePicker", overlay.invitePicker.map(self.mcpRuntimeInviteOfferData))
        if let achievements = overlay.achievements {
            data["achievements"] = mcpRuntimeAchievementsData(achievements)
        }

        var actions: [MCPAction] = []
        actions.append(mcpOverlayShow())
        actions.append(mcpOverlayHide())
        actions.append(mcpOverlayToggle())
        actions.append(mcpOverlayBack())
        actions.append(mcpOverlayOpenFriend())
        actions.append(mcpOverlayOpenWebPage())
        actions.append(mcpOverlaySetShortcut())
        actions.append(mcpOverlayResetShortcut())
        if !overlay.receivedInvites.isEmpty {
            actions.append(mcpOverlayAcceptInvite())
            actions.append(mcpOverlayDismissInvite())
        }
        if overlay.pendingPurchase != nil {
            actions.append(mcpOverlayAnswerPurchase())
        }
        if overlay.session != nil, overlay.friends != nil {
            actions.append(mcpOverlayRetryFriends())
        }
        if overlay.session != nil, overlay.achievements != nil {
            actions.append(mcpOverlayRetryAchievements())
        }
        if overlay.session != nil {
            actions.append(mcpOverlayOpenLibrary())
        }
        return MCPNode(data, actions: actions)
    }

    // MARK: Actions

    private func mcpOverlayShow() -> MCPAction {
        MCPAction(
            "show",
            "Shows the overlay over the running game on its home, friends or achievements page.",
            properties: ["view": MCPRuntimeSupport.enumSchema(["home", "friends", "achievements"])]
        ) { args in
            let view = try MCPRuntimeSupport.optionalString(args, "view") ?? "home"
            let request: OverlayRequest = switch view {
            case "home": .home
            case "friends": .friends
            case "achievements": .achievements
            default: throw MCPFailure.invalid("Argument 'view' must be home, friends or achievements.")
            }
            let overlay = self.overlay
            guard overlay.present(request, userInitiated: true) else {
                throw MCPFailure.unavailable("No game is running, so the overlay cannot show.")
            }
            return [
                "status": "presented",
                "presented": overlay.isPresented,
                "request": self.mcpRuntimeOverlayRequestData(overlay.request),
            ]
        }
    }

    private func mcpOverlayHide() -> MCPAction {
        MCPAction("hide", "Closes the overlay and brings the game back in front.") { _ in
            let overlay = self.overlay
            let wasPresented = overlay.isPresented
            overlay.hide()
            return ["status": wasPresented ? "hidden" : "notPresented", "presented": overlay.isPresented]
        }
    }

    private func mcpOverlayToggle() -> MCPAction {
        MCPAction("toggle", "Shows the overlay on its home page, or closes it when it shows.") { _ in
            let overlay = self.overlay
            if overlay.isPresented {
                overlay.hide()
                return ["status": "hidden", "presented": overlay.isPresented]
            }
            guard overlay.present(.home, userInitiated: true) else {
                throw MCPFailure.unavailable("No game is running, so the overlay cannot show.")
            }
            return ["status": "presented", "presented": overlay.isPresented,
                    "request": self.mcpRuntimeOverlayRequestData(overlay.request)]
        }
    }

    private func mcpOverlayBack() -> MCPAction {
        MCPAction("back", "Returns from the overlay's current page to its home.") { _ in
            let overlay = self.overlay
            let changed = overlay.back()
            return [
                "status": changed ? "navigated" : "unchanged",
                "request": self.mcpRuntimeOverlayRequestData(overlay.request),
            ]
        }
    }

    private func mcpOverlayOpenFriend() -> MCPAction {
        MCPAction(
            "openFriend",
            "Shows a Steam friend's conversation in the overlay, or their profile when they are no friend.",
            properties: ["steamId": MCPRuntimeSupport.stringSchema],
            required: ["steamId"]
        ) { args in
            let raw = try MCPRuntimeSupport.string(args, "steamId")
            guard let steamId = UInt64(raw) else {
                throw MCPFailure.invalid("Argument 'steamId' must be a Steam ID.")
            }
            let overlay = self.overlay
            guard overlay.present(.user(steamId: steamId), userInitiated: true) else {
                throw MCPFailure.unavailable("No game is running, so the overlay cannot show.")
            }
            return [
                "status": "presented",
                "request": self.mcpRuntimeOverlayRequestData(overlay.request),
            ]
        }
    }

    private func mcpOverlayOpenWebPage() -> MCPAction {
        MCPAction(
            "openWebPage",
            "Shows an http or https page in the overlay over the running game.",
            properties: ["url": MCPRuntimeSupport.stringSchema],
            required: ["url"]
        ) { args in
            let raw = try MCPRuntimeSupport.string(args, "url")
            guard let url = URL(string: raw), let scheme = url.scheme?.lowercased(),
                  scheme == "http" || scheme == "https", url.host() != nil else {
                throw MCPFailure.invalid("Argument 'url' must be an http or https URL.")
            }
            let overlay = self.overlay
            guard overlay.present(.webPage(url), userInitiated: true) else {
                throw MCPFailure.unavailable("No game is running, so the overlay cannot show.")
            }
            return [
                "status": "presented",
                "request": self.mcpRuntimeOverlayRequestData(overlay.request),
            ]
        }
    }

    private func mcpOverlaySetShortcut() -> MCPAction {
        MCPAction(
            "setShortcut",
            "Sets the keys that show the overlay; a key needs modifiers unless it is a function key F1 to F20.",
            properties: [
                "keyCode": MCPRuntimeSupport.integerSchema,
                "modifiers": MCPRuntimeSupport.integerSchema,
                "key": MCPRuntimeSupport.stringSchema,
            ],
            required: ["keyCode", "modifiers", "key"]
        ) { args in
            let keyCode = try MCPRuntimeSupport.int(args, "keyCode")
            let modifiers = try MCPRuntimeSupport.int(args, "modifiers")
            let rawKey = try MCPRuntimeSupport.string(args, "key")
            guard keyCode >= 0, keyCode <= Int(UInt32.max) else {
                throw MCPFailure.invalid("Argument 'keyCode' is out of range.")
            }
            guard modifiers >= 0, modifiers <= Int(UInt32.max) else {
                throw MCPFailure.invalid("Argument 'modifiers' is out of range.")
            }
            let allowed = Int(controlKey | optionKey | shiftKey | cmdKey)
            guard modifiers & ~allowed == 0 else {
                throw MCPFailure.invalid("Argument 'modifiers' holds bits that are not Carbon modifier keys.")
            }
            let key = rawKey.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !key.isEmpty else {
                throw MCPFailure.invalid("Argument 'key' must not be empty.")
            }
            guard modifiers != 0 || self.mcpRuntimeIsFunctionKey(key) else {
                throw MCPFailure.invalid("A key alone would be taken from the game unless it is a function key.")
            }
            let shortcut = OverlayShortcut(keyCode: UInt32(keyCode), modifiers: UInt32(modifiers), key: key)
            self.overlay.shortcut = shortcut
            return [
                "status": "updated",
                "shortcut": self.mcpRuntimeOverlayShortcutData(self.overlay.shortcut),
            ]
        }
    }

    private func mcpOverlayResetShortcut() -> MCPAction {
        MCPAction("resetShortcut", "Returns the overlay shortcut to Shift-Tab.") { _ in
            self.overlay.shortcut = .shiftTab
            return [
                "status": "updated",
                "shortcut": self.mcpRuntimeOverlayShortcutData(self.overlay.shortcut),
            ]
        }
    }

    private func mcpOverlayAcceptInvite() -> MCPAction {
        MCPAction(
            "acceptInvite",
            "Joins the friend's invitation into the running Steam game, as the overlay's notice offers.",
            properties: [
                "friendSteamId": MCPRuntimeSupport.stringSchema,
                "appId": MCPRuntimeSupport.integerSchema,
            ],
            required: ["friendSteamId"]
        ) { args in
            let invite = try self.mcpOverlayFindInvite(args)
            let overlay = self.overlay
            overlay.accept(invite)
            return [
                "status": "requested",
                "friendSteamId": String(invite.friendSteamId),
                "appId": Int(invite.appId),
            ]
        }
    }

    private func mcpOverlayDismissInvite() -> MCPAction {
        MCPAction(
            "dismissInvite",
            "Dismisses the friend's invitation until they send it again.",
            properties: [
                "friendSteamId": MCPRuntimeSupport.stringSchema,
                "appId": MCPRuntimeSupport.integerSchema,
            ],
            required: ["friendSteamId"]
        ) { args in
            let invite = try self.mcpOverlayFindInvite(args)
            self.overlay.dismiss(invite)
            return [
                "status": "dismissed",
                "friendSteamId": String(invite.friendSteamId),
                "appId": Int(invite.appId),
            ]
        }
    }

    private func mcpOverlayAnswerPurchase() -> MCPAction {
        MCPAction(
            "answerPurchase",
            "Approves or denies the purchase the running Steam game waits on.",
            properties: ["approve": MCPRuntimeSupport.booleanSchema],
            required: ["approve"]
        ) { args in
            let approve = try MCPRuntimeSupport.bool(args, "approve")
            let overlay = self.overlay
            guard let pending = overlay.pendingPurchase else {
                throw MCPFailure.notFound("No purchase is waiting for an answer.")
            }
            overlay.answerPurchase(approve: approve)
            return [
                "status": "requested",
                "orderId": String(pending.orderId),
                "approve": approve,
            ]
        }
    }

    private func mcpOverlayRetryFriends() -> MCPAction {
        MCPAction("retryFriends", "Retries the running game's storefront friends connection.") { _ in
            let overlay = self.overlay
            guard overlay.session != nil, overlay.friends != nil else {
                throw MCPFailure.unavailable("The running game has no friends list to retry.")
            }
            overlay.retryFriends()
            return ["status": "requested"]
        }
    }

    private func mcpOverlayRetryAchievements() -> MCPAction {
        MCPAction(
            "retryAchievements",
            "Retries loading the running game's achievements for the overlay."
        ) { _ in
            let overlay = self.overlay
            guard overlay.session != nil, overlay.achievements != nil else {
                throw MCPFailure.unavailable("The overlay has no achievements list to retry.")
            }
            overlay.retryAchievements()
            return ["status": "requested"]
        }
    }

    private func mcpOverlayOpenLibrary() -> MCPAction {
        MCPAction(
            "openLibrary",
            "Closes the overlay and brings Obelisk's library window forward."
        ) { _ in
            let overlay = self.overlay
            guard overlay.session != nil else {
                throw MCPFailure.unavailable("No game is running under the overlay.")
            }
            overlay.openLibrary()
            return ["status": "opened", "presented": overlay.isPresented]
        }
    }

    // MARK: Encoding and validation

    private func mcpOverlayFindInvite(_ args: MCPObject) throws -> SteamReceivedInvite {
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
        let matching = self.overlay.receivedInvites.filter { invite in
            invite.friendSteamId == friend && (appID == nil || Int(invite.appId) == appID)
        }
        guard let invite = matching.first else {
            throw MCPFailure.notFound("No invitation from Steam friend \(rawFriend) is waiting.")
        }
        return invite
    }

    private func mcpRuntimeIsFunctionKey(_ key: String) -> Bool {
        guard key.first == "F" else { return false }
        guard let number = Int(key.dropFirst()) else { return false }
        return (1...20).contains(number) && key == "F\(number)"
    }

    private func mcpRuntimeOverlayShortcutData(_ shortcut: OverlayShortcut) -> MCPObject {
        [
            "keyCode": Int(shortcut.keyCode),
            "modifiers": Int(shortcut.modifiers),
            "key": shortcut.key,
            "name": shortcut.name,
            "caps": shortcut.caps,
            "isDefault": shortcut == .shiftTab,
        ]
    }

    private func mcpRuntimeOverlaySessionData(_ session: OverlaySession) -> MCPObject {
        let storefront: String
        let game: String
        switch session.game {
        case .steam(let appId):
            storefront = "steam"
            game = String(appId)
        case .epic(let id):
            storefront = "epic"
            game = id
        case .gog(let id):
            storefront = "gog"
            game = id
        case .xbox(let id):
            storefront = "xbox"
            game = id
        }
        var data: MCPObject = [
            "id": session.id,
            "storefront": storefront,
            "game": game,
        ]
        MCPRuntimeSupport.put(&data, "startedAt", session.startedAt?.timeIntervalSince1970)
        return data
    }

    private func mcpRuntimeInviteOfferData(_ offer: SteamInviteOffer) -> MCPObject {
        var data: MCPObject = [
            "appId": Int(offer.appId),
            "request": String(offer.request),
        ]
        MCPRuntimeSupport.put(&data, "gameName", offer.gameName)
        MCPRuntimeSupport.put(&data, "invite", offer.invite.map(MCPRuntimeSupport.gameInvite))
        return data
    }

    private func mcpRuntimeOverlayRequestData(_ request: OverlayRequest) -> MCPObject {
        switch request {
        case .home:
            return ["kind": "home"]
        case .friends:
            return ["kind": "friends"]
        case .invite(let offer):
            return ["kind": "invite", "offer": self.mcpRuntimeInviteOfferData(offer)]
        case .achievements:
            return ["kind": "achievements"]
        case .user(let steamId):
            return ["kind": "user", "steamId": String(steamId)]
        case .webPage(let url):
            return ["kind": "webPage", "url": url.absoluteString]
        case .microTxn(let orderId):
            return ["kind": "microTxn", "orderId": String(orderId)]
        }
    }

    private func mcpRuntimeAchievementsData(_ model: GameAchievementsModel) -> MCPObject {
        var data: MCPObject = [
            "isPresented": model.isPresented,
            "isLoading": model.isLoading,
            "hasContent": model.hasContent,
        ]
        MCPRuntimeSupport.put(&data, "error", model.error)
        MCPRuntimeSupport.put(&data, "fraction", model.fraction)
        MCPRuntimeSupport.put(&data, "countText", model.countText)
        if let items = model.items {
            data["items"] = items.map { achievement in
                var item: MCPObject = [
                    "id": achievement.id,
                    "name": achievement.name,
                    "description": achievement.description,
                    "iconUrl": achievement.iconUrl,
                    "hidden": achievement.hidden,
                    "unlocked": achievement.unlocked,
                ]
                MCPRuntimeSupport.put(&item, "unlockDate", achievement.unlockDate?.timeIntervalSince1970)
                return item
            }
        }
        return data
    }
}
