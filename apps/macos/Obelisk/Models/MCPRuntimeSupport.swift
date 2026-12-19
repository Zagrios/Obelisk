import Foundation
import CoreFoundation

/// Conversions shared by the runtime domains of Obelisk's MCP surface.
/// Everything here runs on the main actor, beside the models it reads.
@MainActor
enum MCPRuntimeSupport {
    static let stringSchema: MCPObject = ["type": "string"]
    static let booleanSchema: MCPObject = ["type": "boolean"]
    static let integerSchema: MCPObject = ["type": "integer"]
    static let stringArraySchema: MCPObject = ["type": "array", "items": ["type": "string"]]

    static func enumSchema(_ values: [String]) -> MCPObject {
        ["type": "string", "enum": values]
    }

    static func put<T>(_ data: inout MCPObject, _ key: String, _ value: T?) {
        if let value { data[key] = value }
    }

    static func string(_ args: MCPObject, _ key: String) throws -> String {
        guard let value = args[key] as? String else {
            throw MCPFailure.invalid("Argument '\(key)' must be a string.")
        }
        return value
    }

    static func optionalString(_ args: MCPObject, _ key: String) throws -> String? {
        guard let raw = args[key], !(raw is NSNull) else { return nil }
        guard let value = raw as? String else {
            throw MCPFailure.invalid("Argument '\(key)' must be a string.")
        }
        return value
    }

    static func bool(_ args: MCPObject, _ key: String) throws -> Bool {
        guard let raw = args[key], let value = optionalBool(raw, key: key) else {
            throw MCPFailure.invalid("Argument '\(key)' must be a boolean.")
        }
        return value
    }

    static func optionalBool(_ args: MCPObject, _ key: String) throws -> Bool? {
        guard let raw = args[key], !(raw is NSNull) else { return nil }
        guard let value = optionalBool(raw, key: key) else {
            throw MCPFailure.invalid("Argument '\(key)' must be a boolean.")
        }
        return value
    }

    private static func optionalBool(_ raw: Any, key: String) -> Bool? {
        if let number = raw as? NSNumber {
            guard CFGetTypeID(number) == CFBooleanGetTypeID() else { return nil }
            return number.boolValue
        }
        guard type(of: raw) == Bool.self, let value = raw as? Bool else { return nil }
        return value
    }

    static func int(_ args: MCPObject, _ key: String) throws -> Int {
        guard let raw = args[key], let value = optionalInt(raw, key: key) else {
            throw MCPFailure.invalid("Argument '\(key)' must be an integer.")
        }
        return value
    }

    static func optionalInt(_ args: MCPObject, _ key: String) throws -> Int? {
        guard let raw = args[key], !(raw is NSNull) else { return nil }
        guard let value = optionalInt(raw, key: key) else {
            throw MCPFailure.invalid("Argument '\(key)' must be an integer.")
        }
        return value
    }

    private static func optionalInt(_ raw: Any, key: String) -> Int? {
        if let number = raw as? NSNumber {
            guard CFGetTypeID(number) != CFBooleanGetTypeID() else { return nil }
            if CFNumberIsFloatType(number) {
                let double = number.doubleValue
                guard double.isFinite, double == double.rounded(),
                      double >= Double(Int.min), double <= Double(Int.max) else { return nil }
                return number.intValue
            }
            let value = number.int64Value
            guard value >= Int64(Int.min), value <= Int64(Int.max) else { return nil }
            return Int(value)
        }
        if type(of: raw) == Int.self, let value = raw as? Int { return value }
        return nil
    }

    static func stringArray(_ args: MCPObject, _ key: String, required: Bool = false) throws -> [String]? {
        guard let raw = args[key], !(raw is NSNull) else {
            if required { throw MCPFailure.invalid("Argument '\(key)' is required.") }
            return nil
        }
        if let strings = raw as? [String] { return strings }
        guard let values = raw as? [Any] else {
            throw MCPFailure.invalid("Argument '\(key)' must be an array of strings.")
        }
        var strings: [String] = []
        for value in values {
            guard let string = value as? String else {
                throw MCPFailure.invalid("Argument '\(key)' must contain only strings.")
            }
            strings.append(string)
        }
        return strings
    }

