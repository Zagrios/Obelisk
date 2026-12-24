import AppKit
import Foundation
import Observation
import XCTest
@testable import Obelisk

final class SteamFriendsIntegrationTests: XCTestCase {
    func testOnlyReturningFromAnObservedOutageTriggersRecovery() {
        var path = NetworkPath.Availability()
        XCTAssertFalse(path.returned(online: true))
        XCTAssertFalse(path.returned(online: true))
        XCTAssertFalse(path.returned(online: false))
        XCTAssertFalse(path.returned(online: false))
        XCTAssertTrue(path.returned(online: true))
        XCTAssertFalse(path.returned(online: true))
    }

    @MainActor
    func testNetworkReturnRestartsOnlyAnExhaustedSessionOnce() async throws {
        let session = FriendsBridgeTestSession(hydrated: true)
        let model = friendsTestModel(session: session)
        await model.start()
        defer { model.signOut() }
        await session.settle()
        NotificationCenter.default.post(name: NetworkPath.restored, object: nil)
        await Task.yield()
        XCTAssertEqual(session.reconnectRequests, 0)
        session.fixture.disconnect(authenticationRequired: false)
        await session.settle()
        session.fixture.unreachable()
        await session.settle()
        NotificationCenter.default.post(name: NetworkPath.restored, object: nil)
        NotificationCenter.default.post(name: NetworkPath.restored, object: nil)
        try await eventually { session.reconnectRequests >= 1 }
        await session.settle()
        XCTAssertEqual(session.reconnectRequests, 1)
        session.fixture.disconnect(authenticationRequired: true)
        await session.settle()
        NotificationCenter.default.post(name: NetworkPath.restored, object: nil)
        await Task.yield()
        XCTAssertEqual(session.reconnectRequests, 1)
        XCTAssertEqual(model.friends?.connection, .authenticationRequired)
    }

    @MainActor
    func testAnOfflineSavedSessionRestoresWhenTheNetworkReturns() async throws {
        let connections = FriendsTestConnections()
        let model = friendsTestModel(connect: { try await connections.connect($0) })
        let start = Task { await model.start(signIn: false) }
        await connections.waitForRequest(1)
        await connections.fail(1, error: SteamError.Failure(reason: "backend.steam.cm.timeout"))
        await start.value
        XCTAssertFalse(model.isConnected)
        NotificationCenter.default.post(name: NetworkPath.restored, object: nil)
        try await eventually { model.isConnecting }
        await connections.waitForRequest(2)
        await connections.release(2, session: FriendsBridgeTestSession(hydrated: true))
        try await eventually { model.isConnected }
        XCTAssertNil(model.errorMessage)
        model.signOut()
        NotificationCenter.default.post(name: NetworkPath.restored, object: nil)
        await Task.yield()
        XCTAssertFalse(model.isConnecting)
    }

    @MainActor
    func testNetworkReturnsBeforeTheOldConnectionTimesOut() async throws {
        let connections = FriendsTestConnections()
        let model = friendsTestModel(connect: { try await connections.connect($0) })
        let start = Task { await model.start(signIn: false) }
        defer { model.signOut() }
        await connections.waitForRequest(1)
        NotificationCenter.default.post(name: NetworkPath.restored, object: nil)
        await Task.yield()
        await connections.fail(1, error: SteamError.Failure(reason: "backend.steam.cm.timeout"))
        try await eventually { await connections.attempts == 2 }
        await connections.release(2, session: FriendsBridgeTestSession(hydrated: true))
        await start.value
        try await eventually { model.isConnected }
        XCTAssertNil(model.errorMessage)
    }

    @MainActor
    func testReturningNetworkRetriesAnInterruptedLibraryReadAndClearsItsError() async throws {
        let first = FriendsTestLibraryRequest()
        let session = FriendsBridgeTestSession(hydrated: true, games: { try await first.request() })
        let model = friendsTestModel(session: session)
        defer { model.signOut() }
        let start = Task { await model.start() }
        await first.waitUntilRequested()
        let game = SteamGame(appId: 620, name: "Portal 2", iconHash: "", lastPlayed: 0, playtimeMinutes: 0)
        session.loadGames = { [game] }
        NotificationCenter.default.post(name: NetworkPath.restored, object: nil)
        await Task.yield()
        await first.reject(SteamError.Failure(reason: "backend.steam.cm.timeout"))
        await start.value
        try await eventually { model.library.games.first?.appId == 620 }
        XCTAssertNil(model.errorMessage)
        XCTAssertFalse(model.isLoadingGames)
        XCTAssertEqual(session.reconnectRequests, 0)
    }

