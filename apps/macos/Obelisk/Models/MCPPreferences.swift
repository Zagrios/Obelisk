import Foundation
import Observation

enum MCPStatus: String {
    case off, invalid, bindFailed, listening

    var title: String {
        switch self {
        case .off: L10n.string("ui.settings.mcp.off")
        case .invalid: L10n.string("ui.settings.mcp.invalid")
        case .bindFailed: L10n.string("ui.settings.mcp.bind_failed")
        case .listening: L10n.string("ui.settings.mcp.listening")
        }
    }
}

struct MCPConfiguration: Codable, Equatable {
    var enabled = false
    var host = "127.0.0.1"
    var port = 8765
    var requireToken = true

    var endpoint: String {
        let address = host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host
        return "http://\(address):\(port)/mcp"
    }

    func valid(token: String) -> Bool {
        !host.isEmpty && (1...65535).contains(port) && (!requireToken || !token.isEmpty)
    }
}

@MainActor @Observable
final class MCPPreferences {
    private static let key = "obelisk.mcp"
    private let defaults: UserDefaults
    private let keychain = KeychainStore<String>(service: AppIdentity.keychainService + ".mcp", account: "bearer", label: "MCP")
    private let transport = MCPTransport()
    private(set) var configuration: MCPConfiguration
    private(set) var status: MCPStatus = .off
    private(set) var keychainFailed = false
    private(set) var applying = false
    @ObservationIgnored private var revision = UUID()

    init(defaults: UserDefaults) {
        self.defaults = defaults
        configuration = defaults.data(forKey: Self.key).flatMap {
            try? JSONDecoder().decode(MCPConfiguration.self, from: $0)
        } ?? MCPConfiguration()
    }

    /// An empty replacement clears the saved token. Nil keeps it, including on startup.
    func apply(_ next: MCPConfiguration, token replacement: String? = nil, to model: AppModel) async {
        let change = UUID()
        revision = change
        transport.stop()
        status = .off
        keychainFailed = false
        applying = true
        defer { if revision == change { applying = false } }
        configuration = next
        do {
            defaults.set(try JSONEncoder().encode(next), forKey: Self.key)
            var token = ""
            if let replacement {
                if replacement.isEmpty { try await keychain.remove() }
                else { try await keychain.save(replacement) }
                token = replacement
            } else if next.enabled && next.requireToken {
                token = try await keychain.load() ?? ""
            }
            guard change == revision, next.enabled else { return }
            guard next.valid(token: token) else { status = .invalid; return }
            transport.start(host: next.host, port: next.port, bearer: next.requireToken ? token : nil,
                            status: { [weak self] value in
                guard let self, self.revision == change else { return }
                self.status = value
            }, dispatch: { [weak self, weak model] method, params in
                guard let model, self?.revision == change else { throw MCPFailure.unavailable("Listener stopped") }
                return try await model.mcpDispatch(method, params)
            })
        } catch {
            guard change == revision else { return }
            keychainFailed = true
            status = next.enabled ? .invalid : .off
        }
    }
}

@MainActor
extension AppModel {
    func mcpPreferences(_ target: MCPTarget) -> MCPNode {
        if target.area == .mcpSettings {
            let settings = mcp.configuration
            let data: MCPObject = ["enabled": settings.enabled, "host": settings.host, "port": settings.port,
                                   "requireToken": settings.requireToken, "status": mcp.status.rawValue]
            let configure = MCPAction("configure", "Change the listener. A rebind or stop disconnects current clients.",
                properties: ["enabled": ["type": "boolean"], "host": ["type": "string"],
                             "port": ["type": "integer", "minimum": 1, "maximum": 65535] as MCPObject,
                             "requireToken": ["type": "boolean"], "token": ["type": "string"]]) { [self] args in
                var update = mcp.configuration
                if let enabled = args["enabled"] as? Bool { update.enabled = enabled }
                if let address = args["host"] as? String { update.host = address }
                if let port = args["port"] as? Int { update.port = port }
                if let required = args["requireToken"] as? Bool { update.requireToken = required }
                await mcp.apply(update, token: args["token"] as? String, to: self)
                return ["status": mcp.status.rawValue]
            }
            return MCPNode(data, actions: [configure])
        }
        let languages = AppLanguage.choices.map(\.id)
        let appearances = AppAppearance.allCases.map(\.rawValue)
        let data: MCPObject = ["appearance": appearance.rawValue, "language": language.id,
                               "languageNeedsRestart": languageNeedsRestart, "languages": languages,
                               "ratingPrompts": ratings.promptsEnabled,
                               "updatesGamesAutomatically": updatesGamesAutomatically,
                               "mcp": target.child(.mcpSettings)]
        let change = MCPAction("configure", "Change Obelisk appearance, language or automatic game updates.",
            properties: ["appearance": ["type": "string", "enum": appearances] as MCPObject,
                         "language": ["type": "string", "enum": languages] as MCPObject,
                         "ratingPrompts": ["type": "boolean"],
                         "updatesGamesAutomatically": ["type": "boolean"]]) { [self] args in
            if let style = args["appearance"] as? String, let selection = AppAppearance(rawValue: style) {
                appearance = selection
            }
            if let code = args["language"] as? String, let choice = AppLanguage.choices.first(where: { $0.id == code }) {
                language = choice
            }
            if let enabled = args["ratingPrompts"] as? Bool { ratings.promptsEnabled = enabled }
            if let enabled = args["updatesGamesAutomatically"] as? Bool { updatesGamesAutomatically = enabled }
            return ["appearance": appearance.rawValue, "language": language.id,
                    "ratingPrompts": ratings.promptsEnabled,
                    "languageNeedsRestart": languageNeedsRestart, "updatesGamesAutomatically": updatesGamesAutomatically]
        }
        return MCPNode(data, actions: [change])
    }
}
