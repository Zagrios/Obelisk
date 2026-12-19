import Foundation
import XCTest
@testable import Obelisk

@MainActor
final class MCPSurfaceTests: XCTestCase {
    func testEncodedIdentityDoesNotBecomeAnotherPathOrQuery() throws {
        let ids = ["steam", "player/1", "100", "a?b%&c"]
        let uri = MCPTarget.uri(.installation, ids)
        let target = try MCPTarget(uri + "?query=new%20game&page=3")
        XCTAssertEqual(target.ids, ids)
        XCTAssertEqual(target.uri, uri)
        XCTAssertEqual(target.query["query"], "new game")
        for bad in ["obelisk://stores//accounts/a", "obelisk://stores/steam/accounts/", "obelisk://stores/%",
                    "obelisk://settings?host=a&host=b", "obelisk://settings#other", "obelisk://stores/steam/games/1"] {
            XCTAssertThrowsError(try MCPTarget(bad))
        }
    }

    func testAllResourceIdentitiesRoundTripWithQueryCharacters() throws {
        for area in MCPArea.allCases {
            let ids = area.rawValue.split(separator: "/").filter { $0.first == "{" }.map {
                $0 == "{store}" ? "steam" : "\($0)-A/2?#%&中文"
            }
            let target = try MCPTarget(MCPTarget.uri(area, ids) + "?query=other%2Fgame&page=2")
            XCTAssertEqual(target.area, area)
            XCTAssertEqual(target.ids, ids)
            XCTAssertEqual(target.query["query"], "other/game")
        }
    }

    func testWorkshopRequiresSteamAndKeepsThePublishedFileInScope() throws {
        let ids = ["steam", "100", "1206560", "99"]
        let address = MCPTarget.uri(.workshopContent, ids)
        XCTAssertEqual(try MCPTarget(address).ids, ids)
        for store in ["epic", "gog", "xbox"] {
            let other = address.replacingOccurrences(of: "/steam/", with: "/" + store + "/")
            XCTAssertThrowsError(try MCPTarget(other))
        }
    }

    func testConfigurationBoundariesAndIPv6Endpoint() {
        var config = MCPConfiguration(enabled: true, host: "::1", port: 65535, requireToken: false)
        XCTAssertEqual(config.endpoint, "http://[::1]:65535/mcp")
        XCTAssertTrue(config.valid(token: ""))
        config.requireToken = true
        XCTAssertFalse(config.valid(token: ""))
        for number in [0, 65536, -1] {
            config.port = number
            XCTAssertFalse(config.valid(token: "test"))
        }
        config.port = 1
        XCTAssertTrue(config.valid(token: "test"))
        config.host = ""
        XCTAssertFalse(config.valid(token: "test"))
    }

    func testCallsUseTheSamePreferencesAsTheWindowAndResolveTheAddressAgain() async throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let suite = "ObeliskTests.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let model = AppModel(directory: root, defaults: defaults)
        let settings: MCPObject = ["uri": "obelisk://settings", "action": "configure", "arguments": ["appearance": "dark"]]
        _ = try await model.mcpDispatch("tools/call", ["name": "perform", "arguments": settings])
        XCTAssertEqual(model.appearance, .dark)
        model.appearance = .light
        for invalid: MCPObject in [["appearance": "unknown"], ["updatesGamesAutomatically": 1], ["ratingPrompts": "false"]] {
            var request = settings
            request["arguments"] = invalid
            do {
                _ = try await model.mcpDispatch("tools/call", ["name": "perform", "arguments": request])
                XCTFail("Invalid preferences must fail before changing the model")
            } catch MCPFailure.invalid { }
        }
        let read = try await model.mcpDispatch("resources/read", ["uri": "obelisk://settings"])
        let text = try XCTUnwrap((read["contents"] as? [MCPObject])?.first?["text"] as? String)
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? MCPObject)
        XCTAssertEqual((json["data"] as? MCPObject)?["appearance"] as? String, "light")
        let listener = try await model.mcpNode(MCPTarget("obelisk://settings/mcp"))
        XCTAssertNil(listener.data["token"])
        XCTAssertNil(listener.data["bearer"])
        XCTAssertThrowsError(try model.mcpAccount(MCPTarget("obelisk://stores/steam/accounts/absent")))
        do {
            _ = try await model.mcpDispatch("tools/call", ["name": "perform", "arguments": ["uri": "obelisk://", "action": "configure"]])
            XCTFail("An action on a different resource must not be accepted")
        } catch MCPFailure.unavailable { }
    }
}
