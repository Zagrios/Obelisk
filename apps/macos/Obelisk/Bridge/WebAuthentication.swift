import AppKit
import WebKit

/// The storefront whose web sign-in a window shows, and the text it shows.
enum WebSignInStore: Sendable {
    case epic, gog, xbox

    fileprivate enum Text {
        case title, host, loading, connecting, invalidResponse, network, unsupportedPage
    }

    fileprivate func string(_ text: Text) -> String {
        switch (self, text) {
        case (.epic, .title): L10n.string("model.epicWeb.title")
        case (.gog, .title): L10n.string("model.gogWeb.title")
        case (.xbox, .title): L10n.string("model.xboxWeb.title")
        case (.epic, .host): L10n.string("model.epicWeb.host")
        case (.gog, .host): L10n.string("model.gogWeb.host")
        case (.xbox, .host): L10n.string("model.xboxWeb.host")
        case (.epic, .loading): L10n.string("model.epicWeb.loading")
        case (.gog, .loading): L10n.string("model.gogWeb.loading")
        case (.xbox, .loading): L10n.string("model.xboxWeb.loading")
        case (.epic, .connecting): L10n.string("model.epicWeb.connecting")
        case (.gog, .connecting): L10n.string("model.gogWeb.connecting")
        case (.xbox, .connecting): L10n.string("model.xboxWeb.connecting")
        case (.epic, .invalidResponse): L10n.string("model.epicWeb.invalidResponse")
        case (.gog, .invalidResponse): L10n.string("model.gogWeb.invalidResponse")
        case (.xbox, .invalidResponse): L10n.string("model.xboxWeb.invalidResponse")
        case (.epic, .network): L10n.string("model.epicWeb.network")
        case (.gog, .network): L10n.string("model.gogWeb.network")
        case (.xbox, .network): L10n.string("model.xboxWeb.network")
        case (.epic, .unsupportedPage): L10n.string("model.epicWeb.unsupportedPage")
        case (.gog, .unsupportedPage): L10n.string("model.gogWeb.unsupportedPage")
        case (.xbox, .unsupportedPage): L10n.string("model.xboxWeb.unsupportedPage")
        }
    }
}

extension WebSignInStore {
    /// Where the sign-in page of `slot`'s account keeps its cookies. GOG's
    /// site cannot be signed in from the app's token: its sign-in keeps them
    /// for its store pages, until the account signs out, each slot apart so
    /// another account signs in on a page that remembers none. Epic's
    /// sign-in keeps nothing, nor does Microsoft's.
    @MainActor func dataStore(of slot: AccountSlot) -> WKWebsiteDataStore { site(of: slot) ?? .nonPersistent() }

    @MainActor func forgetSite(of slot: AccountSlot, then done: @escaping @MainActor @Sendable () -> Void = {}) {
        guard let site = site(of: slot) else { return done() }
        site.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast,
                        completionHandler: done)
    }

    /// Empties the site of a slot that went, then removes it: the original
    /// slot's stays, as its storefront always has a slot.
    @MainActor func removeSite(of slot: AccountSlot) {
        guard let identifier = siteIdentifier(of: slot) else { return }
        // Refused while a page still shows it, which leaves it empty.
        forgetSite(of: slot) { WKWebsiteDataStore.remove(forIdentifier: identifier) { _ in } }
    }

    /// The site a slot the player added keeps for itself; none for the
    /// original slot, whose site is the storefront's own, nor for Epic or
    /// Xbox.
    private func siteIdentifier(of slot: AccountSlot) -> UUID? {
        self == .gog ? UUID(uuidString: slot.name) : nil
    }

    @MainActor private func site(of slot: AccountSlot) -> WKWebsiteDataStore? {
        switch self {
        case .epic, .xbox: nil
        case .gog: siteIdentifier(of: slot).map { WKWebsiteDataStore(forIdentifier: $0) } ?? Self.gogSite
        }
    }

    @MainActor private static let gogSite = WKWebsiteDataStore(
        forIdentifier: UUID(uuidString: "5C6F6B0E-3E0B-4C55-9B57-0D5B9E2A4F61")!)
}