    static func leafID(_ target: MCPTarget) throws -> String {
        guard target.ids.count == 1, let id = target.ids.first, !id.isEmpty else {
            throw MCPFailure.invalid("Target \(target.uri) needs exactly one identity.")
        }
        return id
    }

    static func rootTarget(_ target: MCPTarget) throws {
        guard target.ids.isEmpty else {
            throw MCPFailure.invalid("Target \(target.uri) takes no identity.")
        }
    }

    static func absolutePath(_ raw: String, argument: String = "path") throws -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed.hasPrefix("/") else {
            throw MCPFailure.invalid("Argument '\(argument)' must be an absolute path.")
        }
        return trimmed
    }

    static func size(_ value: UInt64) -> Int { Int(clamping: value) }

    static func failure(_ error: Error, fallback: String) -> MCPFailure {
        if let failure = error as? MCPFailure { return failure }
        if case let GameSessionError.Failure(reason) = error {
            return .unavailable(L10n.string(reason))
        }
        let message = error.localizedDescription
        return .unavailable(message.isEmpty ? fallback : message)
    }

    // MARK: Enumerations

    static func programKind(_ kind: AddedProgramKind) -> String {
        switch kind {
        case .mac: "mac"
        case .windows: "windows"
        case .installed: "installed"
        case .installer: "installer"
        }
    }

    static func form(_ form: AddedForm) -> MCPObject {
        switch form {
        case .application:
            return ["kind": "application", "installer": false, "role": "program"]
        case .program(let installer):
            return ["kind": "program", "installer": installer, "role": installer ? "installer" : "program"]
        case .package:
            return ["kind": "package", "installer": true, "role": "installer"]
        }
    }

    static func role(_ form: AddedForm) -> AddedRole {
        switch form {
        case .application, .program(installer: false): .program
        case .program(installer: true), .package: .installer
        }
    }

    static func parseRole(_ raw: String) throws -> AddedRole {
        switch raw.lowercased() {
        case "program": .program
        case "installer": .installer
        default: throw MCPFailure.invalid("Argument 'role' must be 'program' or 'installer'.")
        }
    }

    static func parseArtwork(_ raw: String) throws -> AddedArtwork {
        switch raw.lowercased() {
        case "cover": .cover
        case "hero": .hero
        default: throw MCPFailure.invalid("Argument 'artwork' must be 'cover' or 'hero'.")
        }
    }

    static func artworkName(_ artwork: AddedArtwork) -> String {
        switch artwork {
        case .cover: "cover"
        case .hero: "hero"
        }
    }

    static func storefrontName(_ storefront: SessionStorefront) -> String {
        switch storefront {
        case .steam: "steam"
        case .epic: "epic"
        case .gog: "gog"
        case .xbox: "xbox"
        case .added: "added"
        }
    }

    static func parseStorefront(_ raw: String) throws -> SessionStorefront {
        switch raw.lowercased() {
        case "steam": .steam
        case "epic": .epic
        case "gog": .gog
        case "xbox": .xbox
        case "added": .added
        default: throw MCPFailure.invalid("Argument 'storefront' must be one of steam, epic, gog, xbox or added.")
        }
    }

    static func downloadKind(_ kind: DownloadKind) -> String {
        switch kind {
        case .install: "install"
        case .update: "update"
        case .repair: "repair"
        case .move: "move"
        }
    }

    static func phase(_ phase: GamePhase) -> String {
        switch phase {
        case .preparing: "preparing"
        case .running: "running"
        case .finalizing: "finalizing"
        case .finished: "finished"
        case .failed: "failed"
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

    static func cloudChoice(_ choice: CloudChoice) -> String {
        switch choice {
        case .retry: "retry"
        case .cancel: "cancel"
        case .launchAnyway: "launchAnyway"
        case .local: "local"
        case .cloud: "cloud"
        }
    }

    static func parseCloudChoice(_ raw: String) throws -> CloudChoice {
        switch raw {
        case "retry": .retry
        case "cancel": .cancel
        case "launchAnyway": .launchAnyway
        case "local": .local
        case "cloud": .cloud
        default: throw MCPFailure.invalid("Argument 'choice' must be one of retry, cancel, launchAnyway, local or cloud.")
        }
    }

    static func hostState(_ state: SteamHostState) -> String {
        switch state {
        case .online: "online"
        case .disconnected: "disconnected"
        case .lost: "lost"
        case .stopped: "stopped"
        }
    }

    static func runtimeComponent(_ component: RuntimeComponent) -> String {
        switch component {
        case .voile: "voile"
        case .steamComponents: "steamComponents"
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

    static func launchEngine(_ engine: LaunchEngine) -> String {
        switch engine {
        case .rosetta: "rosetta"
        case .linux: "linux"
        case .arm64: "arm64"
        }
    }

    static func parseLaunchEngine(_ raw: String) throws -> LaunchEngine {
        switch raw {
        case "rosetta": .rosetta
        case "linux": .linux
        case "arm64": .arm64
        default: throw MCPFailure.invalid("Argument 'engine' must be one of rosetta, linux or arm64.")
        }
    }

    static func launchGraphics(_ graphics: LaunchGraphics) -> String {
        switch graphics {
        case .d3dMetal: "d3dMetal"
        case .dxmt: "dxmt"
        }
    }

    static func parseLaunchGraphics(_ raw: String) throws -> LaunchGraphics {
        switch raw {
        case "d3dMetal": .d3dMetal
        case "dxmt": .dxmt
        default: throw MCPFailure.invalid("Argument 'graphics' must be 'd3dMetal' or 'dxmt'.")
        }
    }

    private static func launchTranslator(_ translator: LaunchTranslator) -> String {
        switch translator {
        case .rosetta: "rosetta"
        case .fex: "fex"
        }
    }

    private static func launchGraphicsOption(_ option: LaunchGraphicsOption) -> String {
        switch option {
        case .rayTracing: "rayTracing"
        case .metalFxSpatial: "metalFxSpatial"
        case .lowLatency: "lowLatency"
        case .frameCap: "frameCap"
        }
    }

    static func gameInvite(_ invite: SteamGameInvite) -> MCPObject {
        switch invite {
        case .none:
            return ["kind": "none"]
        case .lobby(let lobbyId):
            return ["kind": "lobby", "lobbyId": String(lobbyId)]
        case .connect(let connect):
            return ["kind": "connect", "connect": connect]
        }
    }

    static func overlayKind(_ kind: SteamOverlayKind) -> MCPObject {
        switch kind {
        case .dialog(let dialog):
            return ["kind": "dialog", "dialog": dialog]
        case .user(let dialog, let steamId):
            return ["kind": "user", "dialog": dialog, "steamId": String(steamId)]
        case .webPage(let url, let modal):
            return ["kind": "webPage", "url": url, "modal": modal]
        case .store(let appId, let flag):
            let flagName: String = switch flag {
            case .showPage: "showPage"
            case .addToCart: "addToCart"
            case .addToCartAndShow: "addToCartAndShow"
            }
            return ["kind": "store", "appId": Int(appId), "flag": flagName]
        case .lobbyInvite(let lobbyId):
            return ["kind": "lobbyInvite", "lobbyId": String(lobbyId)]
        case .remotePlayTogetherInvite(let lobbyId):
            var data: MCPObject = ["kind": "remotePlayTogetherInvite"]
            if let lobbyId { data["lobbyId"] = String(lobbyId) }
            return data
        case .connectInvite(let connect):
            return ["kind": "connectInvite", "connect": connect]
        case .remotePlayTogether:
            return ["kind": "remotePlayTogether"]
        }
    }

    static func overlayRequest(_ request: SteamOverlayRequest) -> MCPObject {
        ["sequence": String(request.sequence), "kind": overlayKind(request.kind)]
    }

    static func inviteRequest(_ request: SteamInviteRequest) -> MCPObject {
        ["sequence": String(request.sequence), "invite": gameInvite(request.invite)]
    }

    static func receivedInvite(_ invite: SteamReceivedInvite) -> MCPObject {
        [
            "friendSteamId": String(invite.friendSteamId),
            "appId": Int(invite.appId),
            "invite": gameInvite(invite.invite),
            "receivedAt": size(invite.receivedAt),
        ]
    }

    static func microTxn(_ txn: SteamMicroTxn) -> MCPObject {
        ["orderId": String(txn.orderId), "appId": Int(txn.appId)]
    }

    static func cloudStatus(_ status: CloudStatus) -> MCPObject {
        var data: MCPObject = [
            "phase": cloudPhase(status.phase),
            "decisionId": String(status.decisionId),
            "allowedChoices": status.allowedChoices.map(cloudChoice),
        ]
        put(&data, "error", status.error)
        return data
    }

    static func runtimeInstall(_ install: RuntimeInstallState) -> MCPObject {
        ["component": runtimeComponent(install.component), "fraction": install.fraction]
    }

    static func voileOffer(_ offer: VoileUpdateOffer) -> MCPObject {
        [
            "version": offer.version,
            "required": offer.required,
            "releases": offer.releases.map { ["version": $0.version, "notes": $0.notes] },
        ]
    }

    static func launchChoices(_ choices: LaunchChoices) -> MCPObject {
        var data: MCPObject = [
            "compatibility": choices.compatibility,
            "metalfxSpatial": choices.metalfxSpatial,
            "lowLatency": choices.lowLatency,
            "emulateModes": choices.emulateModes,
            "performanceHud": choices.performanceHud,
        ]
        put(&data, "arguments", choices.arguments)
        put(&data, "engine", choices.engine.map(launchEngine))
        put(&data, "graphics", choices.graphics.map(launchGraphics))
        put(&data, "rayTracing", choices.rayTracing)
        put(&data, "renderPercent", choices.renderPercent.map { Int($0) })
        put(&data, "scrollPercent", choices.scrollPercent.map { Int($0) })
        put(&data, "gameMode", choices.gameMode)
        put(&data, "frameCap", choices.frameCap.map { Int($0) })
        return data
    }

    static func launchSettings(_ settings: LaunchSettings) -> MCPObject {
        var data: MCPObject = [
            "engine": launchEngine(settings.engine),
            "graphics": launchGraphics(settings.graphics),
            "rayTracing": settings.rayTracing,
            "compatibility": settings.compatibility,
            "renderPercent": Int(settings.renderPercent),
            "metalfxSpatial": settings.metalfxSpatial,
            "lowLatency": settings.lowLatency,
            "emulateModes": settings.emulateModes,
            "scrollPercent": Int(settings.scrollPercent),
            "performanceHud": settings.performanceHud,
            "gameMode": settings.gameMode,
            "choices": launchChoices(settings.choices),
            "defaultEngine": launchEngine(settings.defaultEngine),
        ]
        put(&data, "frameCap", settings.frameCap.map { Int($0) })
        data["engines"] = settings.engines.map { offer in
            var engine: MCPObject = [
                "engine": launchEngine(offer.engine),
                "translator": launchTranslator(offer.translator),
                "defaultGraphics": launchGraphics(offer.defaultGraphics),
                "gameMode": offer.gameMode,
                "compatibility": offer.compatibility,
                "emulateModes": offer.emulateModes,
            ]
            put(&engine, "lowestRenderPercent", offer.lowestRenderPercent.map { Int($0) })
            engine["graphics"] = offer.graphics.map { graphics in
                [
                    "graphics": launchGraphics(graphics.graphics),
                    "options": graphics.options.map(launchGraphicsOption),
                ] as MCPObject
            }
            return engine
        }
        return data
    }

    static func sessionData<Store: GameStorefront>(
        _ session: GameSessions<Store>.Session,
        game: String,
        account: String,
        storefront: String,
        isActive: Bool,
        isLast: Bool,
        running: Bool,
        quitStage: GameQuitStage?,
        quitRequest: (requestedAt: Date, forceable: Bool)?,
        rosettaPresent: Bool,
        rosettaInstalling: Bool,
        rosettaFailed: Bool
    ) -> MCPObject {
        var data: MCPObject = [
            "id": session.id,
            "storefront": storefront,
            "game": game,
            "account": account,
            "phase": phase(session.phase),
            "reconnecting": session.reconnecting,
            "observed": session.observed,
            "active": isActive,
            "last": isLast,
            "running": running,
            "cloud": cloudStatus(session.cloud),
            "receivedInvites": session.receivedInvites.map(receivedInvite),
        ]
        put(&data, "host", session.host.map(hostState))
        put(&data, "startedAt", session.startedAt?.timeIntervalSince1970)
        put(&data, "runtimeInstall", session.runtimeInstall.map(runtimeInstall))
        put(&data, "voileUpdate", session.voileUpdate.map(voileOffer))
        put(&data, "inviteRequest", session.inviteRequest.map(inviteRequest))
        put(&data, "lobbyId", session.lobbyId.map { String($0) })
        put(&data, "overlayRequest", session.overlayRequest.map(overlayRequest))
        put(&data, "microTxn", session.microTxn.map(microTxn))
        put(&data, "played", session.played.map(played))
        put(&data, "quitStage", quitStage.map(quitStageName))
        put(&data, "quit", quitRequest.map { request in
            ["requestedAt": request.requestedAt.timeIntervalSince1970, "forceable": request.forceable] as MCPObject
        })
        if rosettaPresent {
            data["rosettaPrompt"] = ["installing": rosettaInstalling, "failed": rosettaFailed]
        }
        return data
    }

    static func played(_ played: GamePlayed) -> MCPObject {
        var data: MCPObject = [
            "launchOptions": launchChoices(played.launchOptions),
            "profileArguments": played.profileArguments,
            "customArguments": played.customArguments,
        ]
        put(&data, "voile", played.voile)
        return data
    }

    static func program(_ program: AddedProgram) -> MCPObject {
        var data: MCPObject = [
            "id": program.id,
            "title": program.title,
            "kind": programKind(program.kind),
            "path": program.path,
            "found": program.found.map { shortcut in
                [
                    "name": shortcut.name,
                    "program": shortcut.program,
                    "arguments": shortcut.arguments,
                ] as MCPObject
            },
            "addedAt": size(program.addedAt),
            "isWindows": program.isWindows,
            "isInstaller": program.isInstaller,
            "pinsEngine": program.pinsEngine,
        ]
        put(&data, "lastPlayed", program.lastPlayed.map(size))
        data["playtime"] = size(program.playtime)
        put(&data, "icon", program.icon)
        put(&data, "cover", program.cover)
        put(&data, "hero", program.hero)
        return data
    }

    static func actionState(_ action: GameAction) -> MCPObject {
        let kind: String
        switch action.kind {
        case .launch: kind = "launch"
        case .download(.install): kind = "install"
        case .download(.resume): kind = "resume"
        case .download(.update): kind = "update"
        case .queued: kind = "queued"
        case .transferring(.files): kind = "transferring"
        case .transferring(.launch): kind = "verifying"
        case .waiting(.uninstall): kind = "uninstalling"
        case .waiting(.launch): kind = "launching"
        case .waiting(.closing): kind = "closing"
        case .waiting(.verification): kind = "verifying"
        case .step(.cloudSync): kind = "cloudSync"
        case .step(.runtime(.voile)): kind = "installingVoile"
        case .step(.runtime(.steamComponents)): kind = "installingSteamComponents"
        case .running(let stage):
            switch stage {
            case .quit?: kind = "running"
            case .closing?: kind = "closing"
            case .forceQuit?: kind = "forceQuit"
            case nil: kind = "running"
            }
        }
        var data: MCPObject = [
            "kind": kind,
            "title": action.title,
            "available": action.isAvailable,
            "cancellable": action.isCancellable,
            "launches": action.launches,
        ]
        if case .running(let stage) = action.kind {
            put(&data, "quitStage", stage.map { quitStageName($0) })
        }
        return data
    }

    static func quitStageName(_ stage: GameQuitStage) -> String {
        switch stage {
        case .quit: "quit"
        case .closing: "closing"
        case .forceQuit: "forceQuit"
        }
    }
}
