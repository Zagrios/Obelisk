import CoreFoundation
import Foundation

/// JSON value helpers shared by the game subtree's MCP resources and actions.
/// MCP objects stay on the main actor and never hold Swift optionals.
@MainActor
enum MCPJSON {
    static func size(_ value: UInt64) -> Any { Int64(clamping: value) }
    static func epoch(_ value: UInt64) -> Any { Int64(clamping: value) }
    static func epoch(_ date: Date) -> Any { Int64(date.timeIntervalSince1970.rounded()) }

    static func set(_ key: String, _ value: Any?, in data: inout MCPObject) {
        if let value { data[key] = value }
    }

    static func strings(_ values: [String]) -> [String] { values }
}

/// Reads and validates the named arguments of an MCP action.
@MainActor
struct MCPArguments {
    let values: MCPObject

    init(_ values: MCPObject = [:]) { self.values = values }

    func contains(_ key: String) -> Bool { values.keys.contains(key) }

    func isNull(_ key: String) -> Bool { values[key] is NSNull }

    func has(_ key: String) -> Bool {
        guard let value = values[key] else { return false }
        return !(value is NSNull)
    }

    private static func isBoolean(_ value: Any) -> Bool {
        if type(of: value) == Bool.self { return true }
        guard let number = value as? NSNumber else { return false }
        return CFGetTypeID(number) == CFBooleanGetTypeID()
    }

    private static func integer(from value: Any, _ key: String) throws -> Int {
        if isBoolean(value) || value is String || value is [Any] || value is [String: Any] {
            throw MCPFailure.invalid("\(key) must be an integer")
        }
        if let number = value as? NSNumber {
            let double = number.doubleValue
            guard double.isFinite, double.rounded() == double,
                  double >= Double(Int.min), double <= Double(Int.max) else {
                throw MCPFailure.invalid("\(key) must be an integer")
            }
            return Int(double)
        }
        if let integer = value as? Int { return integer }
        if let integer = value as? Int64 { return Int(clamping: integer) }
        throw MCPFailure.invalid("\(key) must be an integer")
    }

    func string(_ key: String) throws -> String? {
        guard has(key), let raw = values[key] else { return nil }
        guard let string = raw as? String else { throw MCPFailure.invalid("\(key) must be a string") }
        return string
    }

    func requiredString(_ key: String) throws -> String {
        guard let value = try string(key), !value.isEmpty else {
            throw MCPFailure.invalid("\(key) is required")
        }
        return value
    }

    func int(_ key: String) throws -> Int? {
        guard has(key), let raw = values[key] else { return nil }
        return try Self.integer(from: raw, key)
    }

    func requiredInt(_ key: String) throws -> Int {
        guard let value = try int(key) else { throw MCPFailure.invalid("\(key) is required") }
        return value
    }

    func bool(_ key: String) throws -> Bool? {
        guard contains(key) else { return nil }
        guard let raw = values[key], !(raw is NSNull) else {
            throw MCPFailure.invalid("\(key) must be a boolean")
        }
        guard Self.isBoolean(raw), let value = raw as? Bool else {
            throw MCPFailure.invalid("\(key) must be a boolean")
        }
        return value
    }

    /// A boolean that may explicitly be `null`, as an optional override.
    func nullableBool(_ key: String) throws -> Bool?? {
        guard contains(key) else { return nil }
        if isNull(key) { return .some(nil) }
        return .some(try bool(key))
    }

    func object(_ key: String) throws -> MCPObject? {
        guard has(key), let raw = values[key] else { return nil }
        guard let object = raw as? MCPObject else { throw MCPFailure.invalid("\(key) must be an object") }
        return object
    }

    func stringArray(_ key: String) throws -> [String]? {
        guard has(key), let raw = values[key] else { return nil }
        guard let array = raw as? [Any] else { throw MCPFailure.invalid("\(key) must be an array of strings") }
        return try array.map { item in
            guard let string = item as? String else { throw MCPFailure.invalid("\(key) must be an array of strings") }
            return string
        }
    }

    func rejectUnknown(_ allowed: Set<String>) throws {
        for key in values.keys where !allowed.contains(key) {
            throw MCPFailure.invalid("Unknown argument \(key)")
        }
    }
}

