import Foundation
import XCTest
@testable import Obelisk

@MainActor
final class MCPTransportTests: XCTestCase {
    private func start(_ transport: MCPTransport, host: String = "127.0.0.1", port: Int,
                       bearer: String? = nil, log: MCPTestStatusLog,
                       dispatch: @escaping @MainActor (String, MCPObject) async throws -> MCPObject = { _, _ in
                           MCPObject()
                       }) {
        transport.start(host: host, port: port, bearer: bearer,
                        status: { log.append($0) }, dispatch: dispatch)
    }

    private func expectStatus(_ label: String, on log: MCPTestStatusLog) -> XCTestExpectation {
        let expectation = XCTestExpectation(description: label)
        log.onChange = { status in
            if status == label { expectation.fulfill() }
        }
        return expectation
    }

    private func decode(_ response: MCPTestResponse) -> MCPObject? {
        mcpWireTestJSONResponse(response)
    }

    // MARK: Binding

    func testInvalidSettingsReportInvalidAndNeverBind() async throws {
        let port = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()
        let invalid = expectStatus("invalid", on: log)
        start(transport, host: "", port: port, log: log)
        await fulfillment(of: [invalid], timeout: 2)
        XCTAssertEqual(log.values, ["invalid"])
        let offAfterInvalid = XCTestExpectation(description: "off after invalid")
        log.onChange = { status in if status == "off" { offAfterInvalid.fulfill() } }
        transport.stop()
        await fulfillment(of: [offAfterInvalid], timeout: 2)
        XCTAssertEqual(log.values, ["invalid", "off"])

        let invalidPort = expectStatus("invalid", on: log)
        start(transport, host: "127.0.0.1", port: 0, log: log)
        await fulfillment(of: [invalidPort], timeout: 2)
        XCTAssertEqual(log.values, ["invalid", "off", "invalid"])

        let invalidHighPort = expectStatus("invalid", on: log)
        start(transport, host: "127.0.0.1", port: 65536, log: log)
        await fulfillment(of: [invalidHighPort], timeout: 2)
        XCTAssertEqual(log.values, ["invalid", "off", "invalid", "invalid"])

        let emptyBearer = expectStatus("invalid", on: log)
        start(transport, host: "127.0.0.1", port: port, bearer: "", log: log)
        await fulfillment(of: [emptyBearer], timeout: 2)
        XCTAssertEqual(log.values, ["invalid", "off", "invalid", "invalid", "invalid"])
    }

