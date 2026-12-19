import Darwin
import Foundation

/// One HTTP header as received, with its field name lowercased.
struct MCPHTTPHeader: Sendable, Equatable {
    let name: String
    let value: String
}

/// A complete, framed HTTP request, before MCP validation.
struct MCPHTTPRequest: Sendable {
    let method: String
    let target: String
    let version: String
    let headers: [MCPHTTPHeader]
    let body: Data

    /// Path of the request target, without its query.
    var path: String {
        guard let query = target.firstIndex(of: "?") else { return target }
        return String(target[..<query])
    }

    func values(_ name: String) -> [String] {
        let lower = name.lowercased()
        return headers.filter { $0.name == lower }.map(\.value)
    }

    func singleValue(_ name: String) -> String? {
        let found = values(name)
        return found.count == 1 ? found[0] : nil
    }
}

/// An HTTP problem detected before the request reaches MCP protocol validation.
struct MCPHTTPProblem: Sendable {
    let status: Int
    let message: String
}

enum MCPHTTPFramingResult: Sendable {
    case incomplete
    case complete(MCPHTTPRequest)
    case failure(MCPHTTPProblem)
}

/// A complete HTTP response, serializable with HTTP/1.1 framing.
struct MCPHTTPResponse: Sendable {
    let status: Int
    let headers: [String: String]
    let body: Data

    init(status: Int, headers: [String: String] = [:], body: Data = Data()) {
        self.status = status
        self.headers = headers
        self.body = body
    }

    static func jsonData(_ object: Any) -> Data? {
        try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .withoutEscapingSlashes])
    }

    static func plain(status: Int, message: String) -> MCPHTTPResponse {
        MCPHTTPResponse(status: status, headers: ["Content-Type": "text/plain; charset=utf-8"],
                        body: Data(message.utf8))
    }

    static func empty(status: Int, headers: [String: String] = [:]) -> MCPHTTPResponse {
        MCPHTTPResponse(status: status, headers: headers)
    }

    func serialized() -> Data {
        var fields = headers
        fields["Connection"] = "close"
        fields["Content-Length"] = "\(body.count)"
        var lines = ["HTTP/1.1 \(status) \(Self.reason(status))"]
        for name in fields.keys.sorted() {
            lines.append("\(name): \(fields[name] ?? "")")
        }
        var result = Data((lines.joined(separator: "\r\n") + "\r\n\r\n").utf8)
        result.append(body)
        return result
    }

    static func reason(_ status: Int) -> String {
        switch status {
        case 200: return "OK"
        case 202: return "Accepted"
        case 400: return "Bad Request"
        case 401: return "Unauthorized"
        case 403: return "Forbidden"
        case 404: return "Not Found"
        case 405: return "Method Not Allowed"
        case 406: return "Not Acceptable"
        case 413: return "Payload Too Large"
        case 415: return "Unsupported Media Type"
        case 431: return "Request Header Fields Too Large"
        case 500: return "Internal Server Error"
        case 501: return "Not Implemented"
        case 505: return "HTTP Version Not Supported"
        default: return "Error"
        }
    }
}

/// Strict HTTP/1.x request framing for the MCP endpoint. Only one request is
/// framed per connection; bytes beyond that request are left unread.
enum MCPHTTPFraming {
    static let maximumHeaderBytes = 32 * 1024
    static let maximumHeaderCount = 100
    static let maximumBodyBytes = 4 * 1024 * 1024
    static let maximumRequestBytes = maximumHeaderBytes + 4 + maximumBodyBytes + 64 * 1024

    private static let headerTerminator = Data([0x0D, 0x0A, 0x0D, 0x0A])