    @MainActor
    func testWireEventsCrossRustBridgeAndUpdateClosedPanelWithoutPolling() async throws {
        let session = FriendsBridgeTestSession()
        let model = friendsTestModel(session: session)
        await model.start()
        defer { model.signOut() }
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .loading)
        XCTAssertFalse(model.isFriendsPresented)

        // Independent hand-authored protobuf fixtures, never project encoder output.
        session.fixture.receive(kind: 766, body: FriendsWireFixture.initialPersona)
        session.fixture.receive(kind: 767, body: FriendsWireFixture.fullList)
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .connected)
        XCTAssertEqual(model.friends?.friends.first?.displayName, "Alice")
        XCTAssertEqual(model.friends?.onlineCount, 1)
        XCTAssertNil(model.friends?.friends.first?.avatarURL)

        let app = AppModel(directory: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString), steam: model)
        app.selection = .epic
        model.openFriends()
        model.closeFriends()
        session.fixture.receive(kind: 766, body: FriendsWireFixture.playing)
        await session.settle()
        XCTAssertEqual(model.friends?.friends.first?.activity?.name, "Portal 2")
        XCTAssertEqual(model.friends?.sections(matching: "alice").playing.count, 1)
        XCTAssertEqual(app.selection, .epic)
        model.openFriends()
        XCTAssertEqual(model.friends?.friends.first?.status.contains("Portal 2"), true)

        session.fixture.receive(kind: 766, body: FriendsWireFixture.closedGame)
        await session.settle()
        XCTAssertNil(model.friends?.friends.first?.activity)
        XCTAssertEqual(model.friends?.onlineCount, 1)
        session.fixture.receive(kind: 766, body: FriendsWireFixture.offline)
        await session.settle()
        XCTAssertEqual(model.friends?.onlineCount, 0)
        XCTAssertEqual(model.friends?.sections(matching: "ALICE").offline.count, 1)
        XCTAssertEqual(session.maximumSimultaneousWaits, 1)
        XCTAssertEqual(session.shutdownCount, 0)
    }

    @MainActor
    func testADroppedConnectionKeepsStaleRowsAndTheNextOneReplacesThemOnceHydrated() async {
        let session = FriendsBridgeTestSession(hydrated: true)
        let model = friendsTestModel(session: session)
        await model.start()
        defer { model.signOut() }
        await session.settle()
        model.openFriends()
        session.fixture.disconnect(authenticationRequired: false)
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .interrupted)
        XCTAssertEqual(model.friends?.friends.count, 1)
        XCTAssertEqual(model.friends?.friends.first?.presence, .online)
        XCTAssertTrue(model.isFriendsPresented)

        session.fixture.reconnect()
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .interrupted, "A new connection's list replaces nothing until it loaded")
        XCTAssertEqual(model.friends?.friends.count, 1)
        session.fixture.receive(kind: 767, body: Data([0x08, 0x00]))
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .connected)
        XCTAssertEqual(model.friends?.friends.count, 0)
        XCTAssertEqual(session.shutdownCount, 0)
    }

    @MainActor
    func testSignOutCancelsSuspendedWaitAndPurgesModal() async {
        let session = FriendsBridgeTestSession(hydrated: true)
        let model = friendsTestModel(session: session)
        await model.start()
        await session.settle()
        model.openFriends()
        model.signOut()
        await session.waitForNoWaiters()
        XCTAssertNil(model.friends)
        XCTAssertFalse(model.isFriendsPresented)
        XCTAssertFalse(model.isConnected)
        XCTAssertGreaterThanOrEqual(session.shutdownCount, 1)
        session.fixture.receive(kind: 766, body: FriendsWireFixture.playing)
        XCTAssertNil(model.friends)
    }

    @MainActor
    func testASignedOutAccountsSessionCannotAffectTheNextAccount() async {
        let gamesOfA = FriendsTestLibraryRequest()
        let first = FriendsBridgeTestSession(hydrated: true, games: { try await gamesOfA.request() })
        let connections = FriendsTestConnections()
        let model = friendsTestModel(connect: { try await connections.connect($0) })
        let start = Task { await model.start() }
        await connections.waitForRequest(1)
        await connections.release(1, session: first)
        await gamesOfA.waitUntilRequested()
        await first.settle()
        model.signOut()
        // Sign-out advances the authentication generation once, then restarts
        // QR sign-in, which advances it again. Wait for that restart so the
        // handoff below uses the generation the model actually reached.
        await waitForSignInRestart(model)

        let accountB = FriendsWireFixture.accountID + 1
        let second = FriendsBridgeTestSession(accountID: accountB, hydrated: true)
        // Hand off a new authenticated account exactly as login polling does.
        let switchAccount = Task {
            await model.connect(
                SteamCredentials(accountName: "Fixture B", steamId: accountB, refreshToken: "fixture-only-never-sent"),
                generation: 2, persist: false
            )
        }
        await connections.waitForRequest(2)
        await connections.release(2, session: second)
        await switchAccount.value
        defer { model.signOut() }
        await second.settle()

        // Account A's session connects again, and its library request fails late.
        first.fixture.reconnect()
        first.fixture.receive(kind: 767, body: Data([0x08, 0x00]))
        await gamesOfA.reject()
        await start.value
        XCTAssertEqual(model.friends?.account.accountID, String(accountB))
        XCTAssertEqual(model.friends?.friends.count, 1)
        XCTAssertEqual(model.friends?.connection, .connected)
        XCTAssertNil(model.errorMessage)
        XCTAssertGreaterThanOrEqual(first.shutdownCount, 1)
        XCTAssertEqual(second.shutdownCount, 0)
    }

    @MainActor
    func testAuthenticationRequiredAsksToSignInAgainEvenAfterARetry() async {
        let session = FriendsBridgeTestSession(hydrated: true)
        let model = friendsTestModel(session: session)
        await model.start()
        defer { model.signOut() }
        await session.settle()
        session.fixture.disconnect(authenticationRequired: true)
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .authenticationRequired)
        XCTAssertEqual(model.friends?.friends.count, 1)
        model.retryFriends()
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .authenticationRequired)
        XCTAssertEqual(model.friends?.friends.count, 1)
    }

    @MainActor
    func testAReconnectionThatGaveUpShowsItsFailureAndKeepsStaleFriends() async {
        let session = FriendsBridgeTestSession(hydrated: true)
        let model = friendsTestModel(session: session)
        await model.start()
        defer { model.signOut() }
        await session.settle()
        session.fixture.disconnect(authenticationRequired: false)
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .interrupted)

        session.fixture.unreachable()
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .failed(L10n.string("model.friends.reconnectFailed")))
        XCTAssertEqual(model.friends?.friends.first?.displayName, "Alice")
        XCTAssertEqual(model.friends?.friends.first?.presence, .online)
        XCTAssertEqual(session.shutdownCount, 0)
    }

    @MainActor
    func testRetryAndWakeAskTheSessionToReconnect() async throws {
        let session = FriendsBridgeTestSession(hydrated: true)
        let model = friendsTestModel(session: session)
        await model.start()
        defer { model.signOut() }
        await session.settle()

        model.retryFriends()
        XCTAssertEqual(session.reconnectRequests, 1)
        await session.settle()
        XCTAssertEqual(model.friends?.connection, .interrupted)
        NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.didWakeNotification, object: nil)
        try await eventually { session.reconnectRequests == 2 }
        XCTAssertEqual(session.shutdownCount, 0)
    }

    @MainActor
    func testANewConnectionReloadsTheLibraryWhileTheFirstRequestIsStillSuspended() async {
        let initialGames = FriendsTestLibraryRequest()
        let session = FriendsBridgeTestSession(hydrated: true, games: { try await initialGames.request() })
        let model = friendsTestModel(session: session)
        let start = Task { await model.start() }
        defer { model.signOut() }
        await initialGames.waitUntilRequested()
        await session.settle()
        XCTAssertTrue(model.isLoadingGames)

        session.fixture.disconnect(authenticationRequired: false)
        await session.settle()
        let recoveredGame = SteamGame(appId: 620, name: "Portal 2", iconHash: "", lastPlayed: 0, playtimeMinutes: 0)
        session.loadGames = { [recoveredGame] }
        let libraryRecovered = expectation(description: "The new connection reloads the library")
        withObservationTracking {
            _ = model.library.games
        } onChange: { libraryRecovered.fulfill() }
        session.fixture.reconnect()
        await fulfillment(of: [libraryRecovered], timeout: 3)
        session.fixture.receive(kind: 767, body: FriendsWireFixture.fullList)
        session.fixture.receive(kind: 766, body: FriendsWireFixture.initialPersona)
        await session.settle()

        XCTAssertEqual(model.library.games.map(\.appId), [620])
        XCTAssertFalse(model.isLoadingGames)
        XCTAssertEqual(model.friends?.connection, .connected)
        await initialGames.reject()
        await start.value
        XCTAssertEqual(model.library.games.map(\.appId), [620])
        XCTAssertFalse(model.isLoadingGames)
        XCTAssertNil(model.errorMessage, "A failure through the dropped connection must not overwrite recovery")
    }

    @MainActor
    func testAReconnectionKeepsTheAccountsInstallationsUntilSignOut() async {
        let session = FriendsBridgeTestSession(hydrated: true)
        let backend = FakeInstallations<SteamGames>()
        var bound: [any SteamSessionProtocol] = []
        let model = friendsTestModel(session: session, installations: { session, _, _, _ in
            bound.append(session)
            return backend
        })
        await model.start()
        await session.settle()

        session.fixture.disconnect(authenticationRequired: false)
        await session.settle()
        session.fixture.reconnect()
        await session.settle()
        XCTAssertEqual(bound.count, 1)
        XCTAssertTrue(bound.first === session)
        XCTAssertFalse(backend.actions.contains(.signedOut), "Transfers keep going through the account's session")

        model.signOut()
        XCTAssertEqual(backend.actions.filter { $0 == .signedOut }.count, 1)
    }

    @MainActor
    func testTheLibraryDownloadsNothingWhileTheSessionReconnects() async {
        let session = FriendsBridgeTestSession(hydrated: true)
        let backend = FakeInstallations<SteamGames>()
        let model = friendsTestModel(session: session, installations: SteamModel.installations(backend))
        await model.start()
        defer { model.signOut() }
        await session.settle()
        let portal = SteamGame(appId: 620, name: "Portal 2", iconHash: "", lastPlayed: 0, playtimeMinutes: 0)
        let download = { GameActions(model.installations, in: .library)(model.librarySelection(portal)) }
        XCTAssertTrue(download().isAvailable)

        session.fixture.disconnect(authenticationRequired: false)
        await session.settle()
        XCTAssertEqual(download().kind, .download(.install))
        XCTAssertFalse(download().isAvailable, "Nothing downloads without a CM connection")
        download().perform()
        XCTAssertEqual(backend.actions, [])

        session.fixture.reconnect()
        await session.settle()
        XCTAssertTrue(download().isAvailable)
    }

    @MainActor
    func testInitialConnectionCompletingAfterSignOutIsClosed() async {
        let connections = FriendsTestConnections()
        let model = friendsTestModel(connect: { try await connections.connect($0) })
        let start = Task { await model.start() }
        await connections.waitForRequest(1)
        model.signOut()
        let late = FriendsBridgeTestSession(hydrated: true)
        await connections.release(1, session: late)
        await start.value
        XCTAssertNil(model.friends)
        XCTAssertFalse(model.isConnected)
        XCTAssertEqual(late.shutdownCount, 1)
    }

    func testExplicitBridgeConnectionCancellationPrecedesAnyNetworkRequest() async {
        let attempt = SteamConnectionAttempt()
        attempt.cancel()
        do {
            _ = try await attempt.connect(credentials: SteamCredentials(accountName: "fixture", steamId: 1, refreshToken: "unused"), library: nil, status: .online)
            XCTFail("Cancelled connection unexpectedly succeeded")
        } catch {
            guard case SteamError.Cancelled = error else { return XCTFail("Unexpected error: \(error)") }
        }
    }
}

