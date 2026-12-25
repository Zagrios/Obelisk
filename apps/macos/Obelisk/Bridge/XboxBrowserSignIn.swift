import AppKit
import Darwin
import Foundation
import OSLog

private let browserLog = Logger(subsystem: AppIdentity.storageIdentifier, category: "XboxBrowser")

/// Runs Xbox's Microsoft page sign-in in an installed Chrome, whose passkeys
/// use the login items in the player's iCloud Keychain. A WKWebView only uses
/// passkeys for its app's associated domains, which Microsoft's sign-in page
/// is not, so the page cannot use them there. Chrome is given a temporary
/// profile and driven through the DevTools Protocol: the page's headers and
/// its `window.external.notify` bridge reach Rust exactly as they do from
/// Obelisk's own window, and the profile and browser close afterwards.
/// Nothing from the player's Chrome profile is used, least of all a password.
@MainActor
final class XboxBrowserAuthentication {
    private let begin: @Sendable () async throws -> any XboxSignInProtocol
    private var continuation: CheckedContinuation<String, Error>?
    private var conversation: (any XboxSignInProtocol)?
    private var browser: ChromeBrowser?
    private var client: ChromeDevToolsClient?
    private var startTask: Task<Void, Never>?
    private var messageTask: Task<Void, Never>?
    private var finished = false
    private var mainFrameID: String?
    private var mainContextIDs: Set<Int> = []
    private var pendingBindings: [(contextID: Int, origin: String, message: String)] = []
    private var currentURL = ""
    private var pendingPage: XboxSignInPage?
    private var monitorTask: Task<Void, Never>?
    private var collectedPostPage = false
    private var messages: [(origin: String, message: String)] = []
    private var processingMessages = false
    private var terminationObserver: NSObjectProtocol?

    init(begin: @escaping @Sendable () async throws -> any XboxSignInProtocol) {
        self.begin = begin
    }

    static func authorize(
        begin: @escaping @Sendable () async throws -> any XboxSignInProtocol
    ) async throws -> String {
        try await XboxBrowserAuthentication(begin: begin).authorize()
    }

    func authorize() async throws -> String {
        try await withTaskCancellationHandler {
            try Task.checkCancellation()
            return try await withCheckedThrowingContinuation { continuation in
                self.continuation = continuation
                // Quitting Obelisk closes the browser it opened, as it closes
                // its own sign-in window.
                terminationObserver = NotificationCenter.default.addObserver(
                    forName: NSApplication.willTerminateNotification, object: nil, queue: .main
                ) { [weak self] _ in
                    MainActor.assumeIsolated {
                        self?.finish(.failure(CancellationError()))
                    }
                }
                if Task.isCancelled {
                    finish(.failure(CancellationError()))
                    return
                }
                startTask = Task { @MainActor in await self.start() }
            }
        } onCancel: {
            Task { @MainActor in self.finish(.failure(CancellationError())) }
        }
    }

    private func start() async {
        do {
            guard !finished, !Task.isCancelled else { return }
            let browser = try await ChromeBrowser.launch()
            guard !finished else {
                browser.close()
                return
            }
            self.browser = browser
            let client = try await ChromeDevToolsClient.connect(
                to: browser,
                onEvent: { [weak self] method, params in
                    self?.receive(method: method, params: params)
                },
                onClosed: { [weak self] in
                    self?.finish(.failure(CancellationError()))
                }
            )
            guard !finished else {
                client.close()
                return
            }
            self.client = client
            let conversation = try await begin()
            try Task.checkCancellation()
            guard !finished else { return }
            self.conversation = conversation
            try await prepare(conversation: conversation)
            guard !finished else { return }
            startMonitor()
            try await navigate(to: conversation.page())
        } catch {
            if !(error is CancellationError) {
                browserLog.error("Start failed: \(String(describing: type(of: error)), privacy: .public)")
            }
            finish(.failure(Self.mapped(error)))
        }
    }