    static func parse(_ data: Data) -> MCPHTTPFramingResult {
        if data.count > maximumRequestBytes {
            return .failure(MCPHTTPProblem(status: 413, message: "Payload Too Large"))
        }
        guard let terminator = data.range(of: headerTerminator) else {
            if data.count > maximumHeaderBytes {
                return .failure(MCPHTTPProblem(status: 431, message: "Request Header Fields Too Large"))
            }
            return .incomplete
        }
        let headerLength = terminator.lowerBound - data.startIndex
        guard headerLength <= maximumHeaderBytes else {
            return .failure(MCPHTTPProblem(status: 431, message: "Request Header Fields Too Large"))
        }
        let headerBytes = Array(data[data.startIndex..<terminator.lowerBound])
        let requestHead: MCPRequestHead
        switch parseHead(headerBytes) {
        case .success(let head): requestHead = head
        case .failure(let problem): return .failure(problem)
        }

        let bodyStart = terminator.upperBound - data.startIndex
        let available = data.count - bodyStart

        let contentLengths = requestHead.headers.filter { $0.name == "content-length" }.map(\.value)
        let transferEncodings = requestHead.headers.filter { $0.name == "transfer-encoding" }.map(\.value)

        if !transferEncodings.isEmpty {
            guard contentLengths.isEmpty else {
                return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
            }
            var codings: [String] = []
            for value in transferEncodings {
                for part in value.split(separator: ",", omittingEmptySubsequences: false) {
                    let coding = part.trimmingCharacters(in: .whitespaces).lowercased()
                    guard !coding.isEmpty else {
                        return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
                    }
                    codings.append(coding)
                }
            }
            guard codings == ["chunked"] else {
                return .failure(MCPHTTPProblem(status: 501, message: "Not Implemented"))
            }
            let remaining = available > 0
                ? Array(data[(data.startIndex + bodyStart)...])
                : []
            switch decodeChunked(remaining) {
            case .complete(let body):
                return .complete(request(requestHead, body: body))
            case .incomplete:
                return .incomplete
            case .failure(let problem):
                return .failure(problem)
            }
        }

        let body: Data
        if contentLengths.isEmpty {
            body = Data()
        } else {
            guard contentLengths.count == 1 else {
                return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
            }
            let rawLength = contentLengths[0]
            guard !rawLength.isEmpty,
                  rawLength.unicodeScalars.allSatisfy({ $0.value >= 0x30 && $0.value <= 0x39 }),
                  let length = Int(rawLength), length >= 0 else {
                return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
            }
            guard length <= maximumBodyBytes else {
                return .failure(MCPHTTPProblem(status: 413, message: "Payload Too Large"))
            }
            guard available >= length else { return .incomplete }
            let start = data.startIndex + bodyStart
            body = Data(data[start..<(start + length)])
        }
        return .complete(request(requestHead, body: body))
    }

    private struct MCPRequestHead {
        let method: String
        let target: String
        let version: String
        let headers: [MCPHTTPHeader]
    }

    private enum HeadResult {
        case success(MCPRequestHead)
        case failure(MCPHTTPProblem)
    }

    private static func request(_ head: MCPRequestHead, body: Data) -> MCPHTTPRequest {
        MCPHTTPRequest(method: head.method, target: head.target, version: head.version,
                       headers: head.headers, body: body)
    }

    private static func parseHead(_ bytes: [UInt8]) -> HeadResult {
        guard let lines = splitHeaderLines(bytes), !lines.isEmpty else {
            return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
        }
        guard let requestLine = String(bytes: lines[0], encoding: .ascii) else {
            return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
        }
        let parts = requestLine.split(separator: " ", omittingEmptySubsequences: false)
        guard parts.count == 3 else {
            return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
        }
        let method = String(parts[0])
        let target = String(parts[1])
        let version = String(parts[2])
        guard !method.isEmpty, method.unicodeScalars.allSatisfy(isTokenScalar) else {
            return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
        }
        guard target.hasPrefix("/"), target.count <= 8192,
              target.unicodeScalars.allSatisfy({ $0.value >= 0x21 && $0.value <= 0x7E }) else {
            return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
        }
        if version != "HTTP/1.1" && version != "HTTP/1.0" {
            if version.hasPrefix("HTTP/") {
                return .failure(MCPHTTPProblem(status: 505, message: "HTTP Version Not Supported"))
            }
            return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
        }
        if lines.count - 1 > maximumHeaderCount {
            return .failure(MCPHTTPProblem(status: 431, message: "Request Header Fields Too Large"))
        }

        var headers: [MCPHTTPHeader] = []
        headers.reserveCapacity(lines.count - 1)
        for line in lines.dropFirst() {
            guard let colon = line.firstIndex(of: 0x3A) else {
                return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
            }
            let nameBytes = line[..<colon]
            guard !nameBytes.isEmpty,
                  let name = String(bytes: nameBytes, encoding: .ascii),
                  name.unicodeScalars.allSatisfy(isTokenScalar) else {
                return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
            }
            var valueBytes = line[line.index(after: colon)...]
            while let first = valueBytes.first, first == 0x20 || first == 0x09 {
                valueBytes = valueBytes.dropFirst()
            }
            while let last = valueBytes.last, last == 0x20 || last == 0x09 {
                valueBytes = valueBytes.dropLast()
            }
            guard valueBytes.allSatisfy(isHeaderValueByte),
                  let value = String(bytes: valueBytes, encoding: .isoLatin1) else {
                return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
            }
            headers.append(MCPHTTPHeader(name: name.lowercased(), value: value))
        }
        return .success(MCPRequestHead(method: method, target: target, version: version, headers: headers))
    }