@MainActor
func friendsTestModel(
    session: FriendsBridgeTestSession? = nil,
    accountID: UInt64 = FriendsWireFixture.accountID,
    connect: (@Sendable (SteamCredentials) async throws -> any SteamSessionProtocol)? = nil,
    installations: SteamModel.MakeInstallations? = nil,
    gameSessions: SteamGameSessions = .shared,
    chat: SteamChatModel? = nil,
    webCookies: @escaping @Sendable (any SteamSessionProtocol) async throws -> [SteamWebCookie] = { _ in [] },
    onlineStatus: OnlineStatusChoice? = nil
) -> SteamModel {
    SteamModel(
        directory: FileManager.default.temporaryDirectory.appending(path: UUID().uuidString),
        keychain: FriendsTestCredentials(accountID: accountID),
        connect: connect ?? { _ in session! },
        news: { _ in [] },
        webCookies: webCookies,
        beginLogin: offlineLogin,
        gameSessions: gameSessions,
        installations: installations,
        chat: chat ?? SteamChatModel(isApplicationActive: false),
        onlineStatus: onlineStatus ?? OnlineStatusChoice(storeID: "steam", defaults: isolatedDefaults())
    )
}

private struct FriendsTestCredentials: CredentialStore {
    let accountID: UInt64
    func load() async throws -> SteamCredentials? {
        SteamCredentials(accountName: "Fixture", steamId: accountID, refreshToken: "fixture-only-never-sent")
    }
    func save(_ credentials: SteamCredentials) async throws {}
    func remove() async throws {}
}