    private func prepare(conversation: any XboxSignInProtocol) async throws {
        guard let client else { throw WebAuthenticationError.network(.xbox) }
        try await client.send("Page.enable")
        guard let tree = try await client.send("Page.getFrameTree"),
              let frame = tree["frameTree"]?["frame"],
              let id = frame["id"]?.stringValue else {
            throw WebAuthenticationError.invalidResponse(.xbox)
        }
        mainFrameID = id
        try await client.send("Runtime.enable")

        try await client.send("Fetch.enable", [
            "patterns": .array([.object([
                "resourceType": .string("Document"),
                "requestStage": .string("Request"),
            ])]),
        ])
        try await client.send("Runtime.addBinding", ["name": .string("__obeliskNotify")])
        try await client.send("Page.addScriptToEvaluateOnNewDocument", ["source": .string(Self.pageBridge)])
        try await client.send("Emulation.setUserAgentOverride", [
            "userAgent": .string(conversation.userAgent()),
            "platform": .string("Win32"),
        ])
    }

    private func navigate(to page: XboxSignInPage) async throws {
        guard let url = Self.microsoftURL(page.url) else {
            throw WebAuthenticationError.invalidResponse(.xbox)
        }
        try await load(url, page: page)
    }

    /// Navigates the tab; `page`'s headers are added to the next document
    /// request when it is the page flow's own page.
    private func load(_ url: URL, page: XboxSignInPage? = nil) async throws {
        guard let client else { throw WebAuthenticationError.network(.xbox) }
        pendingPage = page
        let result = try await client.send("Page.navigate", ["url": .string(url.absoluteString)])
        if let failure = result?["errorText"]?.stringValue, !failure.isEmpty {
            throw WebAuthenticationError.network(.xbox)
        }
    }

    private func receive(method: String, params: CDPValue) {
        guard !finished else { return }
        switch method {
        case "Page.frameNavigated":
            guard let frame = params["frame"],
                  frame["parentId"] == nil || frame["parentId"] == .null,
                  let url = frame["url"]?.stringValue else { return }
            if url.hasPrefix("chrome-error://") {
                finish(.failure(WebAuthenticationError.network(.xbox)))
                return
            }
            currentURL = url
            collectedPostPage = false
            browserLog.debug("Main frame: \(URL(string: url)?.path ?? "?", privacy: .public)")
        case "Page.navigatedWithinDocument":
            if let url = params["url"]?.stringValue {
                currentURL = url
            }
        case "Page.loadEventFired":
            browserLog.debug("Load: \(URL(string: self.currentURL)?.path ?? "?", privacy: .public)")
        case "Runtime.executionContextsCleared":
            mainContextIDs.removeAll()
            pendingBindings.removeAll()
        case "Runtime.executionContextCreated":
            guard let context = params["context"],
                  let id = context["id"]?.intValue,
                  let aux = context["auxData"],
                  let frameID = aux["frameId"]?.stringValue,
                  frameID == mainFrameID else { return }
            let isDefault = aux["isDefault"]?.boolValue == true
            mainContextIDs.insert(id)
            browserLog.debug("Context \(id, privacy: .public) main default=\(isDefault, privacy: .public)")
            if isDefault {
                let ready = pendingBindings.filter { $0.contextID == id }
                pendingBindings.removeAll { $0.contextID == id }
                for binding in ready {
                    enqueue(origin: binding.origin, message: binding.message)
                }
            }
        case "Runtime.executionContextDestroyed":
            if let id = params["executionContextId"]?.intValue {
                mainContextIDs.remove(id)
            }
        case "Runtime.bindingCalled":
            guard let name = params["name"]?.stringValue, name == "__obeliskNotify",
                  let payload = params["payload"]?.stringValue,
                  let contextID = params["executionContextId"]?.intValue,
                  let message = Self.bindingMessage(from: payload) else { return }
            let origin = Self.origin(of: currentURL)
            browserLog.debug("Binding from context \(contextID, privacy: .public) known=\(self.mainContextIDs.contains(contextID), privacy: .public)")
            if mainContextIDs.contains(contextID) {
                enqueue(origin: origin, message: message)
            } else if pendingBindings.count < 24 {
                pendingBindings.append((contextID, origin, message))
            }
        case "Fetch.requestPaused":
            pauseRequest(params)
        case "Page.javascriptDialogOpening":
            guard let client else { return }
            Task { @MainActor in
                try? await client.send("Page.handleJavaScriptDialog", ["accept": .bool(true)])
            }
        case "Inspector.targetCrashed":
            finish(.failure(WebAuthenticationError.network(.xbox)))
        default:
            break
        }
    }