    private static func splitHeaderLines(_ bytes: [UInt8]) -> [[UInt8]]? {
        guard !bytes.isEmpty else { return nil }
        var lines: [[UInt8]] = []
        var start = 0
        var index = 0
        while index < bytes.count {
            let byte = bytes[index]
            if byte == 0x0D {
                guard index + 1 < bytes.count, bytes[index + 1] == 0x0A else { return nil }
                lines.append(Array(bytes[start..<index]))
                index += 2
                start = index
                continue
            }
            if byte == 0x0A { return nil }
            index += 1
        }
        if start < bytes.count {
            lines.append(Array(bytes[start..<bytes.count]))
        }
        return lines.isEmpty ? nil : lines
    }

    private static func isTokenScalar(_ scalar: UnicodeScalar) -> Bool {
        let value = scalar.value
        if value >= 0x30 && value <= 0x39 { return true }
        if value >= 0x41 && value <= 0x5A { return true }
        if value >= 0x61 && value <= 0x7A { return true }
        switch scalar {
        case "!", "#", "$", "%", "&", "'", "*", "+", "-", ".", "^", "_", "`", "|", "~":
            return true
        default:
            return false
        }
    }

    private static func isHeaderValueByte(_ byte: UInt8) -> Bool {
        if byte == 0x09 || byte == 0x20 { return true }
        if byte >= 0x21 && byte <= 0x7E { return true }
        if byte >= 0x80 { return true }
        return false
    }

    private static func isValidHeaderLine(_ bytes: ArraySlice<UInt8>) -> Bool {
        guard let colon = bytes.firstIndex(of: 0x3A) else { return false }
        let nameBytes = bytes[..<colon]
        guard !nameBytes.isEmpty,
              let name = String(bytes: nameBytes, encoding: .ascii),
              name.unicodeScalars.allSatisfy(isTokenScalar) else { return false }
        var valueBytes = bytes[bytes.index(after: colon)...]
        while let first = valueBytes.first, first == 0x20 || first == 0x09 {
            valueBytes = valueBytes.dropFirst()
        }
        while let last = valueBytes.last, last == 0x20 || last == 0x09 {
            valueBytes = valueBytes.dropLast()
        }
        return valueBytes.allSatisfy(isHeaderValueByte)
    }

    private enum ChunkResult {
        case complete(Data)
        case incomplete
        case failure(MCPHTTPProblem)
    }

    private enum LineEnd {
        case found(Int)
        case needMore
        case malformed
    }

    private static func lineEnd(_ bytes: [UInt8], from start: Int) -> LineEnd {
        var index = start
        while index < bytes.count {
            let byte = bytes[index]
            if byte == 0x0D {
                guard index + 1 < bytes.count else { return .needMore }
                return bytes[index + 1] == 0x0A ? .found(index) : .malformed
            }
            if byte == 0x0A { return .malformed }
            index += 1
        }
        return .needMore
    }

