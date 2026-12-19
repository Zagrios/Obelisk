import Foundation
import XCTest
@testable import Obelisk

/// MCP storefront resources over the app's real account, sign-in and social
/// operations. Each target is decoded from its URI, and every action is
/// performed through the schema the resource publishes.
@MainActor
final class MCPStoresTests: XCTestCase {
    // MARK: Accounts

    func testAccountsListAddSelectRemoveAndReResolveByAccountIdentity() async throws {
        let fixture = AccountsFixture(saved: ["first", "second"])
        defer { fixture.finish() }
        let app = fixture.app
        await app.restoreStorefronts()

        let stores = try await app.mcpNode(try MCPTarget("obelisk://stores"))
        let storeItems = try XCTUnwrap(stores.data["stores"] as? [MCPObject])
        XCTAssertEqual(storeItems.map { $0["id"] as? String }, ["steam", "epic", "gog", "xbox"])
        let epicStore = try XCTUnwrap(storeItems.first { $0["id"] as? String == "epic" })
        let epicAccountsURI = try XCTUnwrap(epicStore["accounts"] as? String)
        XCTAssertEqual(epicStore["uri"] as? String, "obelisk://stores/epic")
        XCTAssertEqual(epicAccountsURI, "obelisk://stores/epic/accounts")

        let accountsNode = try await app.mcpNode(try MCPTarget(epicAccountsURI))
        let summaries = try XCTUnwrap(accountsNode.data["accounts"] as? [MCPObject])
        XCTAssertEqual(summaries.map { $0["id"] as? String }, ["first", "second"])
        XCTAssertEqual(summaries.map { $0["selected"] as? Bool }, [false, false])
        XCTAssertEqual(summaries[1]["accountId"] as? String, "second")
        XCTAssertEqual(summaries[1]["friends"] as? String, "obelisk://stores/epic/accounts/second/friends")
        XCTAssertEqual(summaries[1]["library"] as? String, "obelisk://stores/epic/accounts/second/games")
        XCTAssertNil(accountsNode.data["selectedAccount"])

        let selected = try await mcpAction(accountsNode, "select").perform(["account": "second"])
        XCTAssertEqual(selected["status"] as? String, "selected")
        XCTAssertEqual(app.selection, app.epic.accounts[1].tab)
        let afterSelect = try await app.mcpNode(try MCPTarget(epicAccountsURI))
        XCTAssertEqual(afterSelect.data["selectedAccount"] as? String,
                       "obelisk://stores/epic/accounts/second")
        XCTAssertEqual((afterSelect.data["accounts"] as? [MCPObject])?.map { $0["selected"] as? Bool },
                       [false, true])

        let secondAccount = try await app.mcpNode(try MCPTarget("obelisk://stores/epic/accounts/second"))
        XCTAssertEqual(secondAccount.data["store"] as? String, "epic")
        XCTAssertEqual(secondAccount.data["id"] as? String, "second")
        XCTAssertEqual(secondAccount.data["accountId"] as? String, "second")
        XCTAssertEqual(secondAccount.data["signedIn"] as? Bool, true)
        XCTAssertEqual(secondAccount.data["chatSupported"] as? Bool, false)
        XCTAssertEqual(secondAccount.data["friendsSupported"] as? Bool, true)
        XCTAssertEqual((secondAccount.data["signIn"] as? MCPObject)?["methods"] as? [String], ["oauth"])
        XCTAssertNotNil(secondAccount.data["profile"] as? MCPObject)
        XCTAssertNotNil(secondAccount.data["state"] as? MCPObject)

        let added = try await mcpAction(accountsNode, "add").perform([:])
        XCTAssertEqual(added["status"] as? String, "added")
        let addedURI = try XCTUnwrap(added["account"] as? String)
        let addedNode = try await app.mcpNode(try MCPTarget(addedURI))
        let addedID = try XCTUnwrap(addedNode.data["id"] as? String)
        XCTAssertTrue(addedID.hasPrefix("slot:epic-"), "An unsigned slot keeps its own identity")
        XCTAssertFalse(addedNode.data["signedIn"] as? Bool ?? true)
        XCTAssertNil(addedNode.data["accountId"])
        XCTAssertEqual(addedNode.data["selected"] as? Bool, true)
        let addedAccount = try XCTUnwrap(app.mcpAccounts("epic").first { app.mcpIDs($0)[1] == addedID })

        // Leaving the vacant slot through the collection removes it.
        let removed = try await mcpAction(accountsNode, "remove").perform(["account": addedID])
        XCTAssertEqual(removed["status"] as? String, "removed")
        XCTAssertEqual(removed["removed"] as? Bool, true)
        XCTAssertEqual(try app.mcpAccounts("epic").count, 2)
        await assertNotFound { _ = try await app.mcpNode(try MCPTarget(addedURI)) }
        XCTAssertNil(app.account(addedAccount.slot))

        // Removing one of two signed-in accounts leaves the other; the old
        // account link no longer resolves.
        let removedFirst = try await mcpAction(accountsNode, "remove").perform(["account": "first"])
        XCTAssertEqual(removedFirst["removed"] as? Bool, true)
        await assertNotFound { _ = try await app.mcpNode(try MCPTarget("obelisk://stores/epic/accounts/first")) }
        XCTAssertEqual(try app.mcpAccounts("epic").map { app.mcpIDs($0)[1] }, ["second"])

        // Signing out the last account keeps its slot and changes its link to
        // the unsigned slot identity; the signed-in link is gone.
        let secondNode = try await app.mcpNode(try MCPTarget("obelisk://stores/epic/accounts/second"))
        let signedOut = try await mcpAction(secondNode, "signOut").perform([:])
        XCTAssertEqual(signedOut["status"] as? String, "signedOut")
        XCTAssertEqual(signedOut["removed"] as? Bool, false)
        let unsignedURI = try XCTUnwrap(signedOut["account"] as? String)
        await assertNotFound { _ = try await app.mcpNode(try MCPTarget("obelisk://stores/epic/accounts/second")) }
        let remainingEpic = try XCTUnwrap(app.mcpAccounts("epic").first as? EpicModel)
        try await eventually { !remainingEpic.isSigningOut }
        let unsignedNode = try await app.mcpNode(try MCPTarget(unsignedURI))
        XCTAssertEqual(unsignedNode.data["signedIn"] as? Bool, false)
        XCTAssertNil(unsignedNode.data["accountId"])
        let remaining = try XCTUnwrap(app.mcpAccounts("epic").first)
        XCTAssertEqual(unsignedNode.data["id"] as? String, "slot:" + remaining.slot.id)
        XCTAssertEqual(unsignedURI, MCPTarget.uri(.account, app.mcpIDs(remaining)))
        XCTAssertTrue(unsignedNode.actions.contains { $0.name == "signIn" })
    }
    func testAccountRefreshOnlineStatusAndRememberMeUseTheExistingModels() async throws {
        let fixture = StorefrontsFixture(StorefrontsFixture.Setup(epic: []))
        defer { fixture.finish() }
        await fixture.signIn()
        let app = fixture.app
        let account = fixture.epic
        let uri = MCPTarget.uri(.account, app.mcpIDs(account))
        let node = try await app.mcpNode(try MCPTarget(uri))

        let refreshed = try await mcpAction(node, "refresh").perform([:])
        XCTAssertEqual(refreshed["status"] as? String, "requested")

        let status = try await mcpAction(node, "setOnlineStatus").perform(["status": "away"])
        XCTAssertEqual(status["onlineStatus"] as? String, "away")
        XCTAssertEqual(account.onlineStatus?.status, .away)
        let afterStatus = try await app.mcpNode(try MCPTarget(uri))
        XCTAssertEqual(afterStatus.data["onlineStatus"] as? String, "away")

        let remembered = try await mcpAction(node, "setRememberSession").perform(["enabled": false])
        XCTAssertEqual(remembered["rememberSession"] as? Bool, false)
        XCTAssertFalse(account.rememberSession)
        let afterRemember = try await app.mcpNode(try MCPTarget(uri))
        XCTAssertEqual((afterRemember.data["state"] as? MCPObject)?["rememberSession"] as? Bool, false)
        XCTAssertTrue(JSONSerialization.isValidJSONObject(afterRemember.data))
    }