    /// Watches the page Microsoft navigates to. Its signed-in page defines
    /// `ServerData` and waits for its host to ask for it; reading it over the
    /// DevTools session for Rust is the same hand-over the WKWebView window
    /// makes with `window.external.notify`, and does not depend on the
    /// page's binding delivery after the passkey's cross-site redirects.
    private func startMonitor() {
        guard monitorTask == nil else { return }
        monitorTask = Task { @MainActor in
            defer { self.monitorTask = nil }
            while !Task.isCancelled, !self.finished {
                if let client = self.client, let conversation = self.conversation {
                    do {
                        let location = try await client.send("Runtime.evaluate", [
                            "expression": .string("location.href"),
                            "returnByValue": .bool(true),
                        ])
                        if let href = location?["result"]?["value"]?.stringValue {
                            if let script = conversation.proofScript(url: href) {
                                if !self.collectedPostPage {
                                    let read = try await client.send("Runtime.evaluate", [
                                        "expression": .string(script),
                                        "returnByValue": .bool(true),
                                    ])
                                    if let data = read?["result"]?["value"]?.stringValue, !data.isEmpty {
                                        self.collectedPostPage = true
                                        browserLog.notice("Signed-in page data: \(data.utf8.count, privacy: .public) bytes")
                                        self.enqueue(origin: Self.origin(of: href), message: data)
                                    }
                                }
                            } else {
                                self.collectedPostPage = false
                            }
                        }
                    } catch is CancellationError {
                        return
                    } catch {
                        browserLog.debug("Monitor: \(String(describing: type(of: error)), privacy: .public)")
                    }
                }
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
    }

    private func enqueue(origin: String, message: String) {
        messages.append((origin, message))
        guard !processingMessages else { return }
        processingMessages = true
        messageTask = Task { @MainActor in await self.processMessages() }
    }

    private func processMessages() async {
        defer {
            processingMessages = false
            messageTask = nil
        }
        while !finished, !messages.isEmpty {
            let next = messages.removeFirst()
            guard let conversation else { return }
            do {
                let step = try await conversation.posted(origin: next.origin, message: next.message)
                guard !finished else { return }
                switch step {
                case .wait:
                    break
                case let .run(script):
                    do {
                        try await client?.send("Runtime.evaluate", ["expression": .string(script)])
                    } catch {
                        // The page can move before the script runs; WebKit's
                        // host call also leaves that answer to the page.
                        browserLog.debug("Run script: \(String(describing: type(of: error)), privacy: .public)")
                    }
                case let .open(page):
                    browserLog.notice("Approval page: \(URL(string: page.url)?.path ?? "?", privacy: .public)")
                    try await navigate(to: page)
                case let .done(record):
                    finish(.success(record))
                    return
                }
            } catch {
                if !(error is CancellationError) {
                    browserLog.error("Message failed: \(String(describing: error), privacy: .public)")
                }
                finish(.failure(Self.mapped(error)))
                return
            }
        }
    }

    /// Answers a paused document request, adding the headers Rust gave its
    /// page to the main frame's own page. All other requests continue
    /// untouched, so Microsoft's CDN scripts still load normally.
    private func pauseRequest(_ params: CDPValue) {
        guard let client, let requestID = params["requestId"]?.stringValue else { return }
        let request = params["request"]
        let url = request?["url"]?.stringValue
        let isMainFrame = params["frameId"]?.stringValue == mainFrameID
        var headers = (request?["headers"]?.objectValue ?? [:]).compactMapValues(\.stringValue)
        var asked = false
        if isMainFrame, let pending = pendingPage, let url, Self.samePage(pending.url, url) {
            pendingPage = nil
            if !pending.headers.isEmpty {
                asked = true
                for (name, value) in pending.headers {
                    let stale = headers.keys.filter {
                        $0.caseInsensitiveCompare(name) == .orderedSame
                    }
                    for key in stale {
                        headers.removeValue(forKey: key)
                    }
                    headers[name] = value
                }
            }
        }
        let added = asked
            ? headers.map { CDPValue.object(["name": .string($0.key), "value": .string($0.value)]) }
            : nil
        Task { @MainActor in
            do {
                var command: [String: CDPValue] = ["requestId": .string(requestID)]
                if let added { command["headers"] = .array(added) }
                try await client.send("Fetch.continueRequest", command)
            } catch {
                if asked {
                    try? await client.send("Fetch.continueRequest", ["requestId": .string(requestID)])
                }
            }
        }
    }

    private func finish(_ result: Result<String, Error>) {
        guard let continuation else { return }
        self.continuation = nil
        finished = true
        if let terminationObserver {
            NotificationCenter.default.removeObserver(terminationObserver)
        }
        terminationObserver = nil
        startTask?.cancel()
        startTask = nil
        messageTask?.cancel()
        messageTask = nil
        monitorTask?.cancel()
        monitorTask = nil
        pendingBindings.removeAll()
        messages.removeAll()
        processingMessages = false
        client?.close()
        client = nil
        browser?.close()
        browser = nil
        conversation = nil
        pendingPage = nil
        continuation.resume(with: result)
    }

    /// The page's host functions, as `WebAuthentication` gives Microsoft's
    /// pages in WebKit: `window.external.notify` sends the text to the host,
    /// which answers by running the script Rust names.
    private static let pageBridge = """
        (function () {
            if (window.top !== window) return;
            var notify = function (message) {
                try { window.__obeliskNotify(String(message)); } catch (error) {}
            };
            try { window.external.notify = notify; } catch (error) {}
            if (!window.external || typeof window.external.notify !== 'function') {
                try {
                    Object.defineProperty(window, 'external', {
                        value: { notify: notify }, configurable: true, writable: true
                    });
                } catch (error) {}
            }
        })();
        """

    /// The DevTools binding sends the page's text as a JSON string.
    private static func bindingMessage(from payload: String) -> String? {
        guard let data = payload.data(using: .utf8),
              let message = try? JSONDecoder().decode(String.self, from: data) else { return nil }
        return message
    }

    private static func origin(of url: String) -> String {
        guard let components = URLComponents(string: url),
              let scheme = components.scheme, let host = components.host else { return "" }
        if let port = components.port { return "\(scheme)://\(host):\(port)" }
        return "\(scheme)://\(host)"
    }

    /// A Microsoft sign-in url: HTTPS, no port or credentials, on one of
    /// Microsoft's own hosts.
    private static func microsoftURL(_ value: String) -> URL? {
        guard let components = URLComponents(string: value),
              components.scheme?.lowercased() == "https",
              let host = components.host?.lowercased(), !host.isEmpty,
              components.port == nil,
              components.user == nil, components.password == nil else { return nil }
        let hosts = ["live.com", "microsoft.com", "microsoftonline.com"]
        return hosts.contains { host == $0 || host.hasSuffix("." + $0) } ? components.url : nil
    }

    private static func samePage(_ first: String, _ second: String) -> Bool {
        if first == second { return true }
        guard let a = URLComponents(string: first), let b = URLComponents(string: second) else { return false }
        return a.scheme == b.scheme && a.host == b.host && a.port == b.port
            && a.percentEncodedPath == b.percentEncodedPath
            && a.percentEncodedQuery == b.percentEncodedQuery
    }

    /// Keeps Microsoft's own refusal and worded errors, maps transport
    /// failures of the browser's protocol to the page's network error, and
    /// lets closing the browser be a normal cancellation.
    private static func mapped(_ error: Error) -> Error {
        if error is CancellationError || error is WebAuthenticationError { return error }
        if case let account as WebAccountError = error { return account }
        return WebAuthenticationError.network(.xbox)
    }
}

/// One Chrome started for a sign-in, on a profile of its own under the
/// temporary folder. Only this process is stopped; the player's Chrome and
/// profile are never touched.
@MainActor
final class ChromeBrowser {
    let process: Process
    let profile: URL
    let port: Int
    let webSocketURL: URL

    private init(process: Process, profile: URL, port: Int, webSocketURL: URL) {
        self.process = process
        self.profile = profile
        self.port = port
        self.webSocketURL = webSocketURL
    }

    static func launch() async throws -> ChromeBrowser {
        guard let executable = browserExecutable() else {
            throw WebAuthenticationError.passkeyBrowserMissing
        }
        let files = FileManager.default
        let profile = files.temporaryDirectory.appending(
            path: "obelisk-xbox-\(UUID().uuidString)", directoryHint: .isDirectory)
        do {
            try files.createDirectory(
                at: profile, withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700]
            )
        } catch {
            throw WebAuthenticationError.passkeyBrowserMissing
        }
        let process = Process()
        process.executableURL = executable
        process.arguments = [
            "--user-data-dir=\(profile.path)",
            "--remote-debugging-port=0",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--disable-default-apps",
            "--disable-features=Translate,MediaRouter,OptimizationHints",
            "--window-size=640,840",
            "about:blank",
        ]
        let null = FileHandle.nullDevice
        process.standardInput = null
        process.standardOutput = null
        process.standardError = null
        do {
            try process.run()
        } catch {
            try? files.removeItem(at: profile)
            throw WebAuthenticationError.passkeyBrowserMissing
        }
        let activePort = profile.appending(path: "DevToolsActivePort")
        let deadline = Date().addingTimeInterval(12)
        while Date() < deadline {
            if Task.isCancelled {
                Self.forceStop(process)
                try? files.removeItem(at: profile)
                throw CancellationError()
            }
            if !process.isRunning { break }
            if let contents = try? String(contentsOf: activePort, encoding: .utf8) {
                let lines = contents.split(whereSeparator: \.isNewline).map(String.init)
                if let first = lines.first, let port = Int(first),
                   let url = URL(string: "ws://127.0.0.1:\(port)\(lines.count > 1 ? lines[1] : "/devtools/browser")") {
                    return ChromeBrowser(process: process, profile: profile, port: port, webSocketURL: url)
                }
            }
            do {
                try await Task.sleep(for: .milliseconds(80))
            } catch {
                Self.forceStop(process)
                try? files.removeItem(at: profile)
                throw CancellationError()
            }
        }
        Self.forceStop(process)
        try? files.removeItem(at: profile)
        if Task.isCancelled { throw CancellationError() }
        throw WebAuthenticationError.passkeyBrowserMissing
    }

    /// Stops a browser that never became usable, without waiting for a
    /// sign-in that is not there.
    private static func forceStop(_ process: Process) {
        guard process.isRunning else { return }
        kill(process.processIdentifier, SIGKILL)
    }

    /// Ends this login's browser and removes its temporary profile.
    func close() {
        let process = self.process
        let profile = self.profile
        let wasRunning = process.isRunning
        if wasRunning { process.terminate() }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(wasRunning ? 700 : 50))
            if process.isRunning {
                kill(process.processIdentifier, SIGKILL)
                try? await Task.sleep(for: .milliseconds(150))
            }
            try? FileManager.default.removeItem(at: profile)
        }
    }

    /// Chrome, or another Chromium browser that keeps passkeys, in the
    /// applications folder or the player's Applications folder.
    private static func browserExecutable() -> URL? {
        let identifiers = [
            "com.google.Chrome",
            "com.google.Chrome.beta",
            "com.google.Chrome.canary",
            "org.chromium.Chromium",
            "com.microsoft.edgemac",
            "com.brave.Browser",
        ]
        for identifier in identifiers {
            if let app = NSWorkspace.shared.urlForApplication(withBundleIdentifier: identifier),
               let executable = Bundle(url: app)?.executableURL {
                return executable
            }
        }
        let home = FileManager.default.homeDirectoryForCurrentUser
        let paths = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            home.appending(path: "Applications/Google Chrome.app/Contents/MacOS/Google Chrome").path,
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            home.appending(path: "Applications/Chromium.app/Contents/MacOS/Chromium").path,
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            home.appending(path: "Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge").path,
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            home.appending(path: "Applications/Brave Browser.app/Contents/MacOS/Brave Browser").path,
        ]
        return paths.first { FileManager.default.isExecutableFile(atPath: $0) }
            .map { URL(fileURLWithPath: $0) }
    }
}