/// A sign-in that approves a code in a browser: no window shows the
/// storefront's page, so a passkey works.
protocol DeviceCodeSignIn: Sendable {
    func device() -> String
    func userCode() -> String
    func verificationUri() -> String
    func wait() async throws -> String
    /// Stops waiting: `wait` fails at once without waiting for the code to expire.
    func cancel()
}

/// The code a sign-in shows for the player to approve in a browser.
struct DeviceCode: Equatable, Sendable {
    let code: String
    let url: URL
    /// Whether the sign-in opens `url` in the default browser: false when
    /// the sign-in shows the page in its own browser already.
    var opensAutomatically = true
}

enum WebAuthenticationError: LocalizedError {
    case invalidResponse(WebSignInStore)
    case network(WebSignInStore)
    case unsupportedPage(WebSignInStore)
    /// Microsoft's page sign-in needs a browser that can use passkeys.
    case passkeyBrowserMissing

    var errorDescription: String? {
        switch self {
        case let .invalidResponse(store): store.string(.invalidResponse)
        case let .network(store): store.string(.network)
        case let .unsupportedPage(store): store.string(.unsupportedPage)
        case .passkeyBrowserMissing: L10n.string("model.xboxWeb.passkey_browser_missing")
        }
    }
}

/// How one storefront's web sign-in returns its authorization code.
struct WebSignIn: Sendable {
    let store: WebSignInStore
    let exchange: Exchange

    enum Exchange: Sendable {
        /// A navigation the sign-in makes carries the code.
        case redirect(Redirect)
        /// The sign-in's pages speak to their window, which does what the
        /// conversation answers until an answer is the code, as Microsoft's
        /// do. Beginning one may reach the storefront: the window is open
        /// by then, and shows the conversation's first page after.
        case conversation(@Sendable () async throws -> any XboxSignInProtocol)
        /// The same conversation runs in Chrome, whose passkeys come from
        /// iCloud Keychain: a WKWebView cannot use passkeys for Microsoft's
        /// page, which is not one of the app's associated domains.
        case browserConversation(@Sendable () async throws -> any XboxSignInProtocol)
        /// The page that adds the Store ticket runs in Chrome, where the
        /// passkey works, and signs the whole account in: the passkey is
        /// asked once.
        case xboxPasskey(@Sendable (_ language: String) async throws -> any XboxSignInProtocol)
        /// The sign-in shows no window: the player approves a code in a
        /// browser, and the sign-in waits for the account's record.
        case device(@Sendable () async throws -> any DeviceCodeSignIn)
    }

    struct Redirect: Sendable {
        let loginURL: @Sendable () -> URL
        /// What follows WebKit's own user agent, in its popups too, when the
        /// storefront recognizes its launcher by it.
        var userAgent: String?
        /// The code a main-frame navigation carries, or nil when it carries
        /// none; it throws when the navigation is the callback but malformed.
        let code: @MainActor @Sendable (URL) throws -> String?
        /// A page whose JSON body carries the code, never shown.
        var isJSONEndpoint: @MainActor @Sendable (URL) -> Bool = { _ in false }
        var codeFromJSON: @MainActor @Sendable (String, URL) throws -> String = { _, _ in
            throw CocoaError(.featureUnsupported)
        }
    }

    static let epic = WebSignIn(store: .epic, exchange: .redirect(Redirect(
        loginURL: { URL(string: epicLoginUrl())! },
        // Epic uses the launcher marker to return an authorization code to
        // localhost.
        userAgent: "EpicGamesLauncher",
        code: EpicAuthorizationCallback.code(from:),
        isJSONEndpoint: EpicAuthorizationCallback.isJSONEndpoint,
        codeFromJSON: EpicAuthorizationCallback.code(fromJSON:at:)
    )))

    static let gog = WebSignIn(store: .gog, exchange: .redirect(Redirect(
        loginURL: { URL(string: gogLoginUrl())! },
        code: { url in
            guard gogIsLoginRedirect(url: url.absoluteString) else { return nil }
            return try gogAuthorizationCode(input: url.absoluteString)
        }
    )))