/// Sign-out restarts QR sign-in. These tests never authenticate, so refusing
/// the start keeps that restart off the network and leaves no polling task.
private let offlineLogin: @Sendable (SteamLoginStart) async throws -> any SteamLoginProtocol = { _ in
    throw SteamError.Failure(reason: "Fixture: sign-in is offline in tests")
}

/// The restart is asynchronous. `offlineLogin` reports its refusal once it has
/// run, which is also the point where the authentication generation has settled.
@MainActor
private func waitForSignInRestart(
    _ model: SteamModel, file: StaticString = #filePath, line: UInt = #line
) async {
    let deadline = ContinuousClock.now + .seconds(2)
    while model.qrError == nil {
        if ContinuousClock.now >= deadline {
            return XCTFail("Sign-out never restarted QR sign-in", file: file, line: line)
        }
        await Task.yield()
    }
}

/// A Steam session whose states come from the debug Account session
/// fixture, through Rust's own conversion. Nothing reaches Steam.
final class FriendsBridgeTestSession: SteamSessionProtocol, @unchecked Sendable {
    let fixture: SteamFriendsFixture
    private let requests = FriendsTestSignals<UInt64>()
    private let events = FriendsTestSignals<String>()
    private let lock = NSLock()
    private var waiting = 0
    private var maximumWaiting = 0
    private var shutdowns = 0
    private var reconnects = 0
    private var _loadGames: @Sendable () async throws -> [SteamGame]
    var maximumSimultaneousWaits: Int { lock.withLock { maximumWaiting } }
    var shutdownCount: Int { lock.withLock { shutdowns } }
    /// How many times the model asked the session to connect again.
    var reconnectRequests: Int { lock.withLock { reconnects } }
    /// What the library request answers, from now on.
    var loadGames: @Sendable () async throws -> [SteamGame] {
        get { lock.withLock { _loadGames } }
        set { lock.withLock { _loadGames = newValue } }
    }