/// The page's Chrome DevTools Protocol connection, on the browser's endpoint
/// with a flattened session for its first tab.
@MainActor
final class ChromeDevToolsClient {
    private let session: URLSession
    private let task: URLSessionWebSocketTask
    private let onEvent: @MainActor (String, CDPValue) -> Void
    private let onClosed: @MainActor () -> Void
    private var receiveTask: Task<Void, Never>?
    private var nextID = 1
    private var pending: [Int: CheckedContinuation<CDPValue?, Error>] = [:]
    private var closed = false
    var sessionID: String?
    private(set) var targetID: String?

    private init(
        session: URLSession, task: URLSessionWebSocketTask,
        onEvent: @escaping @MainActor (String, CDPValue) -> Void,
        onClosed: @escaping @MainActor () -> Void
    ) {
        self.session = session
        self.task = task
        self.onEvent = onEvent
        self.onClosed = onClosed
    }

    static func connect(
        to browser: ChromeBrowser,
        onEvent: @escaping @MainActor (String, CDPValue) -> Void,
        onClosed: @escaping @MainActor () -> Void
    ) async throws -> ChromeDevToolsClient {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 4 * 60 * 60
        configuration.timeoutIntervalForResource = 4 * 60 * 60
        let session = URLSession(configuration: configuration)
        let task = session.webSocketTask(with: browser.webSocketURL)
        let client = ChromeDevToolsClient(session: session, task: task, onEvent: onEvent, onClosed: onClosed)
        task.resume()
        client.receiveTask = Task { @MainActor [weak client] in
            await client?.receiveLoop()
        }
        do {
            let targets = try await client.send("Target.getTargets")
            let pages = targets?["targetInfos"]?.arrayValue?.filter {
                $0["type"]?.stringValue == "page"
            } ?? []
            var targetID = (pages.first { $0["url"]?.stringValue == "about:blank" } ?? pages.first)?["targetId"]?.stringValue
            if targetID == nil {
                let created = try await client.send("Target.createTarget", ["url": .string("about:blank")])
                targetID = created?["targetId"]?.stringValue
            }
            guard let targetID else { throw WebAuthenticationError.invalidResponse(.xbox) }
            let attached = try await client.send("Target.attachToTarget", [
                "targetId": .string(targetID),
                "flatten": .bool(true),
            ])
            guard let sessionID = attached?["sessionId"]?.stringValue else {
                throw WebAuthenticationError.invalidResponse(.xbox)
            }
            client.sessionID = sessionID
            client.targetID = targetID
            // Closing Chrome's window destroys its page target: the sign-in
            // ends then, as it does when Obelisk's own window closes.
            _ = try? await client.send(
                "Target.setDiscoverTargets", ["discover": .bool(true)], onBrowser: true
            )
            return client
        } catch {
            client.close()
            throw error
        }
    }

