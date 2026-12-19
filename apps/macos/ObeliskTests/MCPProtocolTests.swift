import Darwin
import Foundation
import XCTest
@testable import Obelisk

// MARK: - Shared test helpers

struct MCPTestResponse: Sendable {
    let status: Int
    let headers: [String: String]
    let body: Data
}

enum MCPTestClientError: Error, Equatable {
    case resolve
    case connect
    case send
    case timeout
    case closedWithoutResponse
    case malformed
}

@MainActor
enum MCPTestWire {
    static let version = "2026-07-28"
    static let versionKey = "io.modelcontextprotocol/protocolVersion"

    static func meta(version: String? = version, capabilities: Bool = false) -> MCPObject {
        var meta: MCPObject = [:]
        if let version {
            meta[versionKey] = version
        }
        if capabilities {
            meta["io.modelcontextprotocol/clientCapabilities"] = MCPObject()
        }
        return meta
    }

    static func params(_ extra: MCPObject = [:], metaVersion: String? = version,
                       includeMeta: Bool = true) -> MCPObject {
        var result = extra
        if includeMeta {
            result["_meta"] = meta(version: metaVersion)
        }
        return result
    }

    static func jsonData(_ object: Any) -> Data {
        try! JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .withoutEscapingSlashes, .fragmentsAllowed])
    }

    static func rpcBody(id: Any? = 1, method: String, params: MCPObject? = nil,
                        jsonrpc: String? = "2.0") -> Data {
        var object: MCPObject = ["method": method]
        if let jsonrpc { object["jsonrpc"] = jsonrpc }
        if let id { object["id"] = id }
        if let params { object["params"] = params }
        return jsonData(object)
    }

    static func rawHTTP(method: String = "POST", path: String = "/mcp",
                        headers: [(String, String)] = [], body: Data = Data(),
                        contentType: String? = "application/json",
                        accept: String? = "application/json, text/event-stream",
                        contentLength: Bool = true) -> Data {
        var lines = ["\(method) \(path) HTTP/1.1", "Host: 127.0.0.1"]
        if let contentType,
           !headers.contains(where: { $0.0.lowercased() == "content-type" }) {
            lines.append("Content-Type: \(contentType)")
        }
        if let accept,
           !headers.contains(where: { $0.0.lowercased() == "accept" }) {
            lines.append("Accept: \(accept)")
        }
        if contentLength,
           !headers.contains(where: { $0.0.lowercased() == "content-length" }) {
            lines.append("Content-Length: \(body.count)")
        }
        for header in headers {
            lines.append("\(header.0): \(header.1)")
        }
        var data = Data((lines.joined(separator: "\r\n") + "\r\n\r\n").utf8)
        data.append(body)
        return data
    }

    static func mcpRequest(method: String, id: Any? = 1, params: MCPObject? = nil,
                           metaVersion: String? = version, includeMeta: Bool = true,
                           versionHeader: String? = version,
                           methodHeader: String? = nil, includeMethodHeader: Bool = true,
                           nameHeader: String? = nil, authorization: String? = nil,
                           origin: String? = nil, path: String = "/mcp",
                           contentType: String? = "application/json",
                           accept: String? = "application/json, text/event-stream",
                           extraHeaders: [(String, String)] = []) -> Data {
        var bodyParams = params ?? [:]
        if includeMeta, bodyParams["_meta"] == nil {
            bodyParams["_meta"] = meta(version: metaVersion)
        }
        let body = rpcBody(id: id, method: method, params: bodyParams)
        var headers: [(String, String)] = []
        if let versionHeader {
            headers.append(("MCP-Protocol-Version", versionHeader))
        }
        if includeMethodHeader {
            headers.append(("Mcp-Method", methodHeader ?? method))
        }
        if let nameHeader {
            headers.append(("Mcp-Name", nameHeader))
        }
        if let authorization {
            headers.append(("Authorization", authorization))
        }
        if let origin {
            headers.append(("Origin", origin))
        }
        headers.append(contentsOf: extraHeaders)
        return rawHTTP(path: path, headers: headers, body: body, contentType: contentType, accept: accept)
    }
}

func mcpWireTestJSONBody(_ body: Data) -> MCPObject? {
    guard let value = try? JSONSerialization.jsonObject(with: body, options: []),
          let object = value as? [String: Any] else { return nil }
    return object
}

func mcpWireTestJSONResponse(_ response: MCPTestResponse) -> MCPObject? {
    mcpWireTestJSONBody(response.body)
}

func mcpWireTestErrorCode(_ json: MCPObject?) -> Int? {
    ((json?["error"] as? MCPObject)?["code"] as? NSNumber)?.intValue
}

func mcpWireTestErrorData(_ json: MCPObject?) -> MCPObject? {
    (json?["error"] as? MCPObject)?["data"] as? MCPObject
}

func mcpWireTestResponseErrorCode(_ response: MCPTestResponse) -> Int? {
    mcpWireTestErrorCode(mcpWireTestJSONResponse(response))
}

