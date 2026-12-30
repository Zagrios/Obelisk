import Foundation
import Security
import WebKit
import XCTest
@testable import Obelisk

/// What only Xbox's adapter does. WebAccountModelTests covers the account
/// lifecycle, library and game page Xbox shares with Epic and GOG.
@MainActor
final class XboxModelTests: XCTestCase {
    func testTheLibraryOffersThePCBuild() {
        let game = XboxGames.game("BQVQTL3PCH05", title: "Halo")
        XCTAssertFalse(game.macos)
        XCTAssertTrue(game.windows)
        XCTAssertEqual(game.offer, .xbox(productId: "BQVQTL3PCH05", title: "Halo"))
    }

    func testTheLibraryOrdersByWhenTheAccountGotEachGame() async throws {
        var bought = XboxGames.game("BQVQTL3PCH05", title: "Bought")
        var claimed = XboxGames.game("9P8LR42PTRGJ", title: "Claimed")
        // A game only a subscription opens has no such day.
        var included = XboxGames.game("9NBLGGH4R315", title: "Included")
        bought.addedAt = 1_700_000_000
        claimed.addedAt = 1_500_000_000
        included.subscription = true
        let model = await connectedModel(XboxTestSession(credentials: XboxGames.credentials("current"),
                                                         games: [included, bought, claimed]))
        defer { model.signOut() }

        XCTAssertEqual(model.library.value(of: bought, for: .dateAdded), 1_700_000_000, "Seconds, not their bits")
        model.library.sort = .dateAdded
        XCTAssertEqual(model.library.shown.map(\.title), ["Bought", "Claimed", "Included"])
    }

    func testTheLibraryAndTheDetailsAreAskedInThePlayersLanguage() async throws {
        let owned = XboxGames.game("BQVQTL3PCH05", title: "Halo")
        let session = XboxTestSession(credentials: XboxGames.credentials("current"), games: [owned])
        let model = await connectedModel(session, language: "fr-FR")
        defer { model.signOut() }

        model.open(owned)
        try await eventually { !model.isLoadingGameDetails }
        let listed = await session.gameLanguages
        let requests = await session.detailsCalls
        XCTAssertEqual(listed, ["fr-FR"], "The Store describes the games in the language it is asked in")
        XCTAssertEqual(requests, [WebDetailsRequest(offer: .xbox(productId: "BQVQTL3PCH05", title: "Halo"),
                                                    language: "fr-FR")])
    }

    func testAGameASubscriptionOpensSaysSoOnItsPage() {
        var game = XboxGames.game("BQVQTL3PCH05", title: "Halo")
        game.developers = ["343 Industries"]
        XCTAssertEqual(XboxGameDetailView.facts(of: game).map(\.label), [L10n.string("ui.game.developer")],
                       "An owned game says nothing of how it is held")

        game.subscription = true
        let facts = XboxGameDetailView.facts(of: game)
        XCTAssertEqual(facts.map(\.label), [L10n.string("ui.xbox.access"), L10n.string("ui.game.developer")])
        XCTAssertEqual(facts.first?.value, L10n.string("ui.xbox.access_subscription"))
    }

    func testOnlyStoreProductIDsNameAnXboxGame() {
        XCTAssertEqual(XboxGames.game("BQVQTL3PCH05"), "BQVQTL3PCH05")
        XCTAssertEqual(XboxGames.game("9P8LR42PTRGJ"), "9P8LR42PTRGJ")
        for refused in ["", "bqvqtl3pch05", "BQVQTL3PCH0", "BQVQTL3PCH055", "../QVQTL3PCH05", "BQVQTL3PCH0É"] {
            XCTAssertNil(XboxGames.game(refused), refused)
        }
    }

    func testARefusedSignInAndAGameWithoutLicenseAreWordedForThePlayer() {
        XCTAssertEqual(XboxGames.describe(WebAccountError.InvalidCode), L10n.string("model.xbox.invalidCode"),
                       "Microsoft refused the sign-in its page carried out")
        XCTAssertEqual(XboxGames.describe(WebAccountError.Service(message: "backend.xbox.not_entitled")),
                       L10n.string("backend.xbox.not_entitled"))
        XCTAssertEqual(XboxGames.describe(WebAccountError.Network), L10n.string("model.xbox.network"))
        if case WebAccountError.Unauthorized = XboxGames.failure("backend.xbox.unauthorized") {} else {
            XCTFail("A session Microsoft no longer takes signs the account out")
        }
    }