    private static func decodeChunked(_ bytes: [UInt8]) -> ChunkResult {
        var index = 0
        var body = Data()
        while true {
            switch lineEnd(bytes, from: index) {
            case .needMore:
                if bytes.count - index > 1024 {
                    return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
                }
                return .incomplete
            case .malformed:
                return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
            case .found(let end):
                var sizeBytes = bytes[index..<end]
                if let semicolon = sizeBytes.firstIndex(of: 0x3B) {
                    sizeBytes = sizeBytes[..<semicolon]
                }
                while let first = sizeBytes.first, first == 0x20 || first == 0x09 {
                    sizeBytes = sizeBytes.dropFirst()
                }
                while let last = sizeBytes.last, last == 0x20 || last == 0x09 {
                    sizeBytes = sizeBytes.dropLast()
                }
                guard !sizeBytes.isEmpty, sizeBytes.count <= 16 else {
                    return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
                }
                var size = 0
                for byte in sizeBytes {
                    let digit: Int
                    switch byte {
                    case 0x30...0x39: digit = Int(byte - 0x30)
                    case 0x41...0x46: digit = Int(byte - 0x41) + 10
                    case 0x61...0x66: digit = Int(byte - 0x61) + 10
                    default:
                        return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
                    }
                    if size > (maximumBodyBytes - body.count) / 16 {
                        return .failure(MCPHTTPProblem(status: 413, message: "Payload Too Large"))
                    }
                    size = size * 16 + digit
                }
                if size > maximumBodyBytes - body.count {
                    return .failure(MCPHTTPProblem(status: 413, message: "Payload Too Large"))
                }
                index = end + 2
                if size == 0 {
                    var trailerBytes = 0
                    while true {
                        switch lineEnd(bytes, from: index) {
                        case .needMore:
                            if trailerBytes > maximumHeaderBytes || bytes.count - index > maximumHeaderBytes {
                                return .failure(MCPHTTPProblem(status: 431, message: "Request Header Fields Too Large"))
                            }
                            return .incomplete
                        case .malformed:
                            return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
                        case .found(let trailerEnd):
                            let line = bytes[index..<trailerEnd]
                            index = trailerEnd + 2
                            if line.isEmpty {
                                return .complete(body)
                            }
                            trailerBytes += line.count + 2
                            guard trailerBytes <= maximumHeaderBytes, isValidHeaderLine(line) else {
                                return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
                            }
                        }
                    }
                }
                guard bytes.count - index >= size + 2 else {
                    if body.count + (bytes.count - index) > maximumBodyBytes + 2 {
                        return .failure(MCPHTTPProblem(status: 413, message: "Payload Too Large"))
                    }
                    return .incomplete
                }
                let chunkEnd = index + size
                body.append(contentsOf: bytes[index..<chunkEnd])
                guard bytes[chunkEnd] == 0x0D, bytes[chunkEnd + 1] == 0x0A else {
                    return .failure(MCPHTTPProblem(status: 400, message: "Bad Request"))
                }
                index = chunkEnd + 2
            }
        }
    }
}

/// Context of the listening endpoint, used for Origin checks and auth.
struct MCPProtocolContext: Sendable {
    let configuredHost: String
    let boundHost: String
    let port: Int
    let wildcard: Bool
    let bearer: String?

    func allowsOrigin(host: String, port originPort: Int) -> Bool {
        guard originPort == port else { return false }
        let originHost = Self.canonicalHost(host)
        let configured = Self.canonicalHost(configuredHost)
        let bound = Self.canonicalHost(boundHost)
        if originHost == configured || originHost == bound { return true }
        if wildcard {
            return Self.isIPLiteral(originHost) || originHost == "localhost"
        }
        if Self.isLoopback(bound) && Self.isLoopback(originHost) {
            return true
        }
        return false
    }

    static func canonicalHost(_ host: String) -> String {
        var trimmed = host
        if trimmed.hasPrefix("["), trimmed.hasSuffix("]"), trimmed.count >= 2 {
            trimmed = String(trimmed.dropFirst().dropLast())
        }
        if let canonical = numericHost(trimmed) { return canonical }
        return trimmed.lowercased()
    }

    static func numericHost(_ host: String) -> String? {
        var ipv4 = in_addr()
        if inet_pton(AF_INET, host, &ipv4) == 1 {
            var buffer = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            if inet_ntop(AF_INET, &ipv4, &buffer, socklen_t(buffer.count)) != nil {
                return decodedCString(buffer)
            }
            return host
        }
        var ipv6 = in6_addr()
        if inet_pton(AF_INET6, host, &ipv6) == 1 {
            var buffer = [CChar](repeating: 0, count: Int(INET6_ADDRSTRLEN))
            if inet_ntop(AF_INET6, &ipv6, &buffer, socklen_t(buffer.count)) != nil {
                return decodedCString(buffer)
            }
            return host.lowercased()
        }
        return nil
    }

    static func isIPLiteral(_ host: String) -> Bool {
        numericHost(host) != nil
    }

    static func isLoopback(_ host: String) -> Bool {
        if host == "localhost" { return true }
        if host == "::1" { return true }
        var ipv4 = in_addr()
        if inet_pton(AF_INET, host, &ipv4) == 1 {
            return withUnsafeBytes(of: &ipv4) { buffer in
                buffer.first == 127
            }
        }
        return false
    }
}

struct MCPOrigin: Sendable, Equatable {
    let host: String
    let port: Int