func mcpWireTestInteger(_ value: Any?) -> Int? {
    (value as? NSNumber)?.intValue
}

func mcpWireTestFreePort(ipv6: Bool = false) throws -> Int {
    let family: Int32 = ipv6 ? AF_INET6 : AF_INET
    let descriptor = socket(family, SOCK_STREAM, 0)
    guard descriptor >= 0 else { throw MCPTestClientError.connect }
    defer { close(descriptor) }
    var reuse: Int32 = 1
    setsockopt(descriptor, SOL_SOCKET, SO_REUSEADDR, &reuse, socklen_t(MemoryLayout<Int32>.size))
    if ipv6 {
        var address = sockaddr_in6()
        address.sin6_len = UInt8(MemoryLayout<sockaddr_in6>.size)
        address.sin6_family = sa_family_t(AF_INET6)
        address.sin6_port = 0
        address.sin6_addr = in6addr_loopback
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(descriptor, $0, socklen_t(MemoryLayout<sockaddr_in6>.size))
            }
        }
        guard bound == 0 else { throw MCPTestClientError.connect }
        var result = sockaddr_in6()
        var length = socklen_t(MemoryLayout<sockaddr_in6>.size)
        let named = withUnsafeMutablePointer(to: &result) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                getsockname(descriptor, $0, &length)
            }
        }
        guard named == 0 else { throw MCPTestClientError.connect }
        return Int(UInt16(bigEndian: result.sin6_port))
    }
    var address = sockaddr_in()
    address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
    address.sin_family = sa_family_t(AF_INET)
    address.sin_port = 0
    address.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))
    let bound = withUnsafePointer(to: &address) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            bind(descriptor, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
        }
    }
    guard bound == 0 else { throw MCPTestClientError.connect }
    var result = sockaddr_in()
    var length = socklen_t(MemoryLayout<sockaddr_in>.size)
    let named = withUnsafeMutablePointer(to: &result) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            getsockname(descriptor, $0, &length)
        }
    }
    guard named == 0 else { throw MCPTestClientError.connect }
    return Int(UInt16(bigEndian: result.sin_port))
}

func mcpWireTestRawExchange(host: String, port: Int, request: Data,
                    timeout: TimeInterval = 5) async throws -> MCPTestResponse {
    try await withCheckedThrowingContinuation { continuation in
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let response = try mcpWireTestBlockingExchange(host: host, port: port, request: request, timeout: timeout)
                continuation.resume(returning: response)
            } catch {
                continuation.resume(throwing: error)
            }
        }
    }
}

private func mcpWireTestBlockingExchange(host: String, port: Int, request: Data,
                                 timeout: TimeInterval) throws -> MCPTestResponse {
    var hints = addrinfo()
    hints.ai_family = AF_UNSPEC
    hints.ai_socktype = SOCK_STREAM
    var addresses: UnsafeMutablePointer<addrinfo>?
    guard getaddrinfo(host, String(port), &hints, &addresses) == 0, let first = addresses else {
        throw MCPTestClientError.resolve
    }
    defer { freeaddrinfo(first) }
    var descriptor: Int32 = -1
    var current: UnsafeMutablePointer<addrinfo>? = first
    while let info = current {
        let handle = socket(info.pointee.ai_family, info.pointee.ai_socktype, info.pointee.ai_protocol)
        if handle >= 0 {
            var noSignal: Int32 = 1
            setsockopt(handle, SOL_SOCKET, SO_NOSIGPIPE, &noSignal,
                       socklen_t(MemoryLayout<Int32>.size))
            if connect(handle, info.pointee.ai_addr, info.pointee.ai_addrlen) == 0 {
                descriptor = handle
                break
            }
            close(handle)
        }
        current = info.pointee.ai_next
    }
    guard descriptor >= 0 else { throw MCPTestClientError.connect }
    defer { close(descriptor) }
    var timeValue = timeval(tv_sec: Int(timeout), tv_usec: 0)
    setsockopt(descriptor, SOL_SOCKET, SO_RCVTIMEO, &timeValue,
               socklen_t(MemoryLayout<timeval>.size))
    setsockopt(descriptor, SOL_SOCKET, SO_SNDTIMEO, &timeValue,
               socklen_t(MemoryLayout<timeval>.size))

    var sent = 0
    try request.withUnsafeBytes { raw in
        guard let base = raw.baseAddress else { return }
        while sent < raw.count {
            let wrote = Darwin.send(descriptor, base.advanced(by: sent), raw.count - sent, 0)
            if wrote > 0 {
                sent += wrote
            } else if wrote < 0 && errno == EINTR {
                continue
            } else {
                throw MCPTestClientError.send
            }
        }
    }

    var received = Data()
    var buffer = [UInt8](repeating: 0, count: 8192)
    while true {
        let count = Darwin.recv(descriptor, &buffer, buffer.count, 0)
        if count > 0 {
            received.append(contentsOf: buffer[0..<count])
        } else if count == 0 {
            break
        } else if errno == EINTR {
            continue
        } else if errno == EAGAIN || errno == EWOULDBLOCK {
            throw MCPTestClientError.timeout
        } else if errno == ECONNRESET || errno == EPIPE {
            break
        } else {
            throw MCPTestClientError.send
        }
    }
    guard !received.isEmpty else { throw MCPTestClientError.closedWithoutResponse }
    let terminator = Data([0x0D, 0x0A, 0x0D, 0x0A])
    guard let range = received.range(of: terminator) else { throw MCPTestClientError.malformed }
    let head = String(decoding: received[received.startIndex..<range.lowerBound], as: UTF8.self)
    let lines = head.components(separatedBy: "\r\n")
    guard let statusLine = lines.first else { throw MCPTestClientError.malformed }
    let parts = statusLine.split(separator: " ")
    guard parts.count >= 2, let status = Int(parts[1]) else { throw MCPTestClientError.malformed }
    var headers: [String: String] = [:]
    for line in lines.dropFirst() {
        guard let colon = line.firstIndex(of: ":") else { continue }
        let name = line[..<colon].lowercased()
        let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
        headers[name] = value
    }
    return MCPTestResponse(status: status, headers: headers, body: Data(received[range.upperBound...]))
}