    func testOccupiedPortReportsBindFailedWithoutDisturbingTheExistingListener() async throws {
        let port = try mcpWireTestFreePort()
        let first = MCPTransport()
        let second = MCPTransport()
        defer { first.stop(); second.stop() }
        let firstLog = MCPTestStatusLog()
        let firstListening = expectStatus("listening", on: firstLog)
        start(first, port: port, log: firstLog)
        await fulfillment(of: [firstListening], timeout: 5)

        let secondLog = MCPTestStatusLog()
        let failed = expectStatus("bindFailed", on: secondLog)
        start(second, port: port, log: secondLog)
        await fulfillment(of: [failed], timeout: 5)
        XCTAssertEqual(secondLog.values, ["bindFailed"])

        let discover = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                request: MCPTestWire.mcpRequest(method: "server/discover"))
        XCTAssertEqual(discover.status, 200)
        let off = expectStatus("off", on: secondLog)
        second.stop()
        await fulfillment(of: [off], timeout: 2)
        XCTAssertEqual(secondLog.values, ["bindFailed", "off"])
    }

    func testExactIPv6HostnameWildcardAndInterfaceBindingsServeDiscovery() async throws {
        func check(host: String, connectHosts: [String], ipv6Port: Bool = false,
                   file: StaticString = #filePath, line: UInt = #line) async throws {
            let port = try mcpWireTestFreePort(ipv6: ipv6Port)
            let transport = MCPTransport()
            defer { transport.stop() }
            let log = MCPTestStatusLog()
            let listening = expectStatus("listening", on: log)
            start(transport, host: host, port: port, log: log)
            await fulfillment(of: [listening], timeout: 5)
            XCTAssertEqual(log.values, ["listening"], "\(host)", file: file, line: line)
            for connectHost in connectHosts {
                let response = try await mcpWireTestRawExchange(
                    host: connectHost, port: port,
                    request: MCPTestWire.mcpRequest(method: "server/discover"))
                XCTAssertEqual(response.status, 200, "\(host) via \(connectHost)", file: file, line: line)
                XCTAssertNotNil(decode(response)?["result"] as? MCPObject, "\(host)", file: file, line: line)
            }
            let off = expectStatus("off", on: log)
            transport.stop()
            await fulfillment(of: [off], timeout: 2)
            XCTAssertEqual(log.values, ["listening", "off"], "\(host)", file: file, line: line)
        }

        try await check(host: "::1", connectHosts: ["::1"], ipv6Port: true)
        try await check(host: "localhost", connectHosts: ["127.0.0.1"])
        try await check(host: "0.0.0.0", connectHosts: ["127.0.0.1"])
        try await check(host: "::", connectHosts: ["127.0.0.1", "::1"], ipv6Port: true)
        try await check(host: "lo0", connectHosts: ["127.0.0.1"])
    }

    // MARK: Wire

    func testDiscoverPingDispatchAndUnsupportedMethodsWorkOverTheWire() async throws {
        let port = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()
        let listening = expectStatus("listening", on: log)
        var calls: [(String, MCPObject)] = []
        start(transport, port: port, log: log) { method, params in
            calls.append((method, params))
            switch method {
            case "tools/list":
                return ["tools": [["name": "account.refresh", "inputSchema": ["type": "object"]] as MCPObject]]
            case "tools/call":
                if params["name"] as? String == "missing" {
                    throw MCPFailure.notFound("No such tool")
                }
                return ["content": [["type": "text", "text": "ok"] as MCPObject]]
            case "resources/list":
                return ["resources": [[
                    "uri": "obelisk://", "name": "Obelisk", "mimeType": "application/json"
                ] as MCPObject]]
            case "resources/templates/list":
                return ["resourceTemplates": [["uriTemplate": "obelisk://stores/{store}", "name": "Store"] as MCPObject]]
            case "resources/read":
                return ["contents": [["uri": params["uri"] ?? "obelisk://", "text": "{}"] as MCPObject]]
            default:
                return MCPObject()
            }
        }
        await fulfillment(of: [listening], timeout: 5)

        let discoverRaw = MCPTestWire.mcpRequest(method: "server/discover", id: "discover-1")
        let discover = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port, request: discoverRaw)
        XCTAssertEqual(discover.status, 200)
        XCTAssertEqual(discover.headers["content-type"], "application/json")
        let discoverJSON = decode(discover)
        XCTAssertEqual(discoverJSON?["id"] as? String, "discover-1")
        let discoverResult = discoverJSON?["result"] as? MCPObject
        XCTAssertEqual(discoverResult?["supportedVersions"] as? [String], ["2026-07-28"])
        XCTAssertEqual(discoverResult?["resultType"] as? String, "complete")
        let capabilities = discoverResult?["capabilities"] as? MCPObject
        XCTAssertNotNil(capabilities?["tools"] as? MCPObject)
        XCTAssertNotNil(capabilities?["resources"] as? MCPObject)
        XCTAssertTrue(calls.isEmpty)

        let ping = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                            request: MCPTestWire.mcpRequest(method: "ping", id: 2))
        XCTAssertEqual(ping.status, 200)
        XCTAssertEqual((decode(ping)?["result"] as? MCPObject)?["resultType"] as? String, "complete")
        XCTAssertTrue(calls.isEmpty)

        let initialize = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                  request: MCPTestWire.mcpRequest(method: "initialize", id: 3))
        XCTAssertEqual(initialize.status, 404)
        XCTAssertEqual(mcpWireTestResponseErrorCode(initialize), -32601)
        XCTAssertTrue(calls.isEmpty)

        let prompts = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                               request: MCPTestWire.mcpRequest(method: "prompts/list", id: 4))
        XCTAssertEqual(prompts.status, 404)
        XCTAssertEqual(mcpWireTestResponseErrorCode(prompts), -32601)
        XCTAssertTrue(calls.isEmpty)

        let notification = MCPTestWire.rawHTTP(
            body: MCPTestWire.rpcBody(id: nil, method: "notifications/initialized", params: nil))
        let notificationResponse = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                            request: notification)
        XCTAssertEqual(notificationResponse.status, 202)
        XCTAssertEqual(notificationResponse.body, Data())
        XCTAssertTrue(calls.isEmpty)

        let toolsList = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                 request: MCPTestWire.mcpRequest(method: "tools/list", id: 5,
                                                                                 params: MCPTestWire.params(["cursor": "c1"])))
        XCTAssertEqual(toolsList.status, 200)
        let toolsResult = decode(toolsList)?["result"] as? MCPObject
        XCTAssertEqual(toolsResult?["resultType"] as? String, "complete")
        XCTAssertNotNil(toolsResult?["ttlMs"] as? NSNumber)
        XCTAssertEqual(toolsResult?["cacheScope"] as? String, "private")
        XCTAssertEqual((toolsResult?["tools"] as? [MCPObject])?.first?["name"] as? String, "account.refresh")
        XCTAssertEqual(calls.map { $0.0 }, ["tools/list"])
        XCTAssertEqual(calls.first.map { $0.1["cursor"] as? String } ?? nil, "c1")

        let toolArguments: MCPObject = ["slot": "main"]
        let call = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(
                method: "tools/call", id: 6,
                params: MCPTestWire.params(["name": "account.refresh", "arguments": toolArguments]),
                nameHeader: "account.refresh"))
        XCTAssertEqual(call.status, 200)
        XCTAssertEqual((decode(call)?["result"] as? MCPObject)?["resultType"] as? String, "complete")
        XCTAssertEqual(calls.last?.0, "tools/call")
        XCTAssertEqual(calls.last?.1["name"] as? String, "account.refresh")
        XCTAssertEqual((calls.last?.1["arguments"] as? MCPObject)?["slot"] as? String, "main")

        let missing = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(
                method: "tools/call", id: 7,
                params: MCPTestWire.params(["name": "missing", "arguments": MCPObject()]),
                nameHeader: "missing"))
        XCTAssertEqual(missing.status, 200)
        XCTAssertEqual(mcpWireTestResponseErrorCode(missing), -32602)
        XCTAssertEqual(((decode(missing)?["error"] as? MCPObject)?["message"] as? String), "No such tool")

        let resourcesList = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(method: "resources/list", id: 8))
        XCTAssertEqual(resourcesList.status, 200)
        let templates = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(method: "resources/templates/list", id: 9))
        XCTAssertEqual(templates.status, 200)
        let uri = "obelisk://settings/mcp"
        let read = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(method: "resources/read", id: 10,
                                            params: MCPTestWire.params(["uri": uri]), nameHeader: uri))
        XCTAssertEqual(read.status, 200)
        XCTAssertNotNil(decode(read)?["result"] as? MCPObject)
        XCTAssertEqual(Set(calls.map { $0.0 }),
                       Set(["tools/list", "tools/call", "resources/list", "resources/templates/list",
                            "resources/read"]))
    }

    func testVersionAndMirrorErrorsTravelOverTheWire() async throws {
        let port = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()
        let listening = expectStatus("listening", on: log)
        start(transport, port: port, log: log)
        await fulfillment(of: [listening], timeout: 5)

        let missingVersion = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(method: "ping", versionHeader: nil))
        XCTAssertEqual(missingVersion.status, 400)
        XCTAssertEqual(mcpWireTestResponseErrorCode(missingVersion), -32020)

        let unsupported = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(method: "ping", metaVersion: "2025-11-25",
                                            versionHeader: "2025-11-25"))
        XCTAssertEqual(unsupported.status, 400)
        XCTAssertEqual(mcpWireTestResponseErrorCode(unsupported), -32022)
        let data = mcpWireTestErrorData(decode(unsupported))
        XCTAssertEqual(data?["supported"] as? [String], ["2026-07-28"])
        XCTAssertEqual(data?["requested"] as? String, "2025-11-25")

        let nameMismatch = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(
                method: "tools/call", params: MCPTestWire.params(["name": "demo", "arguments": MCPObject()]),
                nameHeader: "other"))
        XCTAssertEqual(nameMismatch.status, 400)
        XCTAssertEqual(mcpWireTestResponseErrorCode(nameMismatch), -32020)
    }

    func testAuthenticationAndOriginAreEnforcedAndSecretsAreNotEchoed() async throws {
        let port = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()
        let listening = expectStatus("listening", on: log)
        start(transport, port: port, bearer: "secret-token", log: log) { method, _ in
            if method == "tools/list" {
                return ["tools": [MCPObject()]]
            }
            return MCPObject()
        }
        await fulfillment(of: [listening], timeout: 5)

        let discover = MCPTestWire.mcpRequest(method: "server/discover", authorization: nil)
        let missing = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port, request: discover)
        XCTAssertEqual(missing.status, 401)
        XCTAssertEqual(missing.headers["www-authenticate"], "Bearer")
        XCTAssertFalse(String(decoding: missing.body, as: UTF8.self).contains("secret-token"))

        let wrong = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                             request: MCPTestWire.mcpRequest(method: "server/discover",
                                                                             authorization: "Bearer wrong"))
        XCTAssertEqual(wrong.status, 401)
        XCTAssertFalse(String(decoding: wrong.body, as: UTF8.self).contains("wrong"))

        let allowedOrigin = "http://127.0.0.1:\(port)"
        let accepted = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(method: "server/discover", authorization: "Bearer secret-token",
                                            origin: allowedOrigin))
        XCTAssertEqual(accepted.status, 200)

        let lowercaseScheme = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(method: "server/discover",
                                            authorization: "bearer secret-token"))
        XCTAssertEqual(lowercaseScheme.status, 200)

        let rejectedOrigin = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.mcpRequest(method: "server/discover", authorization: "Bearer secret-token",
                                            origin: "http://evil.example:\(port)"))
        XCTAssertEqual(rejectedOrigin.status, 403)
        XCTAssertFalse(String(decoding: rejectedOrigin.body, as: UTF8.self).contains("secret-token"))
    }

    func testFramingChunkingMalformedBodiesAndPipelinedRequestsAreSafe() async throws {
        let port = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()
        let listening = expectStatus("listening", on: log)
        var dispatchCount = 0
        start(transport, port: port, log: log) { _, _ in
            dispatchCount += 1
            return ["tools": [MCPObject()]]
        }
        await fulfillment(of: [listening], timeout: 5)

        let invalidJSON = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                  request: MCPTestWire.rawHTTP(body: Data("{".utf8)))
        XCTAssertEqual(invalidJSON.status, 400)
        XCTAssertEqual(mcpWireTestResponseErrorCode(invalidJSON), -32700)
        XCTAssertTrue(decode(invalidJSON)?["id"] is NSNull)

        let batch = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: port,
            request: MCPTestWire.rawHTTP(body: MCPTestWire.jsonData([
                ["jsonrpc": "2.0", "id": 1, "method": "ping"],
                ["jsonrpc": "2.0", "id": 2, "method": "ping"]
            ])))
        XCTAssertEqual(batch.status, 400)
        XCTAssertEqual(mcpWireTestResponseErrorCode(batch), -32600)

        let duplicateLength = Data(
            "POST /mcp HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{}".utf8)
        let duplicateResponse = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                         request: duplicateLength)
        XCTAssertEqual(duplicateResponse.status, 400)

        let get = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                           request: MCPTestWire.rawHTTP(method: "GET", contentLength: false))
        XCTAssertEqual(get.status, 405)
        XCTAssertEqual(get.headers["allow"], "POST")

        let other = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                             request: MCPTestWire.rawHTTP(path: "/other"))
        XCTAssertEqual(other.status, 404)

        let discoverBody = MCPTestWire.rpcBody(
            id: 21, method: "server/discover",
            params: MCPTestWire.params())
        let split = discoverBody.count / 2
        let firstChunk = discoverBody.prefix(split)
        let secondChunk = discoverBody.dropFirst(split)
        var chunked = Data("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: server/discover\r\n\r\n".utf8)
        chunked.append(Data("\(String(firstChunk.count, radix: 16))\r\n".utf8))
        chunked.append(Data(firstChunk))
        chunked.append(Data("\r\n\(String(secondChunk.count, radix: 16))\r\n".utf8))
        chunked.append(Data(secondChunk))
        chunked.append(Data("\r\n0\r\n\r\n".utf8))
        let chunkedResponse = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                       request: chunked)
        XCTAssertEqual(chunkedResponse.status, 200)
        XCTAssertEqual(mcpWireTestInteger(decode(chunkedResponse)?["id"]), 21)

        let firstRequest = MCPTestWire.mcpRequest(method: "tools/list", id: 31)
        let secondRequest = MCPTestWire.mcpRequest(method: "tools/list", id: 32)
        var pipelined = firstRequest
        pipelined.append(secondRequest)
        let pipelinedResponse = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                         request: pipelined)
        XCTAssertEqual(pipelinedResponse.status, 200)
        XCTAssertEqual(mcpWireTestInteger(decode(pipelinedResponse)?["id"]), 31)
        XCTAssertEqual(dispatchCount, 1, "a second pipelined request is not processed")
    }

    // MARK: Lifecycle and races

    func testStopClosesTheListenerReportsOffOnceAndRefusesLaterConnections() async throws {
        let port = try mcpWireTestFreePort()
        let transport = MCPTransport()
        let log = MCPTestStatusLog()
        let listening = expectStatus("listening", on: log)
        start(transport, port: port, log: log)
        await fulfillment(of: [listening], timeout: 5)

        let discover = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                                request: MCPTestWire.mcpRequest(method: "server/discover"))
        XCTAssertEqual(discover.status, 200)

        let off = expectStatus("off", on: log)
        transport.stop()
        await fulfillment(of: [off], timeout: 2)
        XCTAssertEqual(log.values, ["listening", "off"])
        transport.stop()
        try? await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(log.values, ["listening", "off"], "stop is idempotent")
        do {
            _ = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                         request: MCPTestWire.mcpRequest(method: "server/discover"))
            XCTFail("a stopped listener must not accept connections")
        } catch {
            XCTAssertNotEqual(error as? MCPTestClientError, .timeout)
        }
    }

    func testRebindReplacesAddressPortAndTokenAndClosesTheOldEndpoint() async throws {
        let firstPort = try mcpWireTestFreePort()
        let secondPort = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()

        let firstListening = expectStatus("listening", on: log)
        start(transport, port: firstPort, bearer: "old-token", log: log)
        await fulfillment(of: [firstListening], timeout: 5)
        let oldAuthorized = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: firstPort,
            request: MCPTestWire.mcpRequest(method: "server/discover", authorization: "Bearer old-token"))
        XCTAssertEqual(oldAuthorized.status, 200)

        // Same address and port with a new token: old connections and credentials stop working.
        let sameAddressListening = expectStatus("listening", on: log)
        start(transport, port: firstPort, bearer: "new-token", log: log)
        await fulfillment(of: [sameAddressListening], timeout: 5)
        let oldToken = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: firstPort,
            request: MCPTestWire.mcpRequest(method: "server/discover", authorization: "Bearer old-token"))
        XCTAssertEqual(oldToken.status, 401)
        let newToken = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: firstPort,
            request: MCPTestWire.mcpRequest(method: "server/discover", authorization: "Bearer new-token"))
        XCTAssertEqual(newToken.status, 200)
        XCTAssertEqual(log.values, ["listening", "listening"])

        // Changing host and port closes the old endpoint.
        let movedListening = expectStatus("listening", on: log)
        start(transport, host: "::1", port: secondPort, bearer: "new-token", log: log)
        await fulfillment(of: [movedListening], timeout: 5)
        do {
            _ = try await mcpWireTestRawExchange(
                host: "127.0.0.1", port: firstPort,
                request: MCPTestWire.mcpRequest(method: "server/discover", authorization: "Bearer new-token"))
            XCTFail("the old address must be closed after rebind")
        } catch {
            XCTAssertNotEqual(error as? MCPTestClientError, .timeout)
        }
        let moved = try await mcpWireTestRawExchange(
            host: "::1", port: secondPort,
            request: MCPTestWire.mcpRequest(method: "server/discover", authorization: "Bearer new-token"))
        XCTAssertEqual(moved.status, 200)

        // Rebinding to a port occupied by another listener fails without reopening the old port.
        let occupiedPort = try mcpWireTestFreePort()
        let occupant = MCPTransport()
        defer { occupant.stop() }
        let occupantLog = MCPTestStatusLog()
        let occupantListening = expectStatus("listening", on: occupantLog)
        start(occupant, port: occupiedPort, log: occupantLog)
        await fulfillment(of: [occupantListening], timeout: 5)

        let failed = expectStatus("bindFailed", on: log)
        start(transport, host: "127.0.0.1", port: occupiedPort, bearer: nil, log: log)
        await fulfillment(of: [failed], timeout: 5)
        XCTAssertEqual(log.values.last, "bindFailed")
        let occupiedStillListening = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: occupiedPort,
            request: MCPTestWire.mcpRequest(method: "server/discover"))
        XCTAssertEqual(occupiedStillListening.status, 200)
        do {
            _ = try await mcpWireTestRawExchange(
                host: "::1", port: secondPort,
                request: MCPTestWire.mcpRequest(method: "server/discover"))
            XCTFail("the previous address must be closed after a failed rebind")
        } catch {
            XCTAssertNotEqual(error as? MCPTestClientError, .timeout)
        }
    }

    func testInvalidAndFailedRebindsClearTheOldListener() async throws {
        let port = try mcpWireTestFreePort()
        let nextPort = try mcpWireTestFreePort()
        let occupiedPort = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()

        let listening = expectStatus("listening", on: log)
        start(transport, port: port, log: log)
        await fulfillment(of: [listening], timeout: 5)

        let invalid = expectStatus("invalid", on: log)
        start(transport, host: "", port: port, log: log)
        await fulfillment(of: [invalid], timeout: 2)
        XCTAssertEqual(log.values, ["listening", "invalid"])
        do {
            _ = try await mcpWireTestRawExchange(host: "127.0.0.1", port: port,
                                         request: MCPTestWire.mcpRequest(method: "server/discover"))
            XCTFail("an invalid rebind must close the old listener")
        } catch {
            XCTAssertNotEqual(error as? MCPTestClientError, .timeout)
        }

        let listeningAgain = expectStatus("listening", on: log)
        start(transport, port: nextPort, log: log)
        await fulfillment(of: [listeningAgain], timeout: 5)

        let occupant = MCPTransport()
        defer { occupant.stop() }
        let occupantLog = MCPTestStatusLog()
        let occupantListening = expectStatus("listening", on: occupantLog)
        start(occupant, port: occupiedPort, log: occupantLog)
        await fulfillment(of: [occupantListening], timeout: 5)

        let failed = expectStatus("bindFailed", on: log)
        start(transport, port: occupiedPort, log: log)
        await fulfillment(of: [failed], timeout: 5)
        XCTAssertEqual(log.values, ["listening", "invalid", "listening", "bindFailed"])
        do {
            _ = try await mcpWireTestRawExchange(host: "127.0.0.1", port: nextPort,
                                         request: MCPTestWire.mcpRequest(method: "server/discover"))
            XCTFail("a bind failure must close the old listener")
        } catch {
            XCTAssertNotEqual(error as? MCPTestClientError, .timeout)
        }
        let occupantResponse = try await mcpWireTestRawExchange(
            host: "127.0.0.1", port: occupiedPort,
            request: MCPTestWire.mcpRequest(method: "server/discover"))
        XCTAssertEqual(occupantResponse.status, 200)
    }

    func testStaleBindingCallbacksAreIgnoredAfterImmediateStopAndRebind() async throws {
        let firstPort = try mcpWireTestFreePort()
        let secondPort = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()

        let off = expectStatus("off", on: log)
        start(transport, port: firstPort, log: log)
        transport.stop()
        await fulfillment(of: [off], timeout: 2)
        try? await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(log.values, ["off"], "a late ready callback after stop is ignored")
        do {
            _ = try await mcpWireTestRawExchange(host: "127.0.0.1", port: firstPort,
                                         request: MCPTestWire.mcpRequest(method: "server/discover"))
            XCTFail("the immediately stopped listener must not serve")
        } catch {
            XCTAssertNotEqual(error as? MCPTestClientError, .timeout)
        }

        let listening = expectStatus("listening", on: log)
        start(transport, port: firstPort, log: log)
        start(transport, port: secondPort, log: log)
        await fulfillment(of: [listening], timeout: 5)
        try? await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(log.values, ["off", "listening"],
                       "only the newest binding reports listening")
        do {
            _ = try await mcpWireTestRawExchange(host: "127.0.0.1", port: firstPort,
                                         request: MCPTestWire.mcpRequest(method: "server/discover"))
            XCTFail("the rebound-away port must not serve")
        } catch {
            XCTAssertNotEqual(error as? MCPTestClientError, .timeout)
        }
        let served = try await mcpWireTestRawExchange(host: "127.0.0.1", port: secondPort,
                                              request: MCPTestWire.mcpRequest(method: "server/discover"))
        XCTAssertEqual(served.status, 200)
    }

    func testStopDuringDispatchClosesTheConnectionAndDropsTheLateResult() async throws {
        let port = try mcpWireTestFreePort()
        let transport = MCPTransport()
        defer { transport.stop() }
        let log = MCPTestStatusLog()
        let listening = expectStatus("listening", on: log)
        let entered = expectation(description: "dispatch entered")
        let finished = expectation(description: "dispatch finished")
        let gate = MCPTestGate {
            entered.fulfill()
        }
        start(transport, port: port, log: log) { _, _ in
            await gate.wait()
            finished.fulfill()
            return ["content": [["type": "text", "text": "late"] as MCPObject]]
        }
        await fulfillment(of: [listening], timeout: 5)

        let raw = MCPTestWire.mcpRequest(
            method: "tools/call", id: 1,
            params: MCPTestWire.params(["name": "account.refresh", "arguments": MCPObject()]),
            nameHeader: "account.refresh")
        let client = Task {
            try await mcpWireTestRawExchange(host: "127.0.0.1", port: port, request: raw)
        }
        await fulfillment(of: [entered], timeout: 5)

        let off = expectStatus("off", on: log)
        transport.stop()
        await fulfillment(of: [off], timeout: 5)
        gate.release()
        await fulfillment(of: [finished], timeout: 5)

        do {
            let response = try await client.value
            XCTFail("stop must close the pending connection, got \(response.status)")
        } catch {
            XCTAssertEqual(error as? MCPTestClientError, .closedWithoutResponse)
        }
        try? await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(log.values, ["listening", "off"])
    }
}

@MainActor
final class MCPTestGate {
    private var continuation: CheckedContinuation<Void, Never>?
    private let onEnter: () -> Void

    init(onEnter: @escaping () -> Void) {
        self.onEnter = onEnter
    }

    func wait() async {
        onEnter()
        await withCheckedContinuation { continuation in
            self.continuation = continuation
        }
    }

    func release() {
        continuation?.resume()
        continuation = nil
    }
}
