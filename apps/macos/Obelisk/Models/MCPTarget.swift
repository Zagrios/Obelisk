import Foundation

/// The case fixes the order and roles of the decoded path components. Query parameters
/// describe a view of an object; they never participate in account or receipt lookup.
enum MCPArea: String, CaseIterable, Sendable {
    case root = ""
    case stores = "stores"
    case store = "stores/{store}"
    case accounts = "stores/{store}/accounts"
    case account = "stores/{store}/accounts/{account}"
    case library = "stores/{store}/accounts/{account}/games"
    case game = "stores/{store}/accounts/{account}/games/{game}"
    case builds = "stores/{store}/accounts/{account}/games/{game}/builds"
    case installations = "stores/{store}/accounts/{account}/games/{game}/installations"
    case installation = "stores/{store}/accounts/{account}/games/{game}/installations/{receipt}"
    case launchSettings = "stores/{store}/accounts/{account}/games/{game}/installations/{receipt}/settings"
    case cloud = "stores/{store}/accounts/{account}/games/{game}/cloud"
    case save = "stores/{store}/accounts/{account}/games/{game}/cloud/{version}"
    case friends = "stores/{store}/accounts/{account}/friends"
    case chat = "stores/{store}/accounts/{account}/friends/{friend}/chat"
    case programs = "programs"
    case program = "programs/{program}"
    case transfers = "downloads"
    case transfer = "downloads/{transfer}"
    case sessions = "sessions"
    case session = "sessions/{session}"
    case storage = "storage"
    case runtime = "runtime"
    case settingsPage = "settings"
    case mcpSettings = "settings/mcp"
    case updates = "updates"
    case diagnostics = "diagnostics"
    case overlay = "overlay"
    case compatibility = "stores/{store}/accounts/{account}/games/{game}/compatibility"
    case workshop = "stores/{store}/accounts/{account}/games/{game}/workshop"
    case workshopItems = "stores/{store}/accounts/{account}/games/{game}/workshop/items"
    case workshopItem = "stores/{store}/accounts/{account}/games/{game}/workshop/items/{publishedFileId}"
    case workshopSubscriptions = "stores/{store}/accounts/{account}/games/{game}/workshop/subscriptions"
    case workshopContent = "stores/{store}/accounts/{account}/games/{game}/workshop/items/{publishedFileId}/content"

    var template: String { "obelisk://" + rawValue }

    fileprivate static let patterns = allCases.map { ($0, $0.rawValue.split(separator: "/")) }
}

struct MCPTarget: Sendable {
    let area: MCPArea
    let ids: [String]
    let query: [String: String]
    var uri: String { Self.uri(area, ids) }

    private static let unreserved = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")

    static func uri(_ area: MCPArea, _ ids: [String] = []) -> String {
        var index = 0
        let segments = area.rawValue.split(separator: "/").map { part -> String in
            guard part.first == "{" else { return String(part) }
            defer { index += 1 }
            return ids[index].addingPercentEncoding(withAllowedCharacters: unreserved)!
        }
        return "obelisk://" + segments.joined(separator: "/")
    }

    func child(_ area: MCPArea, _ id: String? = nil) -> String {
        Self.uri(area, id.map { ids + [$0] } ?? ids)
    }

    init(_ address: String) throws {
        let prefix = "obelisk://"
        guard address.hasPrefix(prefix), !address.contains("#") else { throw MCPFailure.invalid("Invalid Obelisk URI") }
        let suffix = address.dropFirst(prefix.count)
        let path = suffix.prefix(while: { $0 != "?" })
        let parts: [Substring] = path.isEmpty ? [] : path.split(separator: "/", omittingEmptySubsequences: false)
        var values = [String: String]()
        for pair in suffix.dropFirst(path.count).dropFirst().split(separator: "&") {
            let field = pair.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
            guard field.count == 2, let key = field[0].removingPercentEncoding, !key.isEmpty,
                  let value = field[1].removingPercentEncoding, values[key] == nil else {
                throw MCPFailure.invalid("Malformed or repeated query parameter")
            }
            values[key] = value
        }
        candidate: for (area, pattern) in MCPArea.patterns where pattern.count == parts.count {
            var keys = [String]()
            for (role, part) in zip(pattern, parts) {
                if role.first == "{" {
                    guard let id = part.removingPercentEncoding, !id.isEmpty, id != ".", id != "..",
                          !id.contains("\0") else { throw MCPFailure.invalid("Invalid path identity") }
                    keys.append(id)
                } else if role != part {
                    continue candidate
                }
            }
            if pattern.contains("workshop"), keys.first != "steam" {
                throw MCPFailure.notFound("Workshop requires a Steam account")
            }
            self.area = area
            ids = keys
            query = values
            return
        }
        throw MCPFailure.notFound("Unknown Obelisk resource")
    }
}