@MainActor
enum MCPSchema {
    static let string: MCPObject = ["type": "string"]
    static let boolean: MCPObject = ["type": "boolean"]
    static let integer: MCPObject = ["type": "integer"]

    static func enumeration(_ values: [String]) -> MCPObject {
        ["type": "string", "enum": values]
    }

    static func nullable(_ schema: MCPObject) -> MCPObject {
        var copy = schema
        if let type = schema["type"] as? String {
            copy["type"] = [type, "null"]
        }
        return copy
    }

    static let platform = MCPSchema.enumeration(["mac", "windows"])

    static let version: MCPObject = {
        let buildProperties: MCPObject = ["id": MCPSchema.string, "name": MCPSchema.string]
        let build: MCPObject = [
            "type": "object",
            "properties": buildProperties,
            "required": ["id"],
        ]
        let properties: MCPObject = ["branch": MCPSchema.string, "build": build]
        return [
            "type": "object",
            "description": "A storefront version: current when neither branch nor build is given.",
            "properties": properties,
        ]
    }()
}

/// Parses a list resource's query parameters: filtering and pagination never
/// change the target identity.
@MainActor
struct MCPListQuery {
    let text: String?
    let page: Int
    let pageSize: Int?

    init(_ query: [String: String], allowed: Set<String> = []) throws {
        let known = allowed.union(["query", "page", "pageSize"])
        for key in query.keys where !known.contains(key) {
            throw MCPFailure.invalid("Unknown query parameter \(key)")
        }
        if let raw = query["query"] {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            text = trimmed.isEmpty ? nil : trimmed
        } else {
            text = nil
        }
        if let raw = query["page"] {
            guard let value = Int(raw), value >= 1 else {
                throw MCPFailure.invalid("page must be a positive integer")
            }
            page = value
        } else {
            page = 1
        }
        if let raw = query["pageSize"] {
            guard let value = Int(raw), value >= 1 else {
                throw MCPFailure.invalid("pageSize must be a positive integer")
            }
            pageSize = value
        } else {
            pageSize = nil
        }
        if page > 1, pageSize == nil {
            throw MCPFailure.invalid("pageSize is required when page is greater than 1")
        }
    }

    func matches(_ value: String) -> Bool {
        guard let text else { return true }
        return value.range(of: text, options: .caseInsensitive) != nil
    }

    func slice<T>(_ items: [T]) -> [T] {
        guard let pageSize else { return items }
        let start = (page - 1).multipliedReportingOverflow(by: pageSize)
        guard !start.overflow, start.partialValue < items.count else { return [] }
        let end = min(items.count, start.partialValue + pageSize)
        return Array(items[start.partialValue..<end])
    }

    func metadata(total: Int) -> MCPObject {
        var data: MCPObject = ["total": total]
        if let pageSize {
            data["page"] = page
            data["pageSize"] = pageSize
        }
        return data
    }
}

@MainActor
enum MCPGameConvert {
    static func platformName(_ platform: GamePlatform) -> String {
        platform == .mac ? "mac" : "windows"
    }

    static func platform(named raw: String) -> GamePlatform? {
        switch raw {
        case "mac": .mac
        case "windows": .windows
        default: nil
        }
    }

    static func platforms(macos: Bool, windows: Bool) -> [String] {
        [macos ? "mac" : nil, windows ? "windows" : nil].compactMap { $0 }
    }

    static func platform(_ value: Any?, key: String = "platform") throws -> GamePlatform {
        guard let string = value as? String else { throw MCPFailure.invalid("\(key) must be \"mac\" or \"windows\"") }
        switch string {
        case "mac": return .mac
        case "windows": return .windows
        default: throw MCPFailure.invalid("\(key) must be \"mac\" or \"windows\"")
        }
    }

    static func ratedPlatform(_ value: Any?, key: String = "platform") throws -> String {
        guard let string = value as? String else { throw MCPFailure.invalid("\(key) must be \"macos\" or \"windows\"") }
        switch string {
        case "mac", "macos": return "macos"
        case "windows": return "windows"
        default: throw MCPFailure.invalid("\(key) must be \"macos\" or \"windows\"")
        }
    }

    static func engineName(_ engine: LaunchEngine) -> String {
        switch engine {
        case .rosetta: "rosetta"
        case .linux: "linux"
        case .arm64: "arm64"
        }
    }

