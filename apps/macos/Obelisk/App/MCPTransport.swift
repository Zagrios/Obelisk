import Darwin
import Foundation
import Network

struct MCPHostResolution: Sendable {
    let address: String
    let wildcard: Bool
}

/// Resolves the configured binding host to the exact address handed to the
/// listener. Literal addresses and the wildcard are used as given; hostnames
/// and interface names resolve to one address, preferring IPv4 for localhost.
enum MCPHostResolver {
    static func immediate(_ host: String) -> MCPHostResolution? {
        if host == "*" {
            return MCPHostResolution(address: "::", wildcard: true)
        }
        var ipv4 = in_addr()
        if inet_pton(AF_INET, host, &ipv4) == 1 {
            return MCPHostResolution(address: host, wildcard: host == "0.0.0.0")
        }
        var ipv6 = in6_addr()
        if inet_pton(AF_INET6, host, &ipv6) == 1 {
            return MCPHostResolution(address: host, wildcard: host == "::")
        }
        if host.lowercased() == "localhost" {
            return MCPHostResolution(address: "127.0.0.1", wildcard: false)
        }
        return nil
    }

    static func isPlausibleHostname(_ host: String) -> Bool {
        guard !host.isEmpty, host.utf8.count <= 255, !host.utf8.contains(0) else { return false }
        return !host.unicodeScalars.contains { scalar in
            scalar.value <= 0x20 || scalar.value == 0x7F
        }
    }

    static func resolve(_ host: String) -> MCPHostResolution? {
        if let direct = immediate(host) { return direct }
        guard isPlausibleHostname(host) else { return nil }
        if let address = interfaceAddress(host) {
            return MCPHostResolution(address: address, wildcard: false)
        }

        var hints = addrinfo()
        hints.ai_family = AF_UNSPEC
        hints.ai_socktype = SOCK_STREAM
        var result: UnsafeMutablePointer<addrinfo>?
        let status = host.withCString { getaddrinfo($0, nil, &hints, &result) }
        if status == 0, let first = result {
            defer { freeaddrinfo(first) }
            var preferredIPv4: String?
            var preferredIPv6: String?
            var current: UnsafeMutablePointer<addrinfo>? = first
            while let info = current {
                let value = info.pointee
                if (value.ai_family == AF_INET || value.ai_family == AF_INET6), let address = value.ai_addr {
                    var buffer = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                    if getnameinfo(address, value.ai_addrlen, &buffer, socklen_t(buffer.count),
                                   nil, 0, NI_NUMERICHOST) == 0 {
                        let text = buffer.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }
                            .withUnsafeBufferPointer { String(decoding: $0, as: UTF8.self) }
                        if value.ai_family == AF_INET, preferredIPv4 == nil {
                            preferredIPv4 = text
                        } else if value.ai_family == AF_INET6, preferredIPv6 == nil {
                            preferredIPv6 = text
                        }
                    }
                }
                current = value.ai_next
            }
            if let preferredIPv4 { return MCPHostResolution(address: preferredIPv4, wildcard: false) }
            if let preferredIPv6 { return MCPHostResolution(address: preferredIPv6, wildcard: false) }
        }
        return nil
    }

    private static func interfaceAddress(_ name: String) -> String? {
        guard if_nametoindex(name) != 0 else { return nil }
        var head: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&head) == 0, let first = head else { return nil }
        defer { freeifaddrs(first) }
        var preferredIPv4: String?
        var preferredIPv6: String?
        var current: UnsafeMutablePointer<ifaddrs>? = first
        while let entry = current {
            let value = entry.pointee
            if let address = value.ifa_addr, String(cString: value.ifa_name) == name {
                let family = Int32(address.pointee.sa_family)
                if family == AF_INET || family == AF_INET6 {
                    var buffer = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                    let length = family == AF_INET
                        ? socklen_t(MemoryLayout<sockaddr_in>.size)
                        : socklen_t(MemoryLayout<sockaddr_in6>.size)
                    if getnameinfo(address, length, &buffer, socklen_t(buffer.count),
                                   nil, 0, NI_NUMERICHOST) == 0 {
                        let text = buffer.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }
                            .withUnsafeBufferPointer { String(decoding: $0, as: UTF8.self) }
                        if family == AF_INET, preferredIPv4 == nil {
                            preferredIPv4 = text
                        } else if family == AF_INET6, preferredIPv6 == nil {
                            preferredIPv6 = text
                        }
                    }
                }
            }
            current = value.ifa_next
        }
        return preferredIPv4 ?? preferredIPv6
    }
}

enum MCPSessionEvent: Sendable {
    case ready
    case bindFailed
    case request(id: UUID, request: MCPHTTPRequest)
}