    func send(
        _ method: String, _ params: [String: CDPValue] = [:], onBrowser: Bool = false
    ) async throws -> CDPValue? {
        guard !closed else { throw CancellationError() }
        let id = nextID
        nextID += 1
        var payload: [String: CDPValue] = [
            "id": .number(Double(id)),
            "method": .string(method),
        ]
        if !onBrowser, let sessionID { payload["sessionId"] = .string(sessionID) }
        if !params.isEmpty { payload["params"] = .object(params) }
        let data = try JSONEncoder().encode(CDPValue.object(payload))
        let text = String(decoding: data, as: UTF8.self)
        return try await withCheckedThrowingContinuation { continuation in
            pending[id] = continuation
            task.send(.string(text)) { [weak self] error in
                guard let error else { return }
                let message = error.localizedDescription
                Task { @MainActor in self?.fail(id, message: message) }
            }
        }
    }

    func close() {
        guard !closed else { return }
        closed = true
        receiveTask?.cancel()
        receiveTask = nil
        failPending()
        task.cancel(with: .goingAway, reason: nil)
        session.invalidateAndCancel()
    }

    private func receiveLoop() async {
        while !Task.isCancelled {
            let message: URLSessionWebSocketTask.Message
            do {
                message = try await task.receive()
            } catch {
                connectionClosed()
                return
            }
            guard !closed else { return }
            let data: Data
            switch message {
            case let .string(text): data = Data(text.utf8)
            case let .data(bytes): data = bytes
            @unknown default: continue
            }
            handle(data)
        }
    }