    static func engine(_ value: Any?) throws -> LaunchEngine {
        guard let string = value as? String else { throw MCPFailure.invalid("engine must be a string") }
        switch string {
        case "rosetta": return .rosetta
        case "linux": return .linux
        case "arm64": return .arm64
        default: throw MCPFailure.invalid("Unknown engine \(string)")
        }
    }

    static func graphicsName(_ graphics: LaunchGraphics) -> String {
        graphics == .dxmt ? "dxmt" : "d3dMetal"
    }

    static func graphics(_ value: Any?) throws -> LaunchGraphics {
        guard let string = value as? String else { throw MCPFailure.invalid("graphics must be a string") }
        switch string {
        case "d3dMetal", "d3dmetal": return .d3dMetal
        case "dxmt": return .dxmt
        default: throw MCPFailure.invalid("Unknown graphics backend \(string)")
        }
    }

    static func translatorName(_ translator: LaunchTranslator) -> String {
        translator == .rosetta ? "rosetta" : "fex"
    }

    static func graphicsOptionName(_ option: LaunchGraphicsOption) -> String {
        switch option {
        case .rayTracing: "rayTracing"
        case .metalFxSpatial: "metalFxSpatial"
        case .lowLatency: "lowLatency"
        case .frameCap: "frameCap"
        }
    }

    static func transferState(_ state: TransferState) -> String {
        switch state {
        case .preparing: "preparing"
        case .verifying: "verifying"
        case .downloading: "downloading"
        case .moving: "moving"
        case .complete: "complete"
        case .cancelled: "cancelled"
        case .failed: "failed"
        }
    }

    static func cloudSavedState(_ state: CloudSavedState) -> String {
        switch state {
        case .recoveryNeeded: "recoveryNeeded"
        case .uploadUncertain: "uploadUncertain"
        case .conflict: "conflict"
        case .pending: "pending"
        case .unavailable: "unavailable"
        case .noCloud: "noCloud"
        case .localChanges: "localChanges"
        case .lastFailed: "lastFailed"
        case .synced: "synced"
        case .neverSynced: "neverSynced"
        }
    }

    static func cloudPhase(_ phase: CloudPhase) -> String {
        switch phase {
        case .idle: "idle"
        case .checking: "checking"
        case .ready: "ready"
        case .syncing: "syncing"
        case .synced: "synced"
        case .conflict: "conflict"
        case .pending: "pending"
        case .disabled: "disabled"
        case .unsupported: "unsupported"
        case .failed: "failed"
        }
    }

    static func cloudQuestionKind(_ kind: CloudQuestionKind) -> String {
        kind == .conflict ? "conflict" : "failed"
    }

    static func cloudSyncKind(_ kind: CloudSyncKind) -> String {
        switch kind {
        case .launch: "launch"
        case .exit: "exit"
        case .maintenance: "maintenance"
        }
    }

    static func cloudChoice(_ choice: CloudChoice) -> String {
        switch choice {
        case .retry: "retry"
        case .cancel: "cancel"
        case .launchAnyway: "launchAnyway"
        case .local: "local"
        case .cloud: "cloud"
        }
    }

    static func cloudChoice(_ value: Any?) throws -> CloudChoice {
        guard let string = value as? String else { throw MCPFailure.invalid("choice must be a string") }
        switch string {
        case "retry": return .retry
        case "cancel": return .cancel
        case "launchAnyway": return .launchAnyway
        case "local": return .local
        case "cloud": return .cloud
        default: throw MCPFailure.invalid("Unknown Cloud choice \(string)")
        }
    }

    static func gamePhase(_ phase: GamePhase) -> String {
        switch phase {
        case .preparing: "preparing"
        case .running: "running"
        case .finalizing: "finalizing"
        case .finished: "finished"
        case .failed: "failed"
        }
    }

    static func steamHostState(_ host: SteamHostState) -> String {
        switch host {
        case .online: "online"
        case .disconnected: "disconnected"
        case .lost: "lost"
        case .stopped: "stopped"
        }
    }

    static func runtimeComponent(_ component: RuntimeComponent) -> String {
        component == .voile ? "voile" : "steamComponents"
    }

    static func opening<ID: Hashable>(_ opening: InstallationOpening<ID>, raw: (ID) -> String) -> MCPObject {
        switch opening {
        case .closed:
            return ["available": false, "except": [String]()]
        case let .open(except):
            return ["available": true, "except": except.map(raw)]
        }
    }