@MainActor
final class MCPTestStatusLog {
    private(set) var values: [String] = []
    var onChange: ((String) -> Void)?

    func append(_ status: MCPStatus) {
        let label: String
        switch status {
        case .off: label = "off"
        case .invalid: label = "invalid"
        case .bindFailed: label = "bindFailed"
        case .listening: label = "listening"
        }
        values.append(label)
        onChange?(label)
    }
}

// MARK: - Protocol tests

@MainActor
final class MCPProtocolTests: XCTestCase {
    private let context = MCPProtocolContext(configuredHost: "127.0.0.1", boundHost: "127.0.0.1",
                                             port: 8765, wildcard: false, bearer: nil)

    private func prepare(_ raw: Data,
                         context: MCPProtocolContext? = nil) -> MCPProtocolOutcome {
        switch MCPHTTPFraming.parse(raw) {
        case .complete(let request):
            return MCPProtocol.prepare(request, context: context ?? self.context)
        case .incomplete:
            XCTFail("request was incomplete")
            return .response(MCPHTTPResponse.empty(status: 500))
        case .failure(let problem):
            XCTFail("framing failed: \(problem.status) \(problem.message)")
            return .response(MCPHTTPResponse.empty(status: 500))
        }
    }

    private func response(_ outcome: MCPProtocolOutcome) -> MCPHTTPResponse? {
        if case .response(let response) = outcome { return response }
        return nil
    }

    private func dispatched(_ outcome: MCPProtocolOutcome) -> MCPParsedRequest? {
        if case .dispatch(let parsed) = outcome { return parsed }
        return nil
    }

    private func json(_ response: MCPHTTPResponse?) -> MCPObject? {
        guard let response else { return nil }
        return mcpWireTestJSONBody(response.body)
    }

    // MARK: Framing

    func testFramingFramesContentLengthAndChunkedBodiesStrictly() throws {
        let body = Data("hello".utf8)
        var raw = Data("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: \(body.count)\r\nX-Test: a\r\n\r\n".utf8)
        raw.append(body)
        guard case .complete(let request) = MCPHTTPFraming.parse(raw) else {
            return XCTFail("a complete request must frame")
        }
        XCTAssertEqual(request.method, "POST")
        XCTAssertEqual(request.target, "/mcp")
        XCTAssertEqual(request.version, "HTTP/1.1")
        XCTAssertEqual(request.body, body)
        XCTAssertEqual(request.singleValue("x-test"), "a")

        let headerOnly = Data("POST /mcp HTTP/1.1\r\nContent-Length: 5\r\n\r\n".utf8)
        guard case .incomplete = MCPHTTPFraming.parse(Data("POST /mcp HTTP/1.1\r\n".utf8)) else {
            return XCTFail("missing header terminator must be incomplete")
        }
        guard case .incomplete = MCPHTTPFraming.parse(headerOnly) else {
            return XCTFail("missing body bytes must be incomplete")
        }

        let chunks = Data("POST /mcp HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n2;ext=1\r\nhe\r\n3\r\nllo\r\n0\r\nX-Trailer: yes\r\n\r\n".utf8)
        guard case .complete(let chunked) = MCPHTTPFraming.parse(chunks) else {
            return XCTFail("chunked request must frame")
        }
        XCTAssertEqual(chunked.body, body)
    }