    private func handle(_ data: Data) {
        guard let envelope = try? JSONDecoder().decode(CDPEnvelope.self, from: data) else { return }
        if let id = envelope.id {
            guard let continuation = pending.removeValue(forKey: id) else { return }
            if let error = envelope.error {
                continuation.resume(throwing: CDPClientError(error))
            } else {
                continuation.resume(returning: envelope.result)
            }
            return
        }
        if let method = envelope.method {
            let params = envelope.params ?? .null
            if let sessionID, envelope.sessionId == sessionID {
                onEvent(method, params)
            } else if envelope.sessionId == nil {
                handleBrowserEvent(method: method, params: params)
            }
        }
    }

    private func handleBrowserEvent(method: String, params: CDPValue) {
        switch method {
        case "Target.detachedFromTarget":
            if let sessionID, params["sessionId"]?.stringValue == sessionID {
                connectionClosed()
            }
        case "Target.targetDestroyed":
            if let targetID, params["targetId"]?.stringValue == targetID {
                connectionClosed()
            }
        default:
            break
        }
    }

    private func fail(_ id: Int, message: String) {
        guard let continuation = pending.removeValue(forKey: id) else { return }
        continuation.resume(throwing: CDPClientError(message: message))
    }

    private func failPending() {
        let waiting = pending
        pending.removeAll()
        for (_, continuation) in waiting {
            continuation.resume(throwing: CancellationError())
        }
    }