    /// The Store refused the library of accounts Xbox Live had just signed
    /// in (reports TY7J-340H and Q8KG-J7DY): signing them out ended the same
    /// way at each sign-in. Rust tells such a refusal by its status, with
    /// what the Store said for the log; only Xbox Live refusing the account
    /// itself still signs it out.
    func testAStoreRefusalKeepsTheAccountAndShowsItsStatus() async throws {
        let keychain = MemoryStore(XboxGames.credentials("current"))
        let session = XboxTestSession(credentials: XboxGames.credentials("current"), games: [])
        let model = webModel(XboxGames.self, keychain, restore: { _ in session })
        await session.refuseNextGames(WebAccountError.Service(message: """
            {"args":["403"],"detail":"collections.mp.microsoft.com HTTP 403; code: Unauthorized",\
            "key":"backend.xbox.http"}
            """))
        await model.start()

        XCTAssertTrue(model.isConnected)
        XCTAssertEqual(model.errorMessage, L10n.string("backend.xbox.http", "403"),
                       "The player reads the status, never the detail")
        let kept = await keychain.value
        XCTAssertNotNil(kept, "The session stays saved")

        await session.expireNextGames()
        model.refresh()
        try await eventually { !model.isConnected && !model.isSigningOut }
        XCTAssertEqual(model.errorMessage, XboxGames.unauthorizedMessage)
        let forgotten = await keychain.value
        XCTAssertNil(forgotten)
    }

    func testXboxSyncsNoCloud() async throws {
        let owned = XboxGames.game("BQVQTL3PCH05", title: "Halo")
        let directory = FileManager.default.temporaryDirectory.appending(path: "ObeliskXboxCloudTests-\(UUID().uuidString)")
        // Installed, so an Epic game in its place would show an indicator.
        let backend = FakeInstallations<XboxGames>(receipts: [InstallationReceipt(
            id: "BQVQTL3PCH05-windows", gameID: "BQVQTL3PCH05", name: "Halo",
            directory: directory.appending(path: "Halo").path, platform: .windows, totalBytes: 100
        )])
        backend.indicators = [("BQVQTL3PCH05", .neverSynced)]
        defer { try? FileManager.default.removeItem(at: directory) }
        let session = XboxTestSession(credentials: XboxGames.credentials("current"), games: [owned])
        let model = XboxModel(directory: directory, keychain: MemoryStore(XboxGames.credentials("current")),
                              restore: { _ in session }, gameSessions: GameSessions(),
                              installations: XboxModel.installations(backend))
        await model.start()
        defer { model.signOut() }

        model.open(owned)
        try await eventually { !model.isLoadingGameDetails }
        XCTAssertNotNil(model.installations.selectedReceipt)
        await drainMainQueue(times: 2)
        XCTAssertFalse(model.installations.canSyncCloud)
        XCTAssertNil(model.installations.cloudIndicator)
        XCTAssertEqual(backend.indicatorRequests, 0, "Xbox never asks Rust for a Cloud indicator")
    }

    // MARK: The Keychain

    func testTheMacsDeviceOutlivesAnAccountsSession() async throws {
        let service = "com.zagrios.obelisk.tests.\(UUID().uuidString)"
        let session = XboxKeychain(service: service)
        let device = XboxDeviceKeychain(service: service)
        addTeardownBlock {
            try? await session.remove()
            // Nothing in the app removes the device.
            let item: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service,
                                         kSecAttrAccount: "xbox-device", kSecAttrSynchronizable: false]
            SecItemDelete(item as CFDictionary)
        }
        let before = try await device.load()
        XCTAssertNil(before, "None before the first sign-in")

        try await device.save("fixture-only-device")
        try await session.save(XboxGames.credentials("fixture-only-record"))
        let saved = try await session.load()
        XCTAssertEqual(saved?.accountId, XboxGames.fixtureAccount)
        XCTAssertEqual(saved?.refreshToken, "fixture-only-record")

