import Foundation

typealias MCPObject = [String: Any]

enum MCPFailure: LocalizedError {
    case notFound(String), invalid(String), unavailable(String)

    var errorDescription: String? {
        switch self {
        case .notFound(let message), .invalid(let message), .unavailable(let message): message
        }
    }
}

@MainActor
struct MCPAction {
    let name: String
    let description: String
    let properties: MCPObject
    let required: [String]
    let run: @MainActor (MCPObject) async throws -> MCPObject

    init(_ name: String, _ description: String, properties: MCPObject = [:], required: [String] = [],
         run: @escaping @MainActor (MCPObject) async throws -> MCPObject) {
        self.name = name
        self.description = description
        self.properties = properties
        self.required = required
        self.run = run
    }

    var descriptor: MCPObject {
        ["name": name, "description": description,
         "inputSchema": ["type": "object", "properties": properties, "required": required,
                         "additionalProperties": false] as MCPObject]
    }

    func perform(_ arguments: MCPObject) async throws -> MCPObject {
        guard required.allSatisfy({ arguments[$0] != nil }),
              arguments.keys.allSatisfy({ properties[$0] != nil }) else {
            throw MCPFailure.invalid("Check the action's required and allowed arguments")
        }
        for (key, value) in arguments {
            guard let schema = properties[key] as? MCPObject else { continue }
            let valid: Bool
            switch schema["type"] as? String {
            case "string":
                valid = (value as? String).map { (schema["enum"] as? [String])?.contains($0) ?? true } ?? false
            case "boolean":
                valid = (value as? NSNumber).map { CFGetTypeID($0) == CFBooleanGetTypeID() } ?? false
            case "integer", "number":
                guard let number = value as? NSNumber, CFGetTypeID(number) != CFBooleanGetTypeID() else {
                    throw MCPFailure.invalid("Expected a number for \(key)")
                }
                let input = number.doubleValue
                valid = ((schema["type"] as? String) != "integer" || input.rounded() == input) &&
                    input >= ((schema["minimum"] as? NSNumber)?.doubleValue ?? -.infinity) &&
                    input <= ((schema["maximum"] as? NSNumber)?.doubleValue ?? .infinity)
            case "object": valid = value is MCPObject
            case "array": valid = value is [Any]
            default: valid = true
            }
            guard valid else { throw MCPFailure.invalid("Invalid argument: \(key)") }
        }
        return try await run(arguments)
    }
}

@MainActor
struct MCPNode {
    var data: MCPObject
    var actions: [MCPAction]

    init(_ data: MCPObject = [:], actions: [MCPAction] = []) {
        self.data = data
        self.actions = actions
    }
}

/// Resolve the supplied identity on every call. Nothing in this catalog retains a
/// selected tab, an installation snapshot, or a permission from an earlier read.
@MainActor
extension AppModel {
    func mcpAccounts(_ store: String) throws -> [any StorefrontAccount] {
        guard let section = LibrarySection.storefronts.first(where: { $0.rawValue == store }),
              let accounts = accounts(of: section) else { throw MCPFailure.notFound("Unknown storefront") }
        return accounts.accounts
    }

    func mcpIDs(_ account: any StorefrontAccount) -> [String] {
        [account.slot.section.rawValue, account.accountID ?? "slot:" + account.slot.id]
    }

    func mcpAccount(_ target: MCPTarget) throws -> any StorefrontAccount {
        guard target.ids.count >= 2,
              let account = try mcpAccounts(target.ids[0]).first(where: { mcpIDs($0)[1] == target.ids[1] }) else {
            throw MCPFailure.notFound("This account is no longer available")
        }
        return account
    }

    private static let roots: [MCPArea] = [.stores, .programs, .transfers, .sessions, .storage, .runtime,
                                          .settingsPage, .updates, .diagnostics, .overlay]

    func mcpNode(_ target: MCPTarget) async throws -> MCPNode {
        switch target.area {
        case .root:
            return MCPNode(["children": Self.roots.map { $0.template }])
        case .stores, .store, .accounts, .account, .friends, .chat:
            return try await mcpStore(target)
        case .library, .game, .builds, .installations, .installation, .launchSettings, .cloud, .save, .compatibility:
            var node = try await mcpGame(target)
            if target.area == .game, target.ids.first == "steam", mcpWorkshopAvailable(target) {
                node.data["workshop"] = target.child(.workshop)
            }
            return node
        case .workshop, .workshopItems, .workshopItem, .workshopSubscriptions, .workshopContent:
            return try await mcpWorkshop(target)
        case .programs, .program, .transfers, .transfer, .sessions, .session, .storage, .runtime,
             .updates, .diagnostics, .overlay:
            return try await mcpRuntime(target)
        case .settingsPage, .mcpSettings:
            return mcpPreferences(target)
        }
    }