    /// Xbox's passkey sign-in: Microsoft's page in Chrome, whose passkey
    /// works and whose record holds the Store ticket.
    static let xbox = WebSignIn(store: .xbox, exchange: .xboxPasskey { language in
        // Every account signs in on the one device this Mac is to Microsoft,
        // which the first sign-in registers. A Keychain that fails holds no
        // sign-in back: it is made on a device registered anew.
        let device = XboxDeviceKeychain()
        let page = try await XboxSignIn.begin(language: language, device: try? await device.load())
        try? await device.save(page.device())
        return page
    })

    /// The page sign-in that adds the Store's compact ticket to a passkey
    /// account's record. `record` keeps the account's OAuth tokens, so the
    /// account stays signed in with the passkey it made.
    static func xboxPage(record: String, language: String) -> WebSignIn {
        WebSignIn(store: .xbox, exchange: .browserConversation {
            try await XboxSignIn.begin(language: language, device: record)
        })
    }
}

/// Owns one login attempt and its popup windows. No callback is registered with
/// the OS: only navigations made inside this attempt can complete the login.
@MainActor
final class WebAuthentication: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler,
    NSWindowDelegate {
    private let flow: WebSignIn
    /// Where the sign-in page keeps its cookies.
    private let dataStore: WKWebsiteDataStore
    private var continuation: CheckedContinuation<String, Error>?
    private var windows: [LoginWindow] = []
    /// The conversation of a sign-in that is one, once it began.
    private var conversation: (any XboxSignInProtocol)?
    /// The sign-in that waits on a code, once it began, and the window that
    /// shows the code while it waits.
    private var deviceTask: Task<Void, Never>?
    /// The sign-in that waits on a code, once it began, so closing the
    /// sign-in stops its polling in Rust.
    private var deviceSignIn: (any DeviceCodeSignIn)?
    private var announceDeviceCode: (@MainActor (DeviceCode) -> Void)?

    /// What a navigation tells of the code: nothing in a conversation.
    private var redirect: WebSignIn.Redirect? {
        if case let .redirect(redirect) = flow.exchange { redirect } else { nil }
    }

    private func isJSONEndpoint(_ url: URL) -> Bool { redirect?.isJSONEndpoint(url) ?? false }

    /// The name pages post their messages under.
    private static let pageMessages = "signIn"
    /// Microsoft's pages speak to their host through `window.external.notify`,
    /// which WebKit's windows do not have.
    private static let pageBridge = WKUserScript(
        source: """
            window.external = {
                notify: function (message) {
                    window.webkit.messageHandlers.\(pageMessages).postMessage(String(message));
                }
            };
            """,
        injectionTime: .atDocumentStart, forMainFrameOnly: true)

    /// A sign-in of the account of `slot`.
    init(_ flow: WebSignIn, slot: AccountSlot? = nil) {
        self.flow = flow
        dataStore = slot.map(flow.store.dataStore(of:)) ?? .nonPersistent()
    }

    static func authorize(
        _ flow: WebSignIn, slot: AccountSlot,
        language: String = Locale.preferredLanguages.first ?? "en-US",
        deviceCode: (@MainActor (DeviceCode) -> Void)? = nil
    ) async throws -> String {
        switch flow.exchange {
        case let .browserConversation(begin):
            return try await XboxBrowserAuthentication.authorize(begin: begin)
        case let .xboxPasskey(page):
            return try await XboxBrowserAuthentication.authorize(
                begin: { try await page(language) }
            )
        default:
            return try await WebAuthentication(flow, slot: slot).authorize(deviceCode: deviceCode)
        }
    }

    /// A loader allows WebKit integration tests to show a local fixture page
    /// in place of the sign-in's first.
    func authorize(
        load: (@MainActor (WKWebView) -> Void)? = nil,
        deviceCode: (@MainActor (DeviceCode) -> Void)? = nil
    ) async throws -> String {
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { continuation in
                self.continuation = continuation
                self.announceDeviceCode = deviceCode
                self.start(load: load)
            }
        } onCancel: {
            Task { @MainActor in self.finish(.failure(CancellationError())) }
        }
    }

    private func start(load: (@MainActor (WKWebView) -> Void)?) {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = dataStore
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = true
        switch flow.exchange {
        case let .redirect(redirect):
            // A popup's configuration keeps it.
            configuration.applicationNameForUserAgent = redirect.userAgent
            let webView = makeWindow(configuration: configuration, primary: true).webView
            if let load { load(webView) } else { webView.load(URLRequest(url: redirect.loginURL())) }
        case let .conversation(begin):
            configuration.userContentController.addUserScript(Self.pageBridge)
            configuration.userContentController.add(self, name: Self.pageMessages)
            let webView = makeWindow(configuration: configuration, primary: true).webView
            Task {
                do {
                    let conversation = try await begin()
                    guard continuation != nil else { return }
                    self.conversation = conversation
                    webView.customUserAgent = conversation.userAgent()
                    if let load { load(webView) } else { try show(conversation.page(), in: webView) }
                } catch {
                    // The storefront's own error tells why, as its model words it.
                    finish(.failure(error))
                }
            }
        case .browserConversation, .xboxPasskey:
            // The static authorize sends these sign-ins to Chrome.
            finish(.failure(WebAuthenticationError.passkeyBrowserMissing))
        case let .device(begin):
            // No window: the browser is where the player approves the code.
            deviceTask = Task {
                do {
                    let signIn = try await begin()
                    guard continuation != nil else { return }
                    guard let url = URL(string: signIn.verificationUri()),
                          url.scheme == "https" else {
                        throw WebAuthenticationError.invalidResponse(flow.store)
                    }
                    deviceSignIn = signIn
                    announceDeviceCode?(DeviceCode(code: signIn.userCode(), url: url))
                    let record = try await signIn.wait()
                    finish(.success(record))
                } catch {
                    finish(.failure(error))
                }
            }
        }
    }

    private func show(_ page: XboxSignInPage, in webView: WKWebView) throws {
        guard let url = URL(string: page.url) else { throw WebAuthenticationError.invalidResponse(flow.store) }
        var request = URLRequest(url: url)
        for (name, value) in page.headers { request.setValue(value, forHTTPHeaderField: name) }
        webView.load(request)
    }

    /// Runs what a conversation has to say in the page, whose answer, if
    /// any, is a message of its own.
    private func run(_ script: String, in webView: WKWebView) {
        webView.evaluateJavaScript(script, completionHandler: nil)
    }

    /// A page of the primary window said `message.body` to its host. The
    /// conversation hears where it came from, and judges that itself.
    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard continuation != nil, let conversation, let webView = message.webView,
              let window = window(for: webView), window.isPrimary, message.frameInfo.isMainFrame,
              let said = message.body as? String else { return }
        let source = message.frameInfo.securityOrigin
        let origin = "\(source.protocol)://\(source.host)" + (source.port == 0 ? "" : ":\(source.port)")
        let page = webView.url
        Task {
            // An answer that takes its time is the storefront signing the
            // account in: the window says so over a page that has nothing
            // left to show.
            let slow = Task {
                try await Task.sleep(for: .milliseconds(400))
                window.showProgress(flow.store.string(.connecting))
            }
            do {
                let step = try await conversation.posted(origin: origin, message: said)
                slow.cancel()
                guard continuation != nil else { return }
                switch step {
                case .wait:
                    window.showPage()
                case let .run(script):
                    window.showPage()
                    if webView.url == page { run(script, in: webView) }
                case let .open(page):
                    try show(page, in: webView)
                case let .done(authorizationCode):
                    finish(.success(authorizationCode))
                }
            } catch {
                slow.cancel()
                finish(.failure(error))
            }
        }
    }

    private func makeWindow(configuration: WKWebViewConfiguration, primary: Bool) -> LoginWindow {
        let window = LoginWindow(configuration: configuration, store: flow.store, primary: primary)
        window.delegate = self
        window.webView.navigationDelegate = self
        window.webView.uiDelegate = self
        // A popup of a conversation is the same window to its pages.
        if !primary { window.webView.customUserAgent = conversation?.userAgent() }
        windows.append(window)
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        return window
    }

    private func finish(_ result: Result<String, Error>) {
        guard let continuation else { return }
        self.continuation = nil
        // A sign-in that waits on a code stops waiting and stops polling
        // Microsoft in Rust.
        deviceSignIn?.cancel()
        deviceSignIn = nil
        deviceTask?.cancel()
        deviceTask = nil
        announceDeviceCode = nil
        let closing = windows
        windows = []
        for window in closing {
            window.delegate = nil
            window.webView.navigationDelegate = nil
            window.webView.uiDelegate = nil
            window.webView.stopLoading()
            // The pages' controller holds this attempt as long as it hears them.
            window.webView.configuration.userContentController.removeAllScriptMessageHandlers()
            window.close()
        }
        continuation.resume(with: result)
    }

    private func window(for webView: WKWebView) -> LoginWindow? {
        windows.first { $0.webView === webView }
    }

    func windowWillClose(_ notification: Notification) {
        guard let closed = notification.object as? LoginWindow,
              windows.contains(where: { $0 === closed }) else { return }
        if closed.isPrimary {
            finish(.failure(CancellationError()))
        } else {
            closed.webView.stopLoading()
            closed.webView.navigationDelegate = nil
            closed.webView.uiDelegate = nil
            windows.removeAll { $0 === closed }
            windows.first?.makeKeyAndOrderFront(nil)
        }
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
    ) {
        guard continuation != nil, window(for: webView) != nil,
              let url = navigationAction.request.url else {
            decisionHandler(.cancel)
            return
        }
        if navigationAction.targetFrame?.isMainFrame == true {
            do {
                if let code = try redirect?.code(url) {
                    decisionHandler(.cancel)
                    finish(.success(code))
                    return
                }
            } catch {
                decisionHandler(.cancel)
                finish(.failure(WebAuthenticationError.invalidResponse(flow.store)))
                return
            }
            // Never show the raw JSON endpoint, even briefly, if the
            // storefront returns that variant instead of its callback.
            if isJSONEndpoint(url) {
                window(for: webView)?.showProgress(flow.store.string(.connecting))
            }
        }
        // Cloudflare's captcha, which holds GOG's sign-in button disabled
        // until it hands over its token, builds its frames as `about:srcdoc`.
        guard url.scheme == "https" || url.absoluteString == "about:blank"
                || (url.absoluteString == "about:srcdoc" && navigationAction.targetFrame?.isMainFrame == false) else {
            decisionHandler(.cancel)
            if navigationAction.targetFrame?.isMainFrame == true {
                finish(.failure(WebAuthenticationError.unsupportedPage(flow.store)))
            }
            return
        }
        decisionHandler(.allow)
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationResponse: WKNavigationResponse,
        decisionHandler: @escaping @MainActor @Sendable (WKNavigationResponsePolicy) -> Void
    ) {
        guard continuation != nil, window(for: webView) != nil,
              navigationResponse.canShowMIMEType else {
            decisionHandler(.cancel)
            if continuation != nil { finish(.failure(WebAuthenticationError.unsupportedPage(flow.store))) }
            return
        }
        if navigationResponse.isForMainFrame,
           let url = navigationResponse.response.url,
           isJSONEndpoint(url) {
            window(for: webView)?.showProgress(flow.store.string(.connecting))
        }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        guard continuation != nil, let window = window(for: webView), let url = webView.url else { return }
        window.setHost(url.host)
        if !isJSONEndpoint(url) { window.showPage() }
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard continuation != nil, let window = window(for: webView), let url = webView.url else { return }
        guard let redirect, redirect.isJSONEndpoint(url) else {
            window.showPage()
            // What a conversation asks of a page that loaded, which answers
            // in a message.
            if window.isPrimary, let script = conversation?.loaded(url: url.absoluteString) {
                run(script, in: webView)
            }
            return
        }
        // Evaluate only the final, allowlisted authorization response. The
        // script never runs on sign-in forms and never reads passwords/cookies.
        webView.evaluateJavaScript("document.body.innerText") { [weak self, weak webView] body, error in
            guard let self, let webView, self.continuation != nil,
                  self.window(for: webView) != nil, webView.url == url else { return }
            guard error == nil, let json = body as? String else {
                self.finish(.failure(WebAuthenticationError.invalidResponse(self.flow.store)))
                return
            }
            do {
                let code = try redirect.codeFromJSON(json, url)
                self.finish(.success(code))
            } catch {
                self.finish(.failure(WebAuthenticationError.invalidResponse(self.flow.store)))
            }
        }
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        failNavigation(webView, error: error)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        failNavigation(webView, error: error)
    }

    private func failNavigation(_ webView: WKWebView, error: Error) {
        guard continuation != nil, window(for: webView) != nil else { return }
        let error = error as NSError
        if error.domain == NSURLErrorDomain && error.code == NSURLErrorCancelled { return }
        finish(.failure(WebAuthenticationError.network(flow.store)))
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        if window(for: webView) != nil { finish(.failure(WebAuthenticationError.network(flow.store))) }
    }

    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        guard continuation != nil, window(for: webView) != nil,
              navigationAction.targetFrame == nil, windows.count < 4,
              let url = navigationAction.request.url,
              url.scheme == "https" || url.absoluteString == "about:blank" else { return nil }
        // Use WebKit's supplied configuration so popup sign-in retains its
        // opener and the same ephemeral cookie store.
        return makeWindow(configuration: configuration, primary: false).webView
    }

    func webViewDidClose(_ webView: WKWebView) {
        window(for: webView)?.close()
    }
}