        try await session.remove()
        let signedOut = try await session.load()
        let kept = try await XboxDeviceKeychain(service: service).load()
        XCTAssertNil(signedOut)
        XCTAssertEqual(kept, "fixture-only-device", "The next sign-in, of any account, is made on it")
    }

    // MARK: The sign-in window

    /// Microsoft's page and its window talk until the page hands the code
    /// over: the page asks who hosts it, the window answers with a script,
    /// Microsoft asks for an approval on another page, and the page that
    /// loads then is asked for what it holds.
    func testThePageAndItsWindowTalkUntilTheCodeComes() async throws {
        let conversation = StandInConversation(
            loaded: { $0 == "about:blank" ? "window.external.notify('approved')" : nil },
            answer: { message in
                switch message {
                case "who hosts me": .run(script: "window.external.notify('agent ' + navigator.userAgent)")
                case "agent Fixture Agent/1.0": .open(page: XboxSignInPage(url: "about:blank", headers: [:]))
                case "approved": .done(authorizationCode: "fixture-record")
                default: .wait
                }
            })
        var loginWindow: NSWindow?
        let code = try await signIn(conversation) { webView in
            loginWindow = webView.window
            webView.loadHTMLString("<html><body><script>window.external.notify('who hosts me');</script></body></html>",
                                   baseURL: URL(string: "https://login.live.com/ppsecure/InlineLogin.srf"))
        }

        XCTAssertEqual(code, "fixture-record")
        XCTAssertEqual(conversation.heard.map(\.message), ["who hosts me", "agent Fixture Agent/1.0", "approved"])
        XCTAssertEqual(conversation.heard.prefix(2).map(\.origin), ["https://login.live.com", "https://login.live.com"],
                       "The conversation judges a message by where its page came from")
        XCTAssertEqual(loginWindow?.title, L10n.string("model.xboxWeb.title"))
        XCTAssertEqual(loginWindow?.isVisible, false)
    }

    func testOnlyThePageItselfIsHeard() async throws {
        let conversation = StandInConversation { $0 == "from the page" ? .done(authorizationCode: "fixture-page") : .wait }
        let code = try await signIn(conversation) { webView in
            // A frame reaches the window's handler without the page's bridge.
            webView.loadHTMLString("""
                <html><body>
                <iframe srcdoc="<script>window.webkit.messageHandlers.signIn.postMessage('from a frame')</script>"></iframe>
                <script>setTimeout(function () { window.external.notify('from the page'); }, 300);</script>
                </body></html>
                """, baseURL: URL(string: "https://login.live.com/ppsecure/InlineLogin.srf"))
        }

        XCTAssertEqual(code, "fixture-page")
        XCTAssertEqual(conversation.heard.map(\.message), ["from the page"])
    }

    func testAnAnswerThatTakesItsTimeShowsTheWindowConnecting() async throws {
        let gate = GameSessionGate<Void>()
        let conversation = StandInConversation { _ in
            try await gate.wait()
            return .done(authorizationCode: "fixture-slow")
        }
        var loginWebView: WKWebView?
        let completed = expectation(description: "Microsoft's page answered")
        let task = Task {
            defer { completed.fulfill() }
            return try await WebAuthentication(.xbox(conversation)).authorize { webView in
                loginWebView = webView
                webView.loadHTMLString("<html><body><script>window.external.notify('proof');</script></body></html>",
                                       baseURL: URL(string: "https://login.live.com/ppsecure/post.srf"))
            }
        }
        try await eventually { conversation.heard.count == 1 }
        try await eventually { loginWebView?.isHidden == true }

        await gate.resolve(())
        await fulfillment(of: [completed], timeout: 10)
        let code = try await task.value
        XCTAssertEqual(code, "fixture-slow")
    }

    func testARefusalEndsTheSignInWithMicrosoftsOwnError() async throws {
        let conversation = StandInConversation { _ in throw WebAccountError.InvalidCode }
        do {
            _ = try await signIn(conversation) { webView in
                webView.loadHTMLString("<html><body><script>window.external.notify('proof');</script></body></html>",
                                       baseURL: URL(string: "https://login.live.com/ppsecure/post.srf"))
            }
            XCTFail("A refused sign-in returns no code")
        } catch WebAccountError.InvalidCode {
            // What the model words as Microsoft refusing the sign-in.
        }
    }

    func testASignInThatCannotBeginClosesItsWindow() async throws {
        var loginWindow: NSWindow?
        let gate = GameSessionGate<Void>()
        let flow = WebSignIn(store: .xbox, exchange: .conversation {
            try await gate.wait()
            throw WebAccountError.Network
        })
        let task = Task {
            try await WebAuthentication(flow).authorize { _ in XCTFail("No page loads without its conversation") }
        }
        // The window shows while Microsoft readies the sign-in.
        try await eventually {
            loginWindow = NSApp.windows.first { $0.title == L10n.string("model.xboxWeb.title") && $0.isVisible }
            return loginWindow != nil
        }
        await gate.resolve(())
        do {
            _ = try await task.value
            XCTFail("A sign-in that did not begin returns no code")
        } catch WebAccountError.Network {
            XCTAssertEqual(loginWindow?.isVisible, false)
        }
    }

    /// Cancelling a passkey sign-in stops waiting for the device code at
    /// once, without waiting for the code to expire.
    func testCancellingTheSignInCancelsTheDeviceCodeWait() async throws {
        let device = StandInDeviceSignIn()
        let flow = WebSignIn(store: .xbox, exchange: .device { device })
        let task = Task { try await WebAuthentication(flow).authorize() }
        try await eventually { device.waiting }

        task.cancel()
        do {
            _ = try await task.value
            XCTFail("A cancelled sign-in returns no record")
        } catch is CancellationError {
            // Closing the sign-in is a normal cancellation.
        }
        try await eventually { device.cancelled }
        XCTAssertTrue(device.cancelled, "The wait for the device code stops at once")
    }

    /// Signs in on the fixture page `load` shows, over `conversation`.
    private func signIn(_ conversation: StandInConversation,
                        load: @escaping @MainActor (WKWebView) -> Void) async throws -> String {
        let completed = expectation(description: "The sign-in ended")
        let task = Task {
            defer { completed.fulfill() }
            return try await WebAuthentication(.xbox(conversation)).authorize(load: load)
        }
        await fulfillment(of: [completed], timeout: 10)
        // Also prevents a regression from leaving the test suspended forever.
        task.cancel()
        return try await task.value
    }
}