    static func parse(_ value: String) -> MCPOrigin? {
        guard !value.isEmpty,
              value.unicodeScalars.allSatisfy({ $0.value >= 0x21 && $0.value <= 0x7E }),
              let schemeSeparator = value.range(of: "://") else { return nil }
        let scheme = value[..<schemeSeparator.lowerBound].lowercased()
        guard scheme == "http" else { return nil }
        let authority = String(value[schemeSeparator.upperBound...])
        guard !authority.isEmpty,
              !authority.contains(where: { $0 == "/" || $0 == "?" || $0 == "#" || $0 == "@" }) else {
            return nil
        }

        let host: String
        let portText: String?
        if authority.hasPrefix("[") {
            guard let close = authority.firstIndex(of: "]") else { return nil }
            host = String(authority[authority.index(after: authority.startIndex)..<close])
            let remainder = authority[authority.index(after: close)...]
            if remainder.isEmpty {
                portText = nil
            } else {
                guard remainder.hasPrefix(":") else { return nil }
                portText = String(remainder.dropFirst())
            }
            guard MCPProtocolContext.numericHost(host) != nil,
                  host.contains(":") else { return nil }
        } else {
            if let colon = authority.lastIndex(of: ":") {
                let hostPart = authority[..<colon]
                guard !hostPart.contains(":") else { return nil }
                host = String(hostPart)
                portText = String(authority[authority.index(after: colon)...])
            } else {
                host = authority
                portText = nil
            }
            guard !host.isEmpty,
                  host.unicodeScalars.allSatisfy({ scalar in
                      let v = scalar.value
                      return (v >= 0x30 && v <= 0x39) || (v >= 0x41 && v <= 0x5A)
                          || (v >= 0x61 && v <= 0x7A) || scalar == "." || scalar == "-" || scalar == "_"
                  }) else { return nil }
        }

        let port: Int
        if let portText {
            guard !portText.isEmpty,
                  portText.unicodeScalars.allSatisfy({ $0.value >= 0x30 && $0.value <= 0x39 }),
                  let parsed = Int(portText), parsed >= 1, parsed <= 65535 else { return nil }
            port = parsed
        } else {
            port = 80
        }
        return MCPOrigin(host: MCPProtocolContext.canonicalHost(host), port: port)
    }
}