    // MARK: Sign-in

    func testSteamQRAndGuardAreLiveWithoutReturningTheQRTicketOrGuardCode() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "ObeliskMCPLogin-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let suite = "ObeliskTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        // QR: the challenge carries Steam's QR URL, which the resource never returns.
        let qrSession = StubSteamSession(games: [], profile: SteamProfile(displayName: nil, avatarUrl: nil))
        let qrLogin = MCPStoresTestLogin(qrUrl: "https://s.team/q/private-ticket-value",
                                         confirmations: [SteamGuardMethod(kind: .deviceCode, message: "Fixture")])
        let qrModel = SteamModel(directory: root, keychain: MemoryStore<SteamCredentials>(nil),
                                 connect: { _ in qrSession }, news: { _ in [] },
                                 beginLogin: { _ in qrLogin }, gameSessions: SteamGameSessions(),
                                 installations: SteamModel.installations(FakeInstallations()),
                                 chat: SteamChatModel(isApplicationActive: false))
        let qrApp = AppModel(directory: root, defaults: defaults, steam: qrModel)
        let qrURI = MCPTarget.uri(.account, qrApp.mcpIDs(qrModel))
        let qrNode = try await qrApp.mcpNode(try MCPTarget(qrURI))
        let qrStart = try await mcpAction(qrNode, "beginQR").perform([:])
        XCTAssertEqual(qrStart["method"] as? String, "qr")
        try await eventually { qrModel.challenge != nil }
        let qrData = try await qrApp.mcpNode(try MCPTarget(qrURI))
        XCTAssertTrue((qrData.data["signIn"] as? MCPObject)?["qrAvailable"] as? Bool == true)
        let qrJSON = try mcpJSON(qrData.data)
        XCTAssertFalse(qrJSON.contains("private-ticket-value"), "The QR ticket never leaves the model")
        XCTAssertFalse(qrJSON.contains("qrUrl"))
        qrModel.signOut()
        qrModel.retire()