    init(
        accountID: UInt64 = FriendsWireFixture.accountID,
        hydrated: Bool = false,
        games: @escaping @Sendable () async throws -> [SteamGame] = { [] }
    ) {
        _loadGames = games
        fixture = SteamFriendsFixture(accountId: accountID)
        if hydrated {
            fixture.receive(kind: 767, body: FriendsWireFixture.fullList)
            fixture.receive(kind: 766, body: FriendsWireFixture.initialPersona)
        }
    }
    func nextFriends(afterRevision: UInt64) async -> SteamFriendsSnapshot {
        lock.withLock { waiting += 1; maximumWaiting = max(maximumWaiting, waiting) }
        await requests.signal(afterRevision)
        let snapshot = await fixture.nextFriends(afterRevision: afterRevision)
        let remaining = lock.withLock { waiting -= 1; return waiting }
        if remaining == 0 && shutdownCount > 0 { await events.signal("finished-after-shutdown") }
        return snapshot
    }
    func shutdown() {
        lock.withLock { shutdowns += 1 }
        fixture.close()
    }
    func reconnect() {
        lock.withLock { reconnects += 1 }
        fixture.retry()
    }
    func settle() async {
        let snapshot = await fixture.nextFriends(afterRevision: 0)
        await requests.wait(snapshot.revision)
    }
    func waitForNoWaiters() async {
        if lock.withLock({ waiting == 0 }) { return }
        await events.wait("finished-after-shutdown")
    }
    func games() async throws -> [SteamGame] { try await loadGames() }
    func profile() async throws -> SteamProfile { SteamProfile(displayName: nil, avatarUrl: nil) }
    func details(appId: UInt32, language: String) async throws -> SteamGameDetails { throw FriendsTestFailure.unexpected }
}