    /// Tool discovery is stable; each resource publishes the exact, currently
    /// available actions and their schemas, including those for dynamic IDs.
    private static let tools: [MCPObject] = [
        ["name": "inspect", "description": "Read an Obelisk URI, including its actions and their input schemas. Start at obelisk://.",
         "inputSchema": ["type": "object", "properties": ["uri": ["type": "string"]],
                         "required": ["uri"], "additionalProperties": false] as MCPObject],
        ["name": "perform", "description": "Run an action returned by inspect on that same URI, with the arguments its schema describes.",
         "inputSchema": ["type": "object", "properties": ["uri": ["type": "string"], "action": ["type": "string"],
                                                           "arguments": ["type": "object"]],
                         "required": ["uri", "action"], "additionalProperties": false] as MCPObject]
    ]

    func mcpDispatch(_ method: String, _ params: MCPObject) async throws -> MCPObject {
        switch method {
        case "resources/list":
            return ["resources": ([MCPArea.root] + Self.roots + [.mcpSettings]).map {
                ["uri": $0.template, "name": $0 == .root ? "Obelisk" : $0.rawValue, "mimeType": "application/json"]
            }]
        case "resources/templates/list":
            return ["resourceTemplates": MCPArea.allCases.filter { $0.rawValue.contains("{") }.map {
                ["uriTemplate": $0.template, "name": $0.rawValue, "mimeType": "application/json"]
            }]
        case "resources/read":
            guard let uri = params["uri"] as? String else { throw MCPFailure.invalid("Expected uri") }
            let value = try await mcpInspect(uri)
            return ["contents": [["uri": uri, "mimeType": "application/json", "text": try Self.mcpJSON(value)]]]
        case "tools/list":
            return ["tools": Self.tools]
        case "tools/call":
            guard let name = params["name"] as? String, let args = params["arguments"] as? MCPObject,
                  let address = args["uri"] as? String else { throw MCPFailure.invalid("Expected tool name and URI") }
            let value: MCPObject
            switch name {
            case "inspect":
                guard args.count == 1 else { throw MCPFailure.invalid("Expected only uri") }
                value = try await mcpInspect(address)
            case "perform":
                guard args.keys.allSatisfy({ ["uri", "action", "arguments"].contains($0) }) else {
                    throw MCPFailure.invalid("Unexpected tool argument")
                }
                guard let verb = args["action"] as? String,
                      let inputs = (args["arguments"] ?? MCPObject()) as? MCPObject else {
                    throw MCPFailure.invalid("Expected action and argument object")
                }
                let target = try MCPTarget(address)
                let original = target.area.rawValue.hasPrefix("stores/{store}/accounts/{account}")
                    ? try mcpAccount(target) : nil
                let node = try await mcpNode(target)
                if let original, try mcpAccount(target) !== original {
                    throw MCPFailure.unavailable("The account changed while resolving the action")
                }
                guard let action = node.actions.first(where: { $0.name == verb }) else {
                    throw MCPFailure.unavailable("Action is not available on this resource")
                }
                value = try await action.perform(inputs)
            default:
                throw MCPFailure.invalid("Unknown tool")
            }
            return ["content": [["type": "text", "text": try Self.mcpJSON(value)]], "structuredContent": value]
        default:
            throw MCPFailure.notFound("Unknown method")
        }
    }

    private func mcpInspect(_ address: String) async throws -> MCPObject {
        let target = try MCPTarget(address)
        let node = try await mcpNode(target)
        return ["uri": target.uri, "data": node.data, "actions": node.actions.map(\.descriptor)]
    }

    private static func mcpJSON(_ object: MCPObject) throws -> String {
        guard JSONSerialization.isValidJSONObject(object) else {
            throw MCPFailure.unavailable("This resource could not be encoded")
        }
        return String(decoding: try JSONSerialization.data(withJSONObject: object, options: [.withoutEscapingSlashes]), as: UTF8.self)
    }
}