    // MARK: Versions

    static func version(_ version: GameVersion) -> MCPObject {
        var data: MCPObject = [
            "current": version.isCurrent,
            "pinned": version.isPinned,
            "title": version.title,
        ]
        if let branch = version.branch { data["branch"] = branch }
        if let build = version.build {
            data["build"] = ["id": build.id, "name": build.name] as MCPObject
        }
        return data
    }

    static func version(_ value: Any?) throws -> GameVersion {
        guard let value, !(value is NSNull) else { return GameVersion() }
        guard let object = value as? MCPObject else {
            throw MCPFailure.invalid("version must be an object")
        }
        let args = MCPArguments(object)
        try args.rejectUnknown(["branch", "build", "current", "pinned", "title"])
        let branch = try args.string("branch")
        var build: GamePastBuild?
        if args.contains("build"), !args.isNull("build") {
            guard let rawBuild = object["build"] else { throw MCPFailure.invalid("build is invalid") }
            if let id = rawBuild as? String {
                guard !id.isEmpty else { throw MCPFailure.invalid("build id must not be empty") }
                build = GamePastBuild(id: id, name: "")
            } else if let buildObject = rawBuild as? MCPObject {
                let buildArgs = MCPArguments(buildObject)
                try buildArgs.rejectUnknown(["id", "name"])
                let id = try buildArgs.requiredString("id")
                let name = try buildArgs.string("name") ?? ""
                build = GamePastBuild(id: id, name: name)
            } else {
                throw MCPFailure.invalid("build must be an object with an id or a build id string")
            }
        }
        if let branch, branch.isEmpty { throw MCPFailure.invalid("branch must not be empty") }
        if branch != nil, build != nil {
            throw MCPFailure.invalid("version takes a branch or a past build, not both")
        }
        return GameVersion(branch: branch, build: build)
    }

    static func offeredVersion(_ offered: OfferedVersion, platform: GamePlatform, receipts: [String]) -> MCPObject {
        var data: MCPObject = [
            "platform": platformName(platform),
            "version": version(offered.version),
            "buildName": offered.buildName,
            "installed": !receipts.isEmpty,
            "receipts": receipts,
        ]
        if let description = offered.description { data["description"] = description }
        if let buildId = offered.buildId { data["buildId"] = buildId }
        if let updatedAt = offered.updatedAt { data["updatedAt"] = MCPJSON.epoch(updatedAt) }
        if let sizeBytes = offered.sizeBytes { data["sizeBytes"] = MCPJSON.size(sizeBytes) }
        return data
    }

    static func ratingOptions(_ options: RatingOptions?) -> MCPObject? {
        guard let options else { return nil }
        var data: MCPObject = [
            "engine": options.engine,
            "graphics": options.graphics,
            "rayTracing": options.rayTracing,
            "compatibility": options.compatibility,
            "renderPercent": Int(options.renderPercent),
            "metalfxSpatial": options.metalfxSpatial,
            "lowLatency": options.lowLatency,
            "emulateModes": options.emulateModes,
            "scrollPercent": Int(options.scrollPercent),
            "performanceHud": options.performanceHud,
            "gameMode": options.gameMode,
        ]
        if let frameCap = options.frameCap { data["frameCap"] = Int(frameCap) }
        if let profile = options.profileArguments { data["profileArguments"] = profile }
        if let custom = options.customArguments { data["customArguments"] = custom }
        return data
    }

    static func configuration(_ configuration: RatingConfiguration) -> MCPObject {
        var data: MCPObject = [
            "chip": configuration.chip,
            "macosVersion": configuration.macosVersion,
            "obeliskVersion": configuration.obeliskVersion,
        ]
        if let options = ratingOptions(configuration.launchOptions) { data["launchOptions"] = options }
        if let voile = configuration.voileVersion { data["voileVersion"] = voile }
        return data
    }

    static func score(_ score: CompatibilityScore) -> MCPObject {
        [
            "store": score.game.store,
            "id": score.game.id,
            "platform": score.game.platform,
            "slug": score.slug,
            "rating": score.rating,
            "count": score.count,
            "page": score.page.absoluteString,
        ]
    }
}