actor FriendsTestSignals<Key: Hashable & Sendable> {
    private var signalled: Set<Key> = []
    private var waiters: [Key: [CheckedContinuation<Void, Never>]] = [:]
    func signal(_ key: Key) {
        signalled.insert(key)
        for waiter in waiters.removeValue(forKey: key) ?? [] { waiter.resume() }
    }
    func wait(_ key: Key) async {
        if signalled.contains(key) { return }
        await withCheckedContinuation { waiters[key, default: []].append($0) }
    }
}

private actor FriendsTestConnections {
    private var pending: [Int: CheckedContinuation<any SteamSessionProtocol, any Error>] = [:]
    private let requests = FriendsTestSignals<Int>()
    private var count = 0
    var attempts: Int { count }
    func connect(_ credentials: SteamCredentials) async throws -> any SteamSessionProtocol {
        count += 1
        let number = count
        return try await withCheckedThrowingContinuation { continuation in
            pending[number] = continuation
            Task { await requests.signal(number) }
        }
    }
    func waitForRequest(_ number: Int) async { await requests.wait(number) }
    func release(_ number: Int, session: any SteamSessionProtocol) {
        pending.removeValue(forKey: number)?.resume(returning: session)
    }
    func fail(_ number: Int, error: SteamError) {
        pending.removeValue(forKey: number)?.resume(throwing: error)
    }
}

private actor FriendsTestLibraryRequest {
    private var continuation: CheckedContinuation<[SteamGame], any Error>?
    private let requested = FriendsTestSignals<String>()

    func request() async throws -> [SteamGame] {
        try await withCheckedThrowingContinuation { continuation in
            self.continuation = continuation
            Task { await requested.signal("requested") }
        }
    }

    func waitUntilRequested() async { await requested.wait("requested") }

    func reject(_ error: any Error = FriendsTestFailure.unexpected) {
        continuation?.resume(throwing: error)
        continuation = nil
    }
}

enum FriendsTestFailure: Error { case unexpected }

/// Wire tags checked against SteamTracking 08f0f630, not encoded by steam-kit.
/// Friend ID 0x0110000100000001 is synthetic; all names are fixture data.
enum FriendsWireFixture {
    static let accountID: UInt64 = 0x0110000100000064
    static let fullList = Data([0x08, 0x00, 0x12, 0x0b, 0x09, 1, 0, 0, 0, 1, 0, 0x10, 1, 0x10, 3])
    static let identity: [UInt8] = [0x09, 1, 0, 0, 0, 1, 0, 0x10, 1]
    // mask Status | PlayerName | Presence, name tag15, avatar tag31 explicit empty.
    static let initialPersona = Data([0x08, 0x13, 0x12, 21] + identity + [0x10, 1, 0x7a, 5] + Array("Alice".utf8) + [0xfa, 1, 0])
    // GameExtraInfo mask256, game_name tag55, game_id tag56 fixed64 = 620.
    static let playing = Data([0x08, 0x80, 2, 0x12, 30] + identity + [0xba, 3, 8] + Array("Portal 2".utf8) + [0xc1, 3, 0x6c, 2, 0, 0, 0, 0, 0, 0])
    static let closedGame = Data([0x08, 0x80, 2, 0x12, 19] + identity + [0xc1, 3, 0, 0, 0, 0, 0, 0, 0, 0])
    static let offline = Data([0x08, 1, 0x12, 11] + identity + [0x10, 0])
}