private func decodedCString(_ buffer: [CChar]) -> String {
    String(decoding: buffer.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
}

enum MCPRequestID: Sendable, Equatable {
    case string(String)
    case integer(Int64)

    var jsonValue: Any {
        switch self {
        case .string(let value): return value
        case .integer(let value): return NSNumber(value: value)
        }
    }
}

/// A validated JSON-RPC request waiting for the application operation it names.
struct MCPParsedRequest {
    let id: MCPRequestID
    let method: String
    let params: MCPObject
}

enum MCPProtocolOutcome {
    case response(MCPHTTPResponse)
    case dispatch(MCPParsedRequest)
}

/// Stateless MCP 2026-07-28 Streamable HTTP entry rules.
@MainActor
enum MCPProtocol {
    static let protocolVersion = "2026-07-28"
    static let supportedVersions = [protocolVersion]
    static let endpointPath = "/mcp"
    static let versionMetadataKey = "io.modelcontextprotocol/protocolVersion"
    static let serverInfoMetadataKey = "io.modelcontextprotocol/serverInfo"

    static let headerMismatchCode = -32020
    static let unsupportedProtocolVersionCode = -32022
    static let parseErrorCode = -32700
    static let invalidRequestCode = -32600
    static let methodNotFoundCode = -32601
    static let invalidParamsCode = -32602
    static let internalErrorCode = -32603

    static let discoverMethod = "server/discover"
    static let pingMethod = "ping"
    static let legacyInitializeMethod = "initialize"
    static let dispatchedMethods: Set<String> = [
        "resources/list", "resources/read", "resources/templates/list", "tools/list", "tools/call"
    ]
    static let cacheableMethods: Set<String> = [
        "resources/list", "resources/read", "resources/templates/list", "tools/list"
    ]

    private enum RevisionResult {
        case current
        case headerMismatch
        case unsupportedProtocolVersion
    }

    static func prepare(_ request: MCPHTTPRequest, context: MCPProtocolContext) -> MCPProtocolOutcome {
        let httpMethod = request.method
        let path = request.path
        if httpMethod != "POST" {
            if path == endpointPath {
                return .response(MCPHTTPResponse.empty(status: 405, headers: ["Allow": "POST"]))
            }
            return .response(MCPHTTPResponse.empty(status: 404))
        }
        guard path == endpointPath else {
            return .response(MCPHTTPResponse.empty(status: 404))
        }
        guard originAllowed(request, context: context) else {
            return .response(MCPHTTPResponse.empty(status: 403))
        }
        guard authorized(request, bearer: context.bearer) else {
            return .response(MCPHTTPResponse.empty(status: 401, headers: ["WWW-Authenticate": "Bearer"]))
        }
        guard contentTypeIsJSON(request) else {
            return .response(MCPHTTPResponse.plain(status: 415, message: "Unsupported Media Type"))
        }
        guard acceptsJSON(request) else {
            return .response(MCPHTTPResponse.empty(status: 406))
        }

        guard let decoded = try? JSONSerialization.jsonObject(with: request.body, options: []),
              let object = decoded as? [String: Any] else {
            if request.body.isEmpty {
                return .response(errorResponse(id: nil, code: parseErrorCode, message: "Parse error",
                                               status: 400))
            }
            // A valid JSON value that is not an object is a malformed envelope;
            // syntactically invalid JSON is the only parse error.
            if (try? JSONSerialization.jsonObject(with: request.body, options: [.fragmentsAllowed])) != nil {
                return .response(errorResponse(id: nil, code: invalidRequestCode, message: "Invalid Request",
                                               status: 400))
            }
            return .response(errorResponse(id: nil, code: parseErrorCode, message: "Parse error",
                                           status: 400))
        }

        guard let jsonrpc = object["jsonrpc"] as? String, jsonrpc == "2.0",
              let method = object["method"] as? String, !method.isEmpty else {
            let id = readableID(object["id"])
            return .response(errorResponse(id: id, code: invalidRequestCode, message: "Invalid Request",
                                           status: 400))
        }

        let hasID = object.keys.contains("id")
        if !hasID {
            if let params = object["params"], !(params is [String: Any]) {
                return .response(errorResponse(id: nil, code: invalidRequestCode, message: "Invalid Request",
                                               status: 400))
            }
            if let version = request.singleValue("mcp-protocol-version"), !version.isEmpty,
               !supportedVersions.contains(version) {
                return .response(unsupportedVersionResponse(id: nil, requested: version))
            }
            return .response(MCPHTTPResponse.empty(status: 202))
        }

        guard let rawID = object["id"], let id = parseRequestID(rawID) else {
            return .response(errorResponse(id: nil, code: invalidRequestCode, message: "Invalid Request",
                                           status: 400))
        }
        let params = object["params"] as? [String: Any] ?? [:]
        let metadataVersion = (params["_meta"] as? [String: Any])?[versionMetadataKey] as? String
        let headerVersion = protocolVersionHeader(request)
        let revision = versionCheck(header: headerVersion, metadata: metadataVersion)
        let mirrors = mirrorCheck(method: method, request: request, params: params)

        if revision == .headerMismatch || !mirrors {
            return .response(errorResponse(id: id, code: headerMismatchCode, message: "Header mismatch",
                                           status: 400))
        }
        if revision == .unsupportedProtocolVersion {
            return .response(unsupportedVersionResponse(id: id, requested: headerVersion ?? ""))
        }

        switch method {
        case discoverMethod:
            return .response(successResponse(id: id, result: discoverResult()))
        case legacyInitializeMethod:
            return .response(errorResponse(id: id, code: methodNotFoundCode, message: "Method not found",
                                           status: 404))
        case pingMethod:
            return .response(successResponse(id: id, result: serverResult(["resultType": "complete"])))
        case _ where dispatchedMethods.contains(method):
            if let problem = parameterProblem(method: method, params: params) {
                return .response(errorResponse(id: id, code: invalidParamsCode, message: problem,
                                               status: 200))
            }
            return .dispatch(MCPParsedRequest(id: id, method: method, params: params))
        default:
            return .response(errorResponse(id: id, code: methodNotFoundCode, message: "Method not found",
                                           status: 404))
        }
    }

    static func complete(_ parsed: MCPParsedRequest, result: MCPObject) -> MCPHTTPResponse {
        var normalized = result
        if normalized["resultType"] == nil {
            normalized["resultType"] = "complete"
        }
        let resultType = normalized["resultType"] as? String
        if cacheableMethods.contains(parsed.method), resultType == "complete" {
            if normalized["ttlMs"] == nil {
                normalized["ttlMs"] = 0
            }
            if normalized["cacheScope"] == nil {
                normalized["cacheScope"] = "private"
            }
        }
        addServerInfo(to: &normalized)
        return successResponse(id: parsed.id, result: normalized)
    }

    static func failure(_ parsed: MCPParsedRequest, error: Error) -> MCPHTTPResponse {
        guard let failure = error as? MCPFailure else {
            return errorResponse(id: parsed.id, code: internalErrorCode, message: "Internal error", status: 200)
        }
        switch failure {
        case .notFound(let message):
            return errorResponse(id: parsed.id, code: invalidParamsCode,
                                 message: nonEmpty(message, fallback: "Not found"), status: 200)
        case .invalid(let message):
            return errorResponse(id: parsed.id, code: invalidParamsCode,
                                 message: nonEmpty(message, fallback: "Invalid params"), status: 200)
        case .unavailable(let message):
            return errorResponse(id: parsed.id, code: internalErrorCode,
                                 message: nonEmpty(message, fallback: "Unavailable"), status: 200)
        }
    }

    // MARK: - Checks

    private static func originAllowed(_ request: MCPHTTPRequest, context: MCPProtocolContext) -> Bool {
        let origins = request.values("origin")
        if origins.isEmpty { return true }
        guard origins.count == 1, let origin = MCPOrigin.parse(origins[0]) else { return false }
        return context.allowsOrigin(host: origin.host, port: origin.port)
    }

    private static func authorized(_ request: MCPHTTPRequest, bearer: String?) -> Bool {
        guard let bearer else { return true }
        let values = request.values("authorization")
        guard values.count == 1 else { return false }
        let value = values[0]
        guard let separator = value.firstIndex(where: { $0 == " " || $0 == "\t" }) else { return false }
        let scheme = value[..<separator]
        guard scheme.lowercased() == "bearer" else { return false }
        let remainder = value[separator...].drop(while: { $0 == " " || $0 == "\t" })
        return !remainder.isEmpty && remainder == bearer
    }

    private static func contentTypeIsJSON(_ request: MCPHTTPRequest) -> Bool {
        let values = request.values("content-type")
        guard values.count == 1 else { return false }
        let media = values[0].split(separator: ";", maxSplits: 1, omittingEmptySubsequences: false).first
            .map { $0.trimmingCharacters(in: .whitespaces).lowercased() } ?? ""
        return media == "application/json"
    }

    private static func acceptsJSON(_ request: MCPHTTPRequest) -> Bool {
        let values = request.values("accept")
        if values.isEmpty { return true }
        for value in values {
            for entry in value.split(separator: ",") {
                let parts = entry.split(separator: ";", omittingEmptySubsequences: false)
                guard let mediaPart = parts.first else { continue }
                let media = mediaPart.trimmingCharacters(in: .whitespaces).lowercased()
                let rejected = parts.dropFirst().contains { part in
                    let parameter = part.trimmingCharacters(in: .whitespaces).lowercased()
                    guard parameter.hasPrefix("q=") else { return false }
                    return Double(parameter.dropFirst(2)) == 0
                }
                if rejected { continue }
                if media == "application/json" || media == "application/*" || media == "*/*" {
                    return true
                }
            }
        }
        return false
    }

    private static func protocolVersionHeader(_ request: MCPHTTPRequest) -> String? {
        guard let value = request.singleValue("mcp-protocol-version"),
              !value.isEmpty,
              isSafeHeaderValue(value) else { return nil }
        return value
    }

    private static func versionCheck(header: String?, metadata: String?) -> RevisionResult {
        guard let header, let metadata, !header.isEmpty, !metadata.isEmpty, header == metadata else {
            return .headerMismatch
        }
        return supportedVersions.contains(metadata) ? .current : .unsupportedProtocolVersion
    }

    private static func mirrorCheck(method: String, request: MCPHTTPRequest, params: [String: Any]) -> Bool {
        guard let headerMethod = request.singleValue("mcp-method"),
              isSafeHeaderValue(headerMethod),
              headerMethod == method else { return false }
        for header in request.headers where header.name.hasPrefix("mcp-param-") {
            guard decodeHeaderValue(header.value) != nil else { return false }
        }
        guard method == "tools/call" || method == "resources/read" else { return true }
        let sourceKey = method == "tools/call" ? "name" : "uri"
        guard let target = params[sourceKey] as? String, !target.isEmpty else { return false }
        guard let rawName = request.singleValue("mcp-name"),
              let decoded = decodeHeaderValue(rawName) else { return false }
        return decoded == target
    }

    private static func decodeHeaderValue(_ value: String) -> String? {
        let prefix = "=?base64?"
        let suffix = "?="
        if value.hasPrefix(prefix) {
            guard value.hasSuffix(suffix), value.count >= prefix.count + suffix.count else { return nil }
            let payloadStart = value.index(value.startIndex, offsetBy: prefix.count)
            let payloadEnd = value.index(value.endIndex, offsetBy: -suffix.count)
            let payload = String(value[payloadStart..<payloadEnd])
            guard payload.unicodeScalars.allSatisfy({ scalar in
                let v = scalar.value
                return (v >= 0x30 && v <= 0x39) || (v >= 0x41 && v <= 0x5A)
                    || (v >= 0x61 && v <= 0x7A) || scalar == "+" || scalar == "/" || scalar == "="
            }), let data = Data(base64Encoded: payload, options: []),
               let decoded = String(data: data, encoding: .utf8) else { return nil }
            return decoded
        }
        guard isSafeHeaderValue(value) else { return nil }
        return value
    }

    private static func isSafeHeaderValue(_ value: String) -> Bool {
        value.unicodeScalars.allSatisfy { scalar in
            scalar.value == 0x09 || (scalar.value >= 0x20 && scalar.value <= 0x7E)
        }
    }

    private static func parameterProblem(method: String, params: [String: Any]) -> String? {
        switch method {
        case "tools/call":
            if let arguments = params["arguments"], !(arguments is [String: Any]) {
                return "Invalid params: arguments must be an object"
            }
        case "tools/list", "resources/list", "resources/templates/list":
            if let cursor = params["cursor"], !(cursor is String) {
                return "Invalid params: cursor must be a string"
            }
        default:
            break
        }
        return nil
    }

    private static func readableID(_ raw: Any?) -> MCPRequestID? {
        guard let raw else { return nil }
        return parseRequestID(raw)
    }

    private static func parseRequestID(_ raw: Any) -> MCPRequestID? {
        if let string = raw as? String { return .string(string) }
        guard let number = raw as? NSNumber,
              CFGetTypeID(number) != CFBooleanGetTypeID(),
              !CFNumberIsFloatType(number) else { return nil }
        let integer = number.int64Value
        guard number.compare(NSNumber(value: integer)) == .orderedSame else { return nil }
        return .integer(integer)
    }

    // MARK: - Responses

    private static func successResponse(id: MCPRequestID?, result: MCPObject) -> MCPHTTPResponse {
        var response: MCPObject = ["jsonrpc": "2.0", "result": result]
        if let id {
            response["id"] = id.jsonValue
        }
        guard let data = MCPHTTPResponse.jsonData(response) else {
            return errorResponse(id: id, code: internalErrorCode, message: "Internal error", status: 200)
        }
        return MCPHTTPResponse(status: 200, headers: ["Content-Type": "application/json"], body: data)
    }

    private static func errorResponse(id: MCPRequestID?, code: Int, message: String,
                                      data: Any? = nil, status: Int) -> MCPHTTPResponse {
        var error: MCPObject = ["code": code, "message": message]
        if let data { error["data"] = data }
        let response: MCPObject = [
            "jsonrpc": "2.0",
            "id": id?.jsonValue ?? NSNull(),
            "error": error
        ]
        guard let body = MCPHTTPResponse.jsonData(response) else {
            return MCPHTTPResponse(status: 500, headers: ["Content-Type": "application/json"],
                                   body: Data("{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32603,\"message\":\"Internal error\"}}".utf8))
        }
        return MCPHTTPResponse(status: status, headers: ["Content-Type": "application/json"], body: body)
    }

    private static func unsupportedVersionResponse(id: MCPRequestID?, requested: String) -> MCPHTTPResponse {
        errorResponse(id: id, code: unsupportedProtocolVersionCode, message: "Unsupported protocol version",
                      data: ["supported": supportedVersions, "requested": requested], status: 400)
    }

    private static func discoverResult() -> MCPObject {
        serverResult([
            "resultType": "complete",
            "supportedVersions": supportedVersions,
            "capabilities": [
                "resources": MCPObject(),
                "tools": MCPObject()
            ] as MCPObject,
            "ttlMs": 3_600_000,
            "cacheScope": "public"
        ])
    }

    private static func serverResult(_ base: MCPObject) -> MCPObject {
        var result = base
        addServerInfo(to: &result)
        return result
    }

    private static func addServerInfo(to result: inout MCPObject) {
        let info: MCPObject = ["name": "Obelisk", "version": AppIdentity.version]
        if var metadata = result["_meta"] as? MCPObject {
            if metadata[serverInfoMetadataKey] == nil {
                metadata[serverInfoMetadataKey] = info
                result["_meta"] = metadata
            }
        } else if result["_meta"] == nil {
            result["_meta"] = [serverInfoMetadataKey: info] as MCPObject
        }
    }

    private static func nonEmpty(_ message: String, fallback: String) -> String {
        message.isEmpty ? fallback : message
    }
}