    func testFramingRejectsMalformedSmuggledAndOversizedRequests() {
        func failure(_ raw: Data, status: Int, file: StaticString = #filePath, line: UInt = #line) {
            guard case .failure(let problem) = MCPHTTPFraming.parse(raw) else {
                return XCTFail("must fail with \(status)", file: file, line: line)
            }
            XCTAssertEqual(problem.status, status, file: file, line: line)
        }
        failure(Data("POST /mcp HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\na".utf8), status: 400)
        failure(Data("POST /mcp HTTP/1.1\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n0\r\n\r\n".utf8), status: 400)
        failure(Data("POST /mcp HTTP/1.1\r\nContent-Length: nope\r\n\r\n".utf8), status: 400)
        failure(Data("POST /mcp HTTP/1.1\r\nContent-Length: 5000000\r\n\r\n".utf8), status: 413)
        failure(Data("POST /mcp HTTP/1.1\r\nTransfer-Encoding: gzip\r\n\r\n".utf8), status: 501)
        failure(Data("POST /mcp HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nZ\r\n".utf8), status: 400)
        failure(Data("POST /mcp HTTP/1.1\r\nBad: value\nInjected: yes\r\n\r\n".utf8), status: 400)
        failure(Data("POST /mcp\r\n\r\n".utf8), status: 400)
        failure(Data(repeating: 0x41, count: MCPHTTPFraming.maximumHeaderBytes + 1), status: 431)
    }

    // MARK: Results and dispatch

    func testDiscoverAndPingAnswerInlineWithoutDispatch() throws {
        let discover = response(prepare(MCPTestWire.mcpRequest(method: "server/discover", id: "discover-1")))
        XCTAssertEqual(discover?.status, 200)
        XCTAssertEqual(discover?.headers["Content-Type"], "application/json")
        let discoverJSON = json(discover)
        XCTAssertEqual(discoverJSON?["jsonrpc"] as? String, "2.0")
        XCTAssertEqual(discoverJSON?["id"] as? String, "discover-1")
        let result = discoverJSON?["result"] as? MCPObject
        XCTAssertEqual(result?["resultType"] as? String, "complete")
        XCTAssertEqual(result?["supportedVersions"] as? [String], ["2026-07-28"])
        let capabilities = result?["capabilities"] as? MCPObject
        XCTAssertNotNil(capabilities?["tools"] as? MCPObject)
        XCTAssertNotNil(capabilities?["resources"] as? MCPObject)
        XCTAssertEqual(result?["cacheScope"] as? String, "public")
        XCTAssertNotNil(result?["ttlMs"] as? NSNumber)
        let metadata = result?["_meta"] as? MCPObject
        let serverInfo = metadata?["io.modelcontextprotocol/serverInfo"] as? MCPObject
        XCTAssertEqual(serverInfo?["name"] as? String, "Obelisk")
        XCTAssertFalse((serverInfo?["version"] as? String ?? "").isEmpty)

        let ping = response(prepare(MCPTestWire.mcpRequest(method: "ping", id: 9)))
        XCTAssertEqual(ping?.status, 200)
        let pingJSON = json(ping)
        XCTAssertEqual(mcpWireTestInteger(pingJSON?["id"]), 9)
        let pingResult = pingJSON?["result"] as? MCPObject
        XCTAssertEqual(pingResult?["resultType"] as? String, "complete")
        XCTAssertNil(pingResult?["ttlMs"])
    }

    func testOnlyTheFiveDeclaredMethodsDispatchWithTheirParsedParams() {
        let uri = "obelisk://stores/steam/accounts/main/games/42"
        let calls: [(String, MCPObject, String?)] = [
            ("resources/list", MCPTestWire.params(["cursor": "page-2"]), nil),
            ("resources/templates/list", MCPTestWire.params(), nil),
            ("resources/read", MCPTestWire.params(["uri": uri]), uri),
            ("tools/list", MCPTestWire.params(), nil),
            ("tools/call", MCPTestWire.params(["name": "account.refresh", "arguments": ["slot": "main"]]),
             "account.refresh")
        ]
        for (method, params, name) in calls {
            let raw = MCPTestWire.mcpRequest(method: method, id: 7, params: params, nameHeader: name)
            guard let parsed = dispatched(prepare(raw)) else {
                XCTFail("\(method) must dispatch")
                continue
            }
            XCTAssertEqual(parsed.id, .integer(7))
            XCTAssertEqual(parsed.method, method)
            XCTAssertNotNil(parsed.params["_meta"] as? MCPObject)
            if let name {
                XCTAssertEqual(parsed.params["name"] as? String ?? parsed.params["uri"] as? String, name)
            }
            if method == "resources/list" {
                XCTAssertEqual(parsed.params["cursor"] as? String, "page-2")
            }
        }
        let stringID = MCPTestWire.mcpRequest(method: "tools/list", id: "request-9")
        XCTAssertEqual(dispatched(prepare(stringID))?.id, .string("request-9"))
    }

    func testInitializeAndUnknownMethodsAreMethodNotFoundAndNeverDispatch() {
        for method in ["initialize", "prompts/list", "subscriptions/listen", "notifications/initialized"] {
            let raw = MCPTestWire.mcpRequest(method: method, id: 4)
            let outcome = prepare(raw)
            XCTAssertNil(dispatched(outcome), "\(method) must not dispatch")
            let response = response(outcome)
            XCTAssertEqual(response?.status, 404, method)
            XCTAssertEqual(mcpWireTestErrorCode(json(response)), -32601, method)
            XCTAssertEqual(mcpWireTestInteger(json(response)?["id"]), 4)
        }
    }