        // Credentials: Steam Guard is the live continuation, and the guard
        // code is not echoed back.
        let guardSession = StubSteamSession(games: [], profile: SteamProfile(displayName: "Signed In", avatarUrl: nil))
        let credentials = SteamCredentials(accountName: "Signed In",
                                           steamId: 42, refreshToken: "fixture-only-never-sent")
        let guardLogin = MCPStoresTestLogin(confirmations: [SteamGuardMethod(kind: .deviceCode, message: "Fixture")],
                                            credentials: credentials, requiresGuard: true)
        let guardModel = SteamModel(directory: root, keychain: MemoryStore<SteamCredentials>(nil),
                                    connect: { _ in guardSession }, news: { _ in [] },
                                    beginLogin: { _ in guardLogin }, gameSessions: SteamGameSessions(),
                                    installations: SteamModel.installations(FakeInstallations()),
                                    chat: SteamChatModel(isApplicationActive: false))
        let guardApp = AppModel(directory: root, defaults: defaults, steam: guardModel)
        let guardURI = MCPTarget.uri(.account, guardApp.mcpIDs(guardModel))
        let guardNode = try await guardApp.mcpNode(try MCPTarget(guardURI))
        let signIn = try await mcpAction(guardNode, "signIn").perform([
            "method": "credentials", "account": "guard-account", "password": "fixture-password-never-saved",
        ])
        XCTAssertEqual(signIn["method"] as? String, "credentials")
        XCTAssertFalse(try mcpJSON(signIn).contains("fixture-password-never-saved"))
        XCTAssertFalse(try mcpJSON(signIn).contains("guard-account"))
        try await eventually { guardModel.challenge != nil && guardModel.isCredentialChallenge }
        let awaitingGuard = try await guardApp.mcpNode(try MCPTarget(guardURI))
        let submitted = try await mcpAction(awaitingGuard, "submitGuard").perform([
            "code": "12345", "kind": "deviceCode",
        ])
        XCTAssertEqual(submitted["guardKind"] as? String, "deviceCode")
        XCTAssertFalse(try mcpJSON(submitted).contains("12345"))
        try await eventually { guardModel.isConnected && !guardModel.isLoadingGames }
        XCTAssertEqual(guardLogin.submissions, [.init(code: "12345", kind: .deviceCode)])
        await assertNotFound { _ = try await guardApp.mcpNode(try MCPTarget(guardURI)) }
        let signedInURI = MCPTarget.uri(.account, guardApp.mcpIDs(guardModel))
        let connected = try await guardApp.mcpNode(try MCPTarget(signedInURI))
        XCTAssertFalse(connected.actions.contains { $0.name == "submitGuard" })
        XCTAssertTrue(connected.actions.contains { $0.name == "refresh" })
        let defaultsString = String(describing: defaults.persistentDomain(forName: suite) ?? [:])
        XCTAssertFalse(defaultsString.contains("fixture-password-never-saved"))
        guardModel.signOut()
        guardModel.retire()
    }

    func testSteamCredentialSignInNeverPersistsOrReturnsThePassword() async throws {
        let fixture = AccountsFixture(saved: [nil])
        defer { fixture.finish() }
        let app = fixture.app
        await app.restoreStorefronts()
        let steam = app.steam.first
        let node = try await app.mcpNode(try MCPTarget(MCPTarget.uri(.account, app.mcpIDs(steam))))

        let result = try await mcpAction(node, "signIn").perform([
            "method": "credentials", "account": "someone", "password": "s3cret-password-value",
        ])
        XCTAssertEqual(result["status"] as? String, "requested")
        let resultJSON = try mcpJSON(result)
        XCTAssertFalse(resultJSON.contains("s3cret-password-value"))
        XCTAssertFalse(resultJSON.contains("someone"))
        try await eventually { steam.errorMessage != nil && steam.qrError != nil }
        let after = try await app.mcpNode(try MCPTarget(MCPTarget.uri(.account, app.mcpIDs(steam))))
        XCTAssertFalse(try mcpJSON(after.data).contains("s3cret-password-value"))
        let savedSlots = String(describing: fixture.defaults.object(forKey: "obelisk.accounts.steam") ?? "")
        XCTAssertFalse(savedSlots.contains("s3cret-password-value"))
    }

    func testWebOAuthSignInStartsInteractivelyAndCanBeCancelled() async throws {
        let fixture = StorefrontsFixture()
        defer { fixture.finish() }
        await fixture.signIn()
        let app = fixture.app
        let epic = fixture.epic
        let uri = MCPTarget.uri(.account, app.mcpIDs(epic))
        let node = try await app.mcpNode(try MCPTarget(uri))
        let started = try await mcpAction(node, "signIn").perform([:])
        XCTAssertEqual(started["status"] as? String, "requested")
        XCTAssertEqual(started["method"] as? String, "oauth")
        XCTAssertTrue(epic.isConnecting, "The storefront's interactive sign-in is running")
        let connecting = try await app.mcpNode(try MCPTarget(uri))
        let cancelled = try await mcpAction(connecting, "cancelSignIn").perform([:])
        XCTAssertEqual(cancelled["status"] as? String, "cancelled")
        XCTAssertFalse(epic.isConnecting)
        let idle = try await app.mcpNode(try MCPTarget(uri))
        XCTAssertTrue(idle.actions.contains { $0.name == "signIn" })
        XCTAssertFalse(idle.actions.contains { $0.name == "cancelSignIn" })
    }

    // MARK: Unsupported social surfaces

    func testStorefrontsWithoutFriendsExposeAnEmptyFriendsSurfaceAndNoChat() async throws {
        let fixture = AccountsFixture(saved: ["first"])
        defer { fixture.finish() }
        let app = fixture.app
        await app.restoreStorefronts()
        let gog = app.gog.first
        let ids = app.mcpIDs(gog)
        let friends = try await app.mcpNode(try MCPTarget(MCPTarget.uri(.friends, ids)))
        XCTAssertEqual(friends.data["supported"] as? Bool, false)
        XCTAssertEqual(friends.data["connection"] as? String, "unsupported")
        XCTAssertEqual((friends.data["friends"] as? [MCPObject])?.count, 0)
        XCTAssertTrue(friends.actions.isEmpty)
        await assertUnavailable {
            _ = try await app.mcpNode(try MCPTarget(MCPTarget.uri(.chat, ids + ["123"])))
        }

        let steam = app.steam.first
        let steamFriends = try await app.mcpNode(try MCPTarget(MCPTarget.uri(.friends, app.mcpIDs(steam))))
        XCTAssertEqual(steamFriends.data["supported"] as? Bool, true)
        XCTAssertEqual(steamFriends.data["connection"] as? String, "signedOut")
        XCTAssertEqual((steamFriends.data["friends"] as? [MCPObject])?.count, 0)
        XCTAssertTrue(steamFriends.actions.isEmpty)
        await assertUnavailable {
            _ = try await app.mcpNode(try MCPTarget(MCPTarget.uri(.chat, app.mcpIDs(steam) + ["123"])))
        }
    }

    // MARK: Friends and chat

    func testFriendsPresenceChatFailuresAndInvitationDismissALLLiveState() async throws {
        let session = ChatBridgeTestSession()
        let steam = friendsTestModel(connect: { _ in session })
        let root = FileManager.default.temporaryDirectory.appending(path: "ObeliskMCPChat-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let suite = "ObeliskTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let app = AppModel(directory: root, defaults: defaults, steam: steam)
        defer {
            steam.signOut()
            steam.retire()
        }
        await steam.restoreSavedSession()
        try await eventually { steam.friends?.connection == .connected && steam.chat.isConnected }
        let ids = app.mcpIDs(steam)
        let friendID = String(ChatBridgeTestSession.friendID)
        let friendsURI = MCPTarget.uri(.friends, ids)
        let chatURI = MCPTarget.uri(.chat, ids + [friendID])

        let friends = try await app.mcpNode(try MCPTarget(friendsURI))
        XCTAssertEqual(friends.data["connection"] as? String, "connected")
        XCTAssertEqual(friends.data["supported"] as? Bool, true)
        XCTAssertEqual((friends.data["features"] as? MCPObject)?["chat"] as? Bool, true)
        let states = try XCTUnwrap(friends.data["friends"] as? [MCPObject])
        let alice = try XCTUnwrap(states.first { $0["id"] as? String == friendID })
        XCTAssertEqual(alice["online"] as? Bool, true)
        XCTAssertEqual(alice["presence"] as? String, "online")
        XCTAssertEqual(alice["chat"] as? String, chatURI)
        XCTAssertTrue(friends.actions.contains { $0.name == "open" })

        _ = try await mcpAction(friends, "open").perform([:])
        XCTAssertTrue(steam.isFriendsPresented)
        try await eventually { app.presentedFriends?.account.accountID == ids[1] }
        let presented = try await app.mcpNode(try MCPTarget(friendsURI))
        XCTAssertTrue(presented.actions.contains { $0.name == "close" })
        _ = try await mcpAction(presented, "close").perform([:])
        XCTAssertFalse(steam.isFriendsPresented)
        XCTAssertNil(app.presentedFriends)

        let chat = try await app.mcpNode(try MCPTarget(chatURI))
        XCTAssertEqual((chat.data["friend"] as? MCPObject)?["id"] as? String, friendID)
        XCTAssertTrue(chat.data["connected"] as? Bool ?? false)
        XCTAssertEqual(chat.data["visible"] as? Bool, false)
        XCTAssertTrue(chat.actions.contains { $0.name == "open" })
        XCTAssertTrue(chat.actions.contains { $0.name == "send" })

        _ = try await mcpAction(chat, "open").perform([:])
        XCTAssertEqual(steam.chat.visibleFriend, ChatBridgeTestSession.friendID)
        try await eventually { steam.chat.conversations[ChatBridgeTestSession.friendID]?.isLoaded == true }
        let opened = try await app.mcpNode(try MCPTarget(chatURI))
        XCTAssertTrue(opened.actions.contains { $0.name == "close" })

        let sent = try await mcpAction(opened, "send").perform(["text": "hello from MCP"])
        XCTAssertEqual(sent["status"] as? String, "requested")
        try await eventually { session.sent == ["hello from MCP"] }
        try await eventually { steam.chat.conversations[ChatBridgeTestSession.friendID]?.isSending == false }
        let afterSend = try await app.mcpNode(try MCPTarget(chatURI))
        let conversation = try XCTUnwrap(afterSend.data["conversation"] as? MCPObject)
        let messages = try XCTUnwrap(conversation["messages"] as? [MCPObject])
        XCTAssertEqual(messages.last?["kind"] as? String, "message")
        XCTAssertEqual(messages.last?["fromMe"] as? Bool, true)
        XCTAssertEqual(messages.last?["text"] as? String, "hello from MCP")

        // A failed send keeps its live error until the dismiss action clears it.
        session.sendFailure = SteamError.Failure(reason: "backend.steam.chat.rateLimited")
        _ = try await mcpAction(afterSend, "send").perform(["text": "will fail"])
        try await eventually { steam.chat.conversations[ChatBridgeTestSession.friendID]?.error != nil }
        let failed = try await app.mcpNode(try MCPTarget(chatURI))
        XCTAssertEqual((failed.data["conversation"] as? MCPObject)?["error"] as? String,
                       L10n.string("backend.steam.chat.rateLimited"))
        XCTAssertTrue(failed.actions.contains { $0.name == "dismissError" })
        _ = try await mcpAction(failed, "dismissError").perform([:])
        XCTAssertNil(steam.chat.conversations[ChatBridgeTestSession.friendID]?.error)
        session.sendFailure = nil

        // An invitation from Alice shows on both the friends list and her
        // chat; without its game installed it can be dismissed but not joined.
        session.chat.lobbyInvite(friendSteamId: ChatBridgeTestSession.friendID,
                                 lobbyId: 109_775_244_421_126_053, appId: 3_527_290)
        try await eventually { steam.invitations.invites.count == 1 }
        let withInvite = try await app.mcpNode(try MCPTarget(friendsURI))
        let invites = try XCTUnwrap(withInvite.data["invites"] as? [MCPObject])
        XCTAssertEqual(invites.first?["friend"] as? String, friendID)
        XCTAssertEqual(invites.first?["kind"] as? String, "lobby")
        let chatWithInvite = try await app.mcpNode(try MCPTarget(chatURI))
        XCTAssertNotNil(chatWithInvite.data["invite"] as? MCPObject)
        XCTAssertTrue(chatWithInvite.actions.contains { $0.name == "dismissInvite" })
        XCTAssertFalse(chatWithInvite.actions.contains { $0.name == "acceptInvite" })
        let dismissed = try await mcpAction(chatWithInvite, "dismissInvite").perform([:])
        XCTAssertEqual(dismissed["status"] as? String, "dismissed")
        XCTAssertTrue(steam.invitations.invites.isEmpty)
    }

    // MARK: Helpers

    private func mcpAction(_ node: MCPNode, _ name: String) throws -> MCPAction {
        try XCTUnwrap(node.actions.first { $0.name == name }, "Missing MCP action \(name)")
    }

    private func mcpJSON(_ object: MCPObject) throws -> String {
        guard JSONSerialization.isValidJSONObject(object) else {
            XCTFail("MCP object is not JSON serializable")
            return ""
        }
        return String(decoding: try JSONSerialization.data(withJSONObject: object, options: []), as: UTF8.self)
    }

    private func assertNotFound(_ operation: () async throws -> Void, file: StaticString = #filePath,
                                line: UInt = #line) async {
        do {
            try await operation()
            XCTFail("Expected notFound", file: file, line: line)
        } catch let failure as MCPFailure {
            guard case .notFound = failure else {
                XCTFail("Expected notFound, got \(failure)", file: file, line: line)
                return
            }
        } catch {
            XCTFail("Expected MCPFailure, got \(error)", file: file, line: line)
        }
    }

    private func assertUnavailable(_ operation: () async throws -> Void, file: StaticString = #filePath,
                                   line: UInt = #line) async {
        do {
            try await operation()
            XCTFail("Expected unavailable", file: file, line: line)
        } catch let failure as MCPFailure {
            guard case .unavailable = failure else {
                XCTFail("Expected unavailable, got \(failure)", file: file, line: line)
                return
            }
        } catch {
            XCTFail("Expected MCPFailure, got \(error)", file: file, line: line)
        }
    }
}