private extension WebSignIn {
    /// Xbox's sign-in over a conversation the test scripts, so nothing
    /// reaches Microsoft nor the Keychain.
    static func xbox(_ conversation: StandInConversation) -> WebSignIn {
        WebSignIn(store: .xbox, exchange: .conversation { conversation })
    }
}

/// The device code sign-in as a test drives it: it waits until the sign-in
/// is cancelled, then stops waiting as Rust's polling does.
private final class StandInDeviceSignIn: DeviceCodeSignIn, @unchecked Sendable {
    private let lock = NSLock()
    private var _waiting = false
    private var _cancelled = false
    private var continuation: CheckedContinuation<String, Error>?

    var waiting: Bool { lock.withLock { _waiting } }
    var cancelled: Bool { lock.withLock { _cancelled } }

    func device() -> String { "fixture-only-device" }
    func userCode() -> String { "FIXTURE-CODE" }
    func verificationUri() -> String { "https://example.org/device" }

    func wait() async throws -> String {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                lock.withLock {
                    self.continuation = continuation
                    _waiting = true
                }
            }
        } onCancel: {
            cancel()
        }
    }

    func cancel() {
        let continuation = lock.withLock { () -> CheckedContinuation<String, Error>? in
            _cancelled = true
            defer { self.continuation = nil }
            return self.continuation
        }
        continuation?.resume(throwing: CancellationError())
    }
}

/// Microsoft's side of a sign-in as a test scripts it: it answers each
/// message the window relays, and keeps what it heard.
private final class StandInConversation: XboxSignInProtocol, @unchecked Sendable {
    private let lock = NSLock()
    private var _heard: [(origin: String, message: String)] = []
    private let script: @Sendable (String) -> String?
    private let answer: @Sendable (String) async throws -> XboxSignInStep

    init(loaded script: @escaping @Sendable (String) -> String? = { _ in nil },
         answer: @escaping @Sendable (String) async throws -> XboxSignInStep) {
        self.script = script
        self.answer = answer
    }

    /// Each message the window relayed, with the origin it named.
    var heard: [(origin: String, message: String)] { lock.withLock { _heard } }

    func device() -> String { "fixture-only-device" }
    func page() -> XboxSignInPage { XboxSignInPage(url: "https://login.live.com/fixture", headers: [:]) }
    func userAgent() -> String { "Fixture Agent/1.0" }
    func loaded(url: String) -> String? { script(url) }
    func proofScript(url: String) -> String? { nil }
    func posted(origin: String, message: String) async throws -> XboxSignInStep {
        lock.withLock { _heard.append((origin, message)) }
        return try await answer(message)
    }
}