@MainActor
final class MCPTransport {
    private var generation = 0
    private var session: MCPServerSession?
    private var retiring: MCPServerSession?
    private var resolutionTask: Task<Void, Never>?
    private var statusHandler: (@MainActor (MCPStatus) -> Void)?
    private var dispatchHandler: (@MainActor (String, MCPObject) async throws -> MCPObject)?
    private var context: MCPProtocolContext?
    private var pending: PendingStart?

    private struct PendingStart {
        let generation: Int
        let configuredHost: String
        let port: Int
        let bearer: String?
    }

    init() {}

    /// Applies a new listener identity. The previous listener and all of its
    /// connections stop before any validation or binding of the new endpoint,
    /// so a stopped, invalid or failed address never keeps receiving requests.
    func start(host: String, port: Int, bearer: String?,
               status: @escaping @MainActor (MCPStatus) -> Void,
               dispatch: @escaping @MainActor (String, MCPObject) async throws -> MCPObject) {
        cancelCurrent()
        generation &+= 1
        statusHandler = status
        dispatchHandler = dispatch

        guard !host.isEmpty, (1...65535).contains(port),
              bearer.map({ !$0.isEmpty }) ?? true else {
            context = nil
            status(.invalid)
            return
        }
        pending = PendingStart(generation: generation, configuredHost: host, port: port, bearer: bearer)
        resolvePending()
    }

    /// Cancellation is asynchronous. In particular, changing just the token
    /// must not race the old listener for the very same endpoint.
    private func resolvePending() {
        guard retiring == nil, let request = pending else { return }
        let host = request.configuredHost
        if let resolved = MCPHostResolver.immediate(host) {
            finishResolution(resolved, generation: request.generation)
        } else if MCPHostResolver.isPlausibleHostname(host) {
            resolutionTask = Task.detached(priority: .userInitiated) { [weak self] in
                let resolved = MCPHostResolver.resolve(host)
                guard !Task.isCancelled else { return }
                await self?.finishResolution(resolved, generation: request.generation)
            }
        } else {
            finishResolution(nil, generation: request.generation)
        }
    }

    func stop() {
        cancelCurrent()
        generation &+= 1
        context = nil
        dispatchHandler = nil
        let handler = statusHandler
        statusHandler = nil
        handler?(.off)
    }

    deinit {
        resolutionTask?.cancel()
        session?.stop()
    }

    private func cancelCurrent() {
        resolutionTask?.cancel()
        resolutionTask = nil
        pending = nil
        context = nil
        if let session {
            self.session = nil
            retiring = session
            session.stop { [weak self] in
                Task { @MainActor in
                    self?.retiring = nil
                    self?.resolvePending()
                }
            }
        }
    }

    private func finishResolution(_ resolved: MCPHostResolution?, generation expected: Int) {
        guard expected == generation, let pending, pending.generation == expected else { return }
        resolutionTask = nil
        self.pending = nil
        guard let resolved else {
            context = nil
            statusHandler?(.bindFailed)
            return
        }
        beginBinding(resolved, host: pending.configuredHost, port: pending.port,
                     bearer: pending.bearer, generation: expected)
    }

    private func beginBinding(_ resolved: MCPHostResolution, host: String, port: Int, bearer: String?,
                              generation expected: Int) {
        guard expected == generation else { return }
        guard let portValue = UInt16(exactly: port), let endpointPort = NWEndpoint.Port(rawValue: portValue) else {
            context = nil
            statusHandler?(.invalid)
            return
        }
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: NWEndpoint.Host(resolved.address),
                                                     port: endpointPort)
        let listener: NWListener
        do {
            listener = try NWListener(using: parameters)
        } catch {
            context = nil
            statusHandler?(.bindFailed)
            return
        }
        context = MCPProtocolContext(configuredHost: host, boundHost: resolved.address, port: port,
                                     wildcard: resolved.wildcard, bearer: bearer)
        let session = MCPServerSession(listener: listener,
                                       label: "com.zagrios.obelisk.mcp.transport.\(expected)") { [weak self] event in
            Task { @MainActor [weak self] in
                await self?.handle(event, generation: expected)
            }
        }
        self.session = session
        session.start()
    }

    private func handle(_ event: MCPSessionEvent, generation expected: Int) async {
        guard expected == generation else { return }
        switch event {
        case .ready:
            statusHandler?(.listening)
        case .bindFailed:
            session = nil
            context = nil
            statusHandler?(.bindFailed)
        case .request(let id, let request):
            guard let session, let context, let dispatch = dispatchHandler else { return }
            let outcome = MCPProtocol.prepare(request, context: context)
            let response: MCPHTTPResponse
            switch outcome {
            case .response(let value):
                response = value
            case .dispatch(let parsed):
                do {
                    let result = try await dispatch(parsed.method, parsed.params)
                    guard expected == generation, self.session === session else { return }
                    response = MCPProtocol.complete(parsed, result: result)
                } catch {
                    guard expected == generation, self.session === session else { return }
                    response = MCPProtocol.failure(parsed, error: error)
                }
            }
            guard expected == generation, self.session === session else { return }
            session.respond(response, to: id)
        }
    }
}