/// A Steam login port whose challenge and poll the test controls. It returns
/// no internet credential except the fixture's own saved session after Guard.
private final class MCPStoresTestLogin: SteamLoginProtocol, @unchecked Sendable {
    struct Submission: Equatable {
        let code: String
        let kind: SteamGuardKind
    }

    private let lock = NSLock()
    private let qrUrl: String?
    private let confirmations: [SteamGuardMethod]
    private let credentials: SteamCredentials?
    private let requiresGuard: Bool
    private var acceptedGuard = false
    private var recorded: [Submission] = []

    init(qrUrl: String? = nil, confirmations: [SteamGuardMethod] = [], credentials: SteamCredentials? = nil,
         requiresGuard: Bool = false) {
        self.qrUrl = qrUrl
        self.confirmations = confirmations
        self.credentials = credentials
        self.requiresGuard = requiresGuard
    }

    var submissions: [Submission] { lock.withLock { recorded } }

    func challenge() async -> SteamChallenge {
        SteamChallenge(qrUrl: qrUrl, confirmations: confirmations, pollIntervalMs: 100, remoteInteraction: false)
    }

    func poll() async throws -> SteamCredentials? {
        lock.withLock {
            if requiresGuard && !acceptedGuard { return nil }
            return credentials
        }
    }

    func submitGuard(code: String, kind: SteamGuardKind) async throws {
        lock.withLock {
            recorded.append(Submission(code: code, kind: kind))
            acceptedGuard = true
        }
    }
}