extension XboxDeviceSignIn: DeviceCodeSignIn {}

extension WebAccountSessionProtocol {
    /// Only Xbox's page flow adds a Store ticket; test sessions and the
    /// other storefronts have none to add.
    func needsPageSignIn() -> Bool { false }
}

@MainActor
private final class LoginWindow: NSWindow {
    let webView: WKWebView
    let isPrimary: Bool
    private let store: WebSignInStore
    private let hostLabel = NSTextField(labelWithString: "")
    private let loading = NSProgressIndicator()
    private let statusLabel = NSTextField(labelWithString: "")
    private let progress = NSStackView()

    init(configuration: WKWebViewConfiguration, store: WebSignInStore, primary: Bool) {
        webView = WKWebView(frame: .zero, configuration: configuration)
        isPrimary = primary
        self.store = store
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: 540, height: 720),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        title = store.string(.title)
        isReleasedWhenClosed = false
        minSize = NSSize(width: 480, height: 560)
        let content = NSView()
        contentView = content
        hostLabel.stringValue = store.string(.host)
        hostLabel.font = .systemFont(ofSize: 12, weight: .medium)
        hostLabel.textColor = .secondaryLabelColor
        hostLabel.alignment = .center
        hostLabel.lineBreakMode = .byTruncatingMiddle
        loading.style = .spinning
        loading.controlSize = .regular
        statusLabel.font = .systemFont(ofSize: 13)
        statusLabel.textColor = .secondaryLabelColor
        progress.orientation = .vertical
        progress.alignment = .centerX
        progress.spacing = 16
        progress.addArrangedSubview(loading)
        progress.addArrangedSubview(statusLabel)
        for view in [hostLabel, webView, progress] {
            view.translatesAutoresizingMaskIntoConstraints = false
            content.addSubview(view)
        }
        NSLayoutConstraint.activate([
            hostLabel.topAnchor.constraint(equalTo: content.topAnchor, constant: 10),
            hostLabel.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 16),
            hostLabel.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -16),
            webView.topAnchor.constraint(equalTo: hostLabel.bottomAnchor, constant: 10),
            webView.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            webView.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            progress.centerXAnchor.constraint(equalTo: webView.centerXAnchor),
            progress.centerYAnchor.constraint(equalTo: webView.centerYAnchor),
        ])
        showProgress(store.string(.loading))
    }

    func setHost(_ host: String?) { hostLabel.stringValue = host ?? store.string(.host) }

    func showProgress(_ message: String) {
        webView.isHidden = true
        statusLabel.stringValue = message
        progress.isHidden = false
        loading.startAnimation(nil)
    }

    func showPage() {
        webView.isHidden = false
        progress.isHidden = true
        loading.stopAnimation(nil)
    }
}