private final class MCPConnectionState {
    let connection: NWConnection
    var buffer = Data()
    var awaitingResponse = false
    var closed = false

    init(connection: NWConnection) {
        self.connection = connection
    }
}

private final class MCPServerSession: @unchecked Sendable {
    private let queue: DispatchQueue
    private let listener: NWListener
    private let onEvent: @Sendable (MCPSessionEvent) -> Void
    private var connections: [UUID: MCPConnectionState] = [:]
    private var stopped = false
    private var ready = false

    init(listener: NWListener, label: String, onEvent: @escaping @Sendable (MCPSessionEvent) -> Void) {
        self.listener = listener
        self.onEvent = onEvent
        self.queue = DispatchQueue(label: label, qos: .userInitiated)
    }

    func start() {
        queue.sync {
            guard !stopped else { return }
            listener.stateUpdateHandler = { [weak self] state in
                self?.listenerState(state)
            }
            listener.newConnectionHandler = { [weak self] connection in
                self?.accept(connection)
            }
            listener.start(queue: queue)
        }
    }

    func stop(whenCancelled: (@Sendable () -> Void)? = nil) {
        queue.sync {
            guard !stopped else {
                whenCancelled?()
                return
            }
            stopped = true
            listener.stateUpdateHandler = { state in
                if case .cancelled = state { whenCancelled?() }
            }
            listener.cancel()
            cancelAllConnections()
        }
    }

    func respond(_ response: MCPHTTPResponse, to id: UUID) {
        queue.async { [weak self] in
            self?.send(response, to: id)
        }
    }

    private func listenerState(_ state: NWListener.State) {
        guard !stopped else { return }
        switch state {
        case .setup:
            break
        case .ready:
            if !ready {
                ready = true
                onEvent(.ready)
            }
        case .failed, .waiting:
            stopped = true
            listener.stateUpdateHandler = nil
            listener.newConnectionHandler = nil
            listener.cancel()
            cancelAllConnections()
            onEvent(.bindFailed)
        case .cancelled:
            break
        @unknown default:
            break
        }
    }

    private func cancelAllConnections() {
        let states = Array(connections.values)
        connections.removeAll()
        for state in states where !state.closed {
            state.closed = true
            state.awaitingResponse = false
            state.connection.stateUpdateHandler = nil
            state.connection.cancel()
        }
    }

    private func accept(_ connection: NWConnection) {
        guard !stopped else {
            connection.cancel()
            return
        }
        let id = UUID()
        let state = MCPConnectionState(connection: connection)
        connections[id] = state
        connection.stateUpdateHandler = { [weak self] newState in
            self?.connectionState(id: id, state: newState)
        }
        connection.start(queue: queue)
        receive(id)
    }

    private func connectionState(id: UUID, state: NWConnection.State) {
        guard let connection = connections[id], !connection.closed else { return }
        switch state {
        case .failed, .waiting, .cancelled:
            close(id)
        default:
            break
        }
    }

    private func receive(_ id: UUID) {
        guard !stopped, let state = connections[id], !state.closed, !state.awaitingResponse else { return }
        state.connection.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) { [weak self] data, _, isComplete, error in
            self?.didReceive(id, data: data, isComplete: isComplete, error: error)
        }
    }

    private func didReceive(_ id: UUID, data: Data?, isComplete: Bool, error: NWError?) {
        guard !stopped, let state = connections[id], !state.closed else { return }
        if let data, !data.isEmpty {
            state.buffer.append(data)
        }
        switch MCPHTTPFraming.parse(state.buffer) {
        case .incomplete:
            if isComplete || error != nil {
                close(id)
                return
            }
            receive(id)
        case .complete(let request):
            state.awaitingResponse = true
            onEvent(.request(id: id, request: request))
        case .failure(let problem):
            send(MCPHTTPResponse.plain(status: problem.status, message: problem.message), to: id)
        }
    }

    private func send(_ response: MCPHTTPResponse, to id: UUID) {
        guard !stopped, let state = connections[id], !state.closed else { return }
        state.awaitingResponse = false
        let payload = response.serialized()
        state.connection.send(content: payload, contentContext: .defaultMessage, isComplete: true,
                              completion: .contentProcessed { [weak self] _ in
            self?.queue.async { [weak self] in
                self?.close(id)
            }
        })
    }

    private func close(_ id: UUID) {
        guard let state = connections.removeValue(forKey: id), !state.closed else { return }
        state.closed = true
        state.awaitingResponse = false
        state.connection.stateUpdateHandler = nil
        state.connection.cancel()
    }
}