    func testLegacyInitializeWithoutModernHeadersIsAHeaderMismatch() {
        let legacy = MCPTestWire.rawHTTP(body: MCPTestWire.rpcBody(id: 1, method: "initialize",
                                                                   params: ["protocolVersion": "2025-11-25"]))
        let response = response(prepare(legacy))
        XCTAssertEqual(response?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response)), -32020)
    }

    func testDispatchResultsCarryResultTypeCacheHintsAndServerInfo() {
        let listRequest = MCPParsedRequest(id: .integer(1), method: "tools/list",
                                           params: MCPTestWire.params())
        let listResult = mcpWireTestJSONBody(MCPProtocol.complete(listRequest,
                                                          result: ["tools": [["name": "demo"]] as [MCPObject]]).body)
        let result = listResult?["result"] as? MCPObject
        XCTAssertEqual(result?["resultType"] as? String, "complete")
        XCTAssertEqual(result?["ttlMs"] as? Int, 0)
        XCTAssertEqual(result?["cacheScope"] as? String, "private")
        let metadata = result?["_meta"] as? MCPObject
        XCTAssertNotNil(metadata?["io.modelcontextprotocol/serverInfo"] as? MCPObject)

        let readRequest = MCPParsedRequest(id: .integer(2), method: "resources/read",
                                           params: MCPTestWire.params(["uri": "obelisk://"]))
        let readResult = mcpWireTestJSONBody(MCPProtocol.complete(
            readRequest,
            result: ["contents": [["uri": "obelisk://", "text": "{}"] as MCPObject],
                     "ttlMs": 500, "cacheScope": "public"]).body)?["result"] as? MCPObject
        XCTAssertEqual(readResult?["ttlMs"] as? Int, 500, "caller hints are preserved")
        XCTAssertEqual(readResult?["cacheScope"] as? String, "public")

        let callRequest = MCPParsedRequest(id: .integer(3), method: "tools/call",
                                           params: MCPTestWire.params(["name": "demo"]))
        let callResult = mcpWireTestJSONBody(MCPProtocol.complete(
            callRequest,
            result: ["content": [["type": "text", "text": "ok"] as MCPObject]]).body)?["result"] as? MCPObject
        XCTAssertEqual(callResult?["resultType"] as? String, "complete")
        XCTAssertNil(callResult?["ttlMs"])
        XCTAssertNil(callResult?["cacheScope"])

        let interim = MCPParsedRequest(id: .integer(4), method: "resources/read",
                                       params: MCPTestWire.params(["uri": "obelisk://"]))
        let interimResult = mcpWireTestJSONBody(MCPProtocol.complete(
            interim, result: ["resultType": "input_required", "inputRequests": MCPObject()]).body)?["result"] as? MCPObject
        XCTAssertEqual(interimResult?["resultType"] as? String, "input_required")
        XCTAssertNil(interimResult?["ttlMs"])
    }

    func testMCPFailureMapsToJSONRPCErrorsAndUnexpectedErrorsStayGeneric() {
        let parsed = MCPParsedRequest(id: .integer(11), method: "tools/call",
                                      params: MCPTestWire.params(["name": "demo"]))
        let notFound = json(MCPProtocol.failure(parsed, error: MCPFailure.notFound("No such tool")))
        XCTAssertEqual(mcpWireTestInteger(notFound?["id"]), 11)
        XCTAssertEqual(mcpWireTestErrorCode(notFound), -32602)
        XCTAssertEqual((notFound?["error"] as? MCPObject)?["message"] as? String, "No such tool")
        XCTAssertEqual(MCPProtocol.failure(parsed, error: MCPFailure.notFound("x")).status, 200)

        let invalid = json(MCPProtocol.failure(parsed, error: MCPFailure.invalid("Bad arguments")))
        XCTAssertEqual(mcpWireTestErrorCode(invalid), -32602)
        XCTAssertEqual((invalid?["error"] as? MCPObject)?["message"] as? String, "Bad arguments")
        XCTAssertEqual(MCPProtocol.failure(parsed, error: MCPFailure.invalid("x")).status, 200)

        let unavailable = json(MCPProtocol.failure(parsed, error: MCPFailure.unavailable("Account locked")))
        XCTAssertEqual(mcpWireTestErrorCode(unavailable), -32603)
        XCTAssertEqual((unavailable?["error"] as? MCPObject)?["message"] as? String, "Account locked")
        XCTAssertEqual(MCPProtocol.failure(parsed, error: MCPFailure.unavailable("x")).status, 200)

        struct Unexpected: Error, LocalizedError {
            var errorDescription: String? { "secret-path /Users/private" }
        }
        let unexpectedResponse = MCPProtocol.failure(parsed, error: Unexpected())
        let unexpected = json(unexpectedResponse)
        XCTAssertEqual(unexpectedResponse.status, 200)
        XCTAssertEqual(mcpWireTestErrorCode(unexpected), -32603)
        XCTAssertEqual((unexpected?["error"] as? MCPObject)?["message"] as? String, "Internal error")
        XCTAssertFalse(String(decoding: unexpectedResponse.body, as: UTF8.self).contains("secret-path"))
    }

    // MARK: Revision and mirrors

    func testProtocolRevisionMetadataAndHeaderMustMatchThenBeSupported() {
        let missingHeader = prepare(MCPTestWire.mcpRequest(method: "ping", versionHeader: nil))
        XCTAssertEqual(response(missingHeader)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(missingHeader))), -32020)

        let missingMeta = prepare(MCPTestWire.mcpRequest(method: "ping", includeMeta: false))
        XCTAssertEqual(response(missingMeta)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(missingMeta))), -32020)

        let mismatch = prepare(MCPTestWire.mcpRequest(method: "ping", metaVersion: "2025-11-25",
                                                      versionHeader: "2026-07-28"))
        XCTAssertEqual(response(mismatch)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(mismatch))), -32020)

        let unsupported = prepare(MCPTestWire.mcpRequest(method: "ping", metaVersion: "2025-11-25",
                                                         versionHeader: "2025-11-25"))
        let unsupportedResponse = response(unsupported)
        XCTAssertEqual(unsupportedResponse?.status, 400)
        let unsupportedJSON = json(unsupportedResponse)
        XCTAssertEqual(mcpWireTestErrorCode(unsupportedJSON), -32022)
        let data = mcpWireTestErrorData(unsupportedJSON)
        XCTAssertEqual(data?["supported"] as? [String], ["2026-07-28"])
        XCTAssertEqual(data?["requested"] as? String, "2025-11-25")

        let unsupportedAndMirrorBroken = prepare(MCPTestWire.mcpRequest(
            method: "ping", metaVersion: "2025-11-25", versionHeader: "2025-11-25",
            methodHeader: "tools/list"))
        XCTAssertEqual(response(unsupportedAndMirrorBroken)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(unsupportedAndMirrorBroken))), -32020,
                       "header mismatch is checked before unsupported protocol version")
    }

    func testMirrorHeadersMatchMethodNameAndResourceURI() {
        let toolParams = MCPTestWire.params(["name": "get_weather", "arguments": MCPObject()])
        let missingName = prepare(MCPTestWire.mcpRequest(method: "tools/call", params: toolParams))
        XCTAssertEqual(response(missingName)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(missingName))), -32020)

        let wrongName = prepare(MCPTestWire.mcpRequest(method: "tools/call", params: toolParams,
                                                       nameHeader: "other"))
        XCTAssertEqual(response(wrongName)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(wrongName))), -32020)

        let validCall = prepare(MCPTestWire.mcpRequest(method: "tools/call", params: toolParams,
                                                       nameHeader: "get_weather"))
        XCTAssertNotNil(dispatched(validCall))

        let missingMethod = prepare(MCPTestWire.mcpRequest(method: "tools/call", params: toolParams,
                                                           includeMethodHeader: false,
                                                           nameHeader: "get_weather"))
        XCTAssertEqual(response(missingMethod)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(missingMethod))), -32020)

        let wrongMethod = prepare(MCPTestWire.mcpRequest(method: "tools/call", params: toolParams,
                                                         methodHeader: "tools/list",
                                                         nameHeader: "get_weather"))
        XCTAssertEqual(response(wrongMethod)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(wrongMethod))), -32020)

        let emptyNameTarget = MCPTestWire.params(["name": ""])
        let emptyTarget = prepare(MCPTestWire.mcpRequest(method: "tools/call", params: emptyNameTarget,
                                                         nameHeader: "anything"))
        XCTAssertEqual(response(emptyTarget)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(emptyTarget))), -32020)

        let uri = "obelisk://stores/steam/accounts/main/games/42/cloud/7"
        let read = prepare(MCPTestWire.mcpRequest(method: "resources/read",
                                                  params: MCPTestWire.params(["uri": uri]),
                                                  nameHeader: uri))
        XCTAssertNotNil(dispatched(read))
        let wrongRead = prepare(MCPTestWire.mcpRequest(method: "resources/read",
                                                       params: MCPTestWire.params(["uri": uri]),
                                                       nameHeader: "obelisk://stores"))
        XCTAssertEqual(response(wrongRead)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(wrongRead))), -32020)
    }

    func testMcpNameAcceptsBase64SentinelAndRejectsMalformedValues() {
        let unicodeName = "工具/get_weather"
        let encoded = Data(unicodeName.utf8).base64EncodedString()
        let sentinel = "=?base64?\(encoded)?="
        let valid = prepare(MCPTestWire.mcpRequest(
            method: "tools/call",
            params: MCPTestWire.params(["name": unicodeName, "arguments": MCPObject()]),
            nameHeader: sentinel))
        XCTAssertNotNil(dispatched(valid), "a base64-encoded Mcp-Name must decode before matching")

        let malformed = prepare(MCPTestWire.mcpRequest(
            method: "tools/call",
            params: MCPTestWire.params(["name": "get_weather"]),
            nameHeader: "=?base64?not-base64!?="))
        XCTAssertEqual(response(malformed)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(malformed))), -32020)

        let rawUnicodeHeader = prepare(MCPTestWire.mcpRequest(
            method: "tools/call",
            params: MCPTestWire.params(["name": unicodeName]),
            nameHeader: unicodeName))
        XCTAssertEqual(response(rawUnicodeHeader)?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(response(rawUnicodeHeader))), -32020)
    }

    // MARK: Notifications and JSON-RPC envelopes

    func testNotificationsAreAcceptedWithoutABody() {
        let notification = MCPTestWire.rawHTTP(
            body: MCPTestWire.rpcBody(id: nil, method: "notifications/initialized", params: nil))
        let outcome = prepare(notification)
        XCTAssertNil(dispatched(outcome))
        XCTAssertEqual(response(outcome)?.status, 202)
        XCTAssertEqual(response(outcome)?.body, Data())
        XCTAssertNil(response(outcome)?.headers["Content-Type"])

        let malformed = MCPTestWire.rawHTTP(
            body: MCPTestWire.rpcBody(id: nil, method: "notifications/initialized", params: nil,
                                      jsonrpc: nil))
        let malformedResponse = response(prepare(malformed))
        XCTAssertEqual(malformedResponse?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(malformedResponse)), -32600)

        let nullID = MCPTestWire.rawHTTP(body: MCPTestWire.jsonData([
            "jsonrpc": "2.0", "id": NSNull(), "method": "notifications/initialized"
        ]))
        XCTAssertEqual(response(prepare(nullID))?.status, 400)
    }

    func testMalformedJSONBatchesAndClientResponsesAreRejected() {
        func errorStatus(_ body: Data, code: Int) {
            let raw = MCPTestWire.rawHTTP(body: body)
            let result = response(prepare(raw))
            XCTAssertEqual(result?.status, 400)
            XCTAssertEqual(mcpWireTestErrorCode(json(result)), code)
        }
        errorStatus(Data("{".utf8), code: -32700)
        errorStatus(Data(), code: -32700)
        errorStatus(Data("{} {}".utf8), code: -32700)
        errorStatus(MCPTestWire.jsonData([
            ["jsonrpc": "2.0", "id": 1, "method": "ping"],
            ["jsonrpc": "2.0", "id": 2, "method": "ping"]
        ]), code: -32600)
        errorStatus(MCPTestWire.jsonData(true), code: -32600)
        errorStatus(MCPTestWire.jsonData(["jsonrpc": "2.0", "id": NSNull(), "method": "ping"]), code: -32600)
        errorStatus(MCPTestWire.jsonData(["jsonrpc": "2.0", "id": true, "method": "ping"]), code: -32600)
        errorStatus(MCPTestWire.jsonData(["jsonrpc": "2.0", "id": 1.5, "method": "ping"]), code: -32600)
        errorStatus(MCPTestWire.jsonData(["jsonrpc": "2.0", "id": 1, "result": MCPObject()]), code: -32600)

        let invalid = response(prepare(MCPTestWire.rawHTTP(body: Data("[]".utf8))))
        XCTAssertTrue(json(invalid)?["id"] is NSNull)
        let invalidEnvelope = response(prepare(MCPTestWire.rawHTTP(
            body: MCPTestWire.jsonData(["jsonrpc": "1.0", "id": 5, "method": "ping"]))))
        XCTAssertEqual(invalidEnvelope?.status, 400)
        XCTAssertEqual(mcpWireTestErrorCode(json(invalidEnvelope)), -32600)
        XCTAssertEqual(mcpWireTestInteger(json(invalidEnvelope)?["id"]), 5)
    }

    // MARK: HTTP entry checks

    func testOnlyPostToMCPIsServedWithJSONContentNegotiation() {
        let getMCP = response(prepare(MCPTestWire.rawHTTP(method: "GET", contentLength: false)))
        XCTAssertEqual(getMCP?.status, 405)
        XCTAssertEqual(getMCP?.headers["Allow"], "POST")
        XCTAssertEqual(response(prepare(MCPTestWire.rawHTTP(method: "DELETE")))?.status, 405)
        XCTAssertEqual(response(prepare(MCPTestWire.rawHTTP(path: "/other")))?.status, 404)
        XCTAssertEqual(response(prepare(MCPTestWire.rawHTTP(method: "GET", path: "/other")))?.status, 404)

        let missingContentType = response(prepare(MCPTestWire.mcpRequest(method: "ping", contentType: nil)))
        XCTAssertEqual(missingContentType?.status, 415)
        let plainContentType = response(prepare(MCPTestWire.mcpRequest(
            method: "ping", extraHeaders: [("Content-Type", "text/plain")])))
        XCTAssertEqual(plainContentType?.status, 415)
        let duplicateContentType = response(prepare(MCPTestWire.mcpRequest(
            method: "ping",
            extraHeaders: [("Content-Type", "application/json"), ("Content-Type", "application/json")])))
        XCTAssertEqual(duplicateContentType?.status, 415)
        let charsetContentType = response(prepare(MCPTestWire.mcpRequest(
            method: "ping", extraHeaders: [("Content-Type", "application/json; charset=utf-8")])))
        XCTAssertEqual(charsetContentType?.status, 200)

        let sseOnly = response(prepare(MCPTestWire.mcpRequest(method: "ping", accept: "text/event-stream")))
        XCTAssertEqual(sseOnly?.status, 406)
        let noAccept = response(prepare(MCPTestWire.mcpRequest(method: "ping", accept: nil)))
        XCTAssertEqual(noAccept?.status, 200)
        let anyAccept = response(prepare(MCPTestWire.mcpRequest(method: "ping", accept: "*/*")))
        XCTAssertEqual(anyAccept?.status, 200)
        let query = response(prepare(MCPTestWire.mcpRequest(method: "ping", path: "/mcp?source=test")))
        XCTAssertEqual(query?.status, 200)
    }

    func testOriginMustMatchTheListeningEndpointWhenPresent() {
        func origin(_ value: String, context: MCPProtocolContext? = nil) -> Int? {
            response(prepare(MCPTestWire.mcpRequest(method: "ping", origin: value), context: context))?.status
        }
        XCTAssertEqual(origin("http://127.0.0.1:8765"), 200)
        XCTAssertEqual(origin("http://localhost:8765"), 200)
        XCTAssertEqual(origin("http://[::1]:8765"), 200)
        XCTAssertEqual(origin("http://127.0.0.1:9999"), 403)
        XCTAssertEqual(origin("https://127.0.0.1:8765"), 403)
        XCTAssertEqual(origin("null"), 403)
        XCTAssertEqual(origin("http://evil.example:8765"), 403)
        XCTAssertEqual(origin("http://127.0.0.1:8765/"), 403)
        let duplicate = MCPTestWire.mcpRequest(method: "ping",
                                               extraHeaders: [("Origin", "http://127.0.0.1:8765"),
                                                              ("Origin", "http://127.0.0.1:8765")])
        XCTAssertEqual(response(prepare(duplicate))?.status, 403)

        let lan = MCPProtocolContext(configuredHost: "192.168.1.5", boundHost: "192.168.1.5",
                                     port: 8765, wildcard: false, bearer: nil)
        XCTAssertEqual(origin("http://192.168.1.5:8765", context: lan), 200)
        XCTAssertEqual(origin("http://localhost:8765", context: lan), 403)

        let wildcard = MCPProtocolContext(configuredHost: "0.0.0.0", boundHost: "0.0.0.0",
                                          port: 8765, wildcard: true, bearer: nil)
        XCTAssertEqual(origin("http://192.168.1.5:8765", context: wildcard), 200)
        XCTAssertEqual(origin("http://localhost:8765", context: wildcard), 200)
        XCTAssertEqual(origin("http://evil.example:8765", context: wildcard), 403)
    }

    func testBearerAuthenticationIsPerRequestAndNoAuthAcceptsEverything() {
        let secured = MCPProtocolContext(configuredHost: "127.0.0.1", boundHost: "127.0.0.1",
                                         port: 8765, wildcard: false, bearer: "token-1")
        let missing = response(prepare(MCPTestWire.mcpRequest(method: "ping"), context: secured))
        XCTAssertEqual(missing?.status, 401)
        XCTAssertEqual(missing?.headers["WWW-Authenticate"], "Bearer")
        XCTAssertFalse(String(decoding: missing?.body ?? Data(), as: UTF8.self).contains("token-1"))

        let wrong = response(prepare(MCPTestWire.mcpRequest(method: "ping", authorization: "Bearer other"),
                                     context: secured))
        XCTAssertEqual(wrong?.status, 401)

        let accepted = response(prepare(MCPTestWire.mcpRequest(method: "ping", authorization: "Bearer token-1"),
                                        context: secured))
        XCTAssertEqual(accepted?.status, 200)
        let lowercaseScheme = response(prepare(MCPTestWire.mcpRequest(
            method: "ping", authorization: "bearer token-1"), context: secured))
        XCTAssertEqual(lowercaseScheme?.status, 200)

        let duplicate = MCPTestWire.mcpRequest(
            method: "ping",
            extraHeaders: [("Authorization", "Bearer token-1"), ("Authorization", "Bearer token-1")])
        XCTAssertEqual(response(prepare(duplicate, context: secured))?.status, 401)

        let deniedBeforeRevision = response(prepare(MCPTestWire.mcpRequest(
            method: "ping", versionHeader: nil, authorization: "Bearer other"), context: secured))
        XCTAssertEqual(deniedBeforeRevision?.status, 401)

        let open = MCPTestWire.mcpRequest(method: "ping", authorization: "Bearer anything")
        XCTAssertEqual(response(prepare(open, context: context))?.status, 200)
        XCTAssertEqual(response(prepare(MCPTestWire.mcpRequest(method: "ping"), context: context))?.status, 200)
    }
}