    private func connectionClosed() {
        guard !closed else { return }
        closed = true
        receiveTask = nil
        failPending()
        session.invalidateAndCancel()
        onClosed()
    }
}

private struct CDPErrorPayload: Decodable, Sendable {
    let code: Int?
    let message: String?
}

private struct CDPClientError: Error, LocalizedError, Sendable {
    let code: Int?
    let message: String

    init(_ payload: CDPErrorPayload) {
        code = payload.code
        message = payload.message ?? "Chrome DevTools Protocol error"
    }

    init(message: String) {
        code = nil
        self.message = message
    }

    var errorDescription: String? { message }
}

private struct CDPEnvelope: Decodable {
    let id: Int?
    let result: CDPValue?
    let error: CDPErrorPayload?
    let method: String?
    let params: CDPValue?
    let sessionId: String?
}

/// The JSON the DevTools Protocol speaks, in values that cross the main
/// actor without untyped dictionaries.
enum CDPValue: Sendable, Codable, Equatable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([CDPValue])
    case object([String: CDPValue])

    init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() {
            self = .null
        } else if let value = try? container.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? container.decode(Double.self) {
            self = .number(value)
        } else if let value = try? container.decode(String.self) {
            self = .string(value)
        } else if let value = try? container.decode([CDPValue].self) {
            self = .array(value)
        } else if let value = try? container.decode([String: CDPValue].self) {
            self = .object(value)
        } else {
            throw DecodingError.dataCorruptedError(in: container, debugDescription: "Unsupported JSON value")
        }
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .null: try container.encodeNil()
        case let .bool(value): try container.encode(value)
        case let .number(value): try container.encode(value)
        case let .string(value): try container.encode(value)
        case let .array(value): try container.encode(value)
        case let .object(value): try container.encode(value)
        }
    }

    subscript(key: String) -> CDPValue? {
        if case let .object(values) = self { return values[key] }
        return nil
    }

    var stringValue: String? {
        if case let .string(value) = self { return value }
        return nil
    }

    var intValue: Int? {
        if case let .number(value) = self { return Int(value) }
        return nil
    }

    var boolValue: Bool? {
        if case let .bool(value) = self { return value }
        return nil
    }

    var arrayValue: [CDPValue]? {
        if case let .array(value) = self { return value }
        return nil
    }

    var objectValue: [String: CDPValue]? {
        if case let .object(value) = self { return value }
        return nil
    }
}
