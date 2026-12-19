import Foundation

/// The Added programs: the library, one program, and the actions its page
/// offers, from the same model the window uses.
@MainActor
extension AppModel {
    func mcpRuntimeProgramsNode(_ target: MCPTarget) throws -> MCPNode {
        try MCPRuntimeSupport.rootTarget(target)
        let added = self.added
        var data: MCPObject = [
            "uri": target.uri,
            "children": added.programs.map { target.child(.program, $0.id) },
            "count": added.programs.count,
            "unreadable": added.isUnreadable,
            "hasGameSession": added.hasGameSession,
            "isRecovering": added.gameSessions.isRecovering,
            "isBusy": added.gameSessions.isBusy,
        ]
        MCPRuntimeSupport.put(&data, "launching", added.launching)
        MCPRuntimeSupport.put(&data, "error", added.errorMessage.map { L10n.string($0) })
        MCPRuntimeSupport.put(&data, "activeSession", added.gameSessions.active?.id)
        MCPRuntimeSupport.put(&data, "recoveryError", added.gameSessions.recoveryError)

        let add = MCPAction(
            "add",
            "Adds the Mac application, Windows program or installer at an absolute path to the library.",
            properties: [
                "path": MCPRuntimeSupport.stringSchema,
                "title": MCPRuntimeSupport.stringSchema,
                "role": MCPRuntimeSupport.enumSchema(["program", "installer"]),
            ],
            required: ["path"]
        ) { args in
            let path = try MCPRuntimeSupport.absolutePath(try MCPRuntimeSupport.string(args, "path"))
            guard !added.isUnreadable else {
                throw MCPFailure.unavailable("The Added programs catalog is unreadable.")
            }
            let url = URL(fileURLWithPath: path)
            let picked: AddedPick
            do { picked = try await added.pick(url) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not inspect the program at \(path).")
            }
            let rawTitle = try MCPRuntimeSupport.optionalString(args, "title")
            let title = rawTitle ?? picked.title
            let rawRole = try MCPRuntimeSupport.optionalString(args, "role")
            let role: AddedRole
            if let rawRole {
                role = try MCPRuntimeSupport.parseRole(rawRole)
            } else {
                role = MCPRuntimeSupport.role(picked.form)
            }
            let addedProgram: AddedProgram?
            do { addedProgram = try await added.addProgram(url, title: title, role: role) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not add the program at \(path).")
            }
            guard let addedProgram else {
                throw MCPFailure.unavailable("Obelisk could not add the program at \(path).")
            }
            return [
                "status": "added",
                "program": addedProgram.id,
                "uri": target.child(.program, addedProgram.id),
                "title": addedProgram.title,
                "role": role == .installer ? "installer" : "program",
            ]
        }

        let pick = MCPAction(
            "pick",
            "Inspects a path as the Add program sheet does, without adding it.",
            properties: ["path": MCPRuntimeSupport.stringSchema],
            required: ["path"]
        ) { args in
            let path = try MCPRuntimeSupport.absolutePath(try MCPRuntimeSupport.string(args, "path"))
            let picked: AddedPick
            do { picked = try await added.pick(URL(fileURLWithPath: path)) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not inspect the program at \(path).")
            }
            return [
                "title": picked.title,
                "form": MCPRuntimeSupport.form(picked.form),
                "role": MCPRuntimeSupport.role(picked.form) == .installer ? "installer" : "program",
            ]
        }

        return MCPNode(data, actions: [add, pick])
    }

    func mcpRuntimeProgramNode(_ target: MCPTarget) async throws -> MCPNode {
        let id = try MCPRuntimeSupport.leafID(target)
        let added = self.added
        guard let program = added.program(id) else {
            throw MCPFailure.notFound("Added program '\(id)' was not found.")
        }
        let action = added.action(for: program, in: .page)
        let busy = added.launching == program.id || added.gameSessions.activeGame?.game == program.id

        var data = MCPRuntimeSupport.program(program)
        data["uri"] = target.uri
        data["children"] = []
        data["launching"] = added.launching == program.id
        data["busy"] = busy
        data["admission"] = MCPRuntimeSupport.actionState(action)
        data["isRecovering"] = added.gameSessions.isRecovering
        MCPRuntimeSupport.put(&data, "recoveryError", added.gameSessions.recoveryError)
        MCPRuntimeSupport.put(&data, "error", added.errorMessage.map { L10n.string($0) })

        if let folder = added.drive(of: program) {
            data["drive"] = folder.path
        }
        if let folder = added.programsFolder(of: program) {
            data["programsFolder"] = folder.path
        }
        if let active = added.gameSessions.active, active.game == program.id {
            var session: MCPObject = [
                "id": active.id,
                "phase": MCPRuntimeSupport.phase(active.phase),
                "running": active.running,
                "reconnecting": active.reconnecting,
                "observed": active.observed,
                "cloud": MCPRuntimeSupport.cloudStatus(active.cloud),
            ]
            MCPRuntimeSupport.put(&session, "startedAt", active.startedAt?.timeIntervalSince1970)
            MCPRuntimeSupport.put(&session, "runtimeInstall", active.runtimeInstall.map(MCPRuntimeSupport.runtimeInstall))
            MCPRuntimeSupport.put(&session, "voileUpdate", active.voileUpdate.map(MCPRuntimeSupport.voileOffer))
            MCPRuntimeSupport.put(&session, "played", active.played.map(MCPRuntimeSupport.played))
            data["session"] = session
            let prompt = added.gameSessions.rosettaPrompt(accountId: AddedGames.player)
            if let prompt {
                var rosetta: MCPObject = ["decisionId": String(prompt.decisionId)]
                if added.rosetta.prompt?.id == prompt.id {
                    rosetta["installing"] = added.rosetta.isInstalling
                    rosetta["failed"] = added.rosetta.installationFailed
                }
                data["rosettaPrompt"] = rosetta
            }
        }
        if program.isWindows {
            do {
                if let settings = try await added.loadLaunchSettings(program) {
                    data["launchSettings"] = MCPRuntimeSupport.launchSettings(settings)
                }
            } catch {
                data["launchSettingsError"] = error.localizedDescription
            }
        }

        var actions: [MCPAction] = []
        actions.append(mcpProgramRename(program, added: added))
        actions.append(mcpProgramSetArtwork(program, added: added))
        actions.append(mcpProgramClearArtwork(program, added: added))
        if program.isWindows {
            if !busy {
                actions.append(mcpProgramChoose(program, added: added))
            }
            actions.append(mcpProgramSetLaunchSettings(program, added: added))
        }
        switch action.kind {
        case .launch where action.isAvailable:
            actions.append(mcpProgramLaunch(program, added: added))
        case .running(.quit) where action.isAvailable:
            actions.append(mcpProgramQuit(program, added: added))
        case .running(.forceQuit) where action.isAvailable:
            actions.append(mcpProgramForceQuit(program, added: added))
        default:
            if action.isCancellable {
                actions.append(mcpProgramCancelLaunch(program, added: added))
            }
        }
        if !busy {
            actions.append(mcpProgramRemove(program, added: added))
        }
        return MCPNode(data, actions: actions)
    }

    // MARK: Program actions

    private func mcpProgramRename(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "rename",
            "Renames the Added program.",
            properties: ["title": MCPRuntimeSupport.stringSchema],
            required: ["title"]
        ) { args in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            let title = try MCPRuntimeSupport.string(args, "title")
            guard !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                throw MCPFailure.invalid("Argument 'title' must not be empty.")
            }
            do { try await added.renameProgram(current, to: title) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not rename the program.")
            }
            return [
                "status": "renamed",
                "program": id,
                "title": added.program(id)?.title ?? title,
            ]
        }
    }

    private func mcpProgramSetArtwork(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "setArtwork",
            "Copies the image at an absolute path into the program's cover or hero artwork.",
            properties: [
                "artwork": MCPRuntimeSupport.enumSchema(["cover", "hero"]),
                "path": MCPRuntimeSupport.stringSchema,
            ],
            required: ["artwork", "path"]
        ) { args in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            let artwork = try MCPRuntimeSupport.parseArtwork(try MCPRuntimeSupport.string(args, "artwork"))
            let path = try MCPRuntimeSupport.absolutePath(try MCPRuntimeSupport.string(args, "path"))
            do { try await added.setProgramArtwork(artwork, of: current, to: URL(fileURLWithPath: path)) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not set the program's artwork.")
            }
            return [
                "status": "updated",
                "program": id,
                "artwork": MCPRuntimeSupport.artworkName(artwork),
                "path": path,
            ]
        }
    }

    private func mcpProgramClearArtwork(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "clearArtwork",
            "Removes the program's cover or hero artwork.",
            properties: ["artwork": MCPRuntimeSupport.enumSchema(["cover", "hero"])],
            required: ["artwork"]
        ) { args in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            let artwork = try MCPRuntimeSupport.parseArtwork(try MCPRuntimeSupport.string(args, "artwork"))
            do { try await added.setProgramArtwork(artwork, of: current, to: nil) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not clear the program's artwork.")
            }
            return [
                "status": "cleared",
                "program": id,
                "artwork": MCPRuntimeSupport.artworkName(artwork),
            ]
        }
    }

    private func mcpProgramChoose(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "chooseProgram",
            "Makes the Windows program at an absolute path what the Added program starts, with optional arguments.",
            properties: [
                "path": MCPRuntimeSupport.stringSchema,
                "arguments": MCPRuntimeSupport.stringArraySchema,
            ],
            required: ["path"]
        ) { args in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            guard current.isWindows else {
                throw MCPFailure.unavailable("A Mac application cannot choose another program.")
            }
            if added.launching == id || added.gameSessions.activeGame?.game == id {
                throw MCPFailure.unavailable("The program is busy launching or running.")
            }
            let path = try MCPRuntimeSupport.absolutePath(try MCPRuntimeSupport.string(args, "path"))
            let rawArguments = try MCPRuntimeSupport.stringArray(args, "arguments")
            let arguments = rawArguments ?? []
            do { try await added.chooseProgram(URL(fileURLWithPath: path), arguments: arguments, for: current) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not choose the program.")
            }
            return ["status": "chosen", "program": id, "path": path, "arguments": arguments]
        }
    }

    private func mcpProgramSetLaunchSettings(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "setLaunchSettings",
            "Changes the Windows program's Launch settings; omitted choices keep their current value.",
            properties: [
                "reset": MCPRuntimeSupport.booleanSchema,
                "arguments": MCPRuntimeSupport.stringSchema,
                "engine": MCPRuntimeSupport.enumSchema(["rosetta", "linux", "arm64"]),
                "graphics": MCPRuntimeSupport.enumSchema(["d3dMetal", "dxmt"]),
                "rayTracing": MCPRuntimeSupport.booleanSchema,
                "compatibility": MCPRuntimeSupport.booleanSchema,
                "renderPercent": MCPRuntimeSupport.integerSchema,
                "metalfxSpatial": MCPRuntimeSupport.booleanSchema,
                "lowLatency": MCPRuntimeSupport.booleanSchema,
                "emulateModes": MCPRuntimeSupport.booleanSchema,
                "scrollPercent": MCPRuntimeSupport.integerSchema,
                "performanceHud": MCPRuntimeSupport.booleanSchema,
                "gameMode": MCPRuntimeSupport.booleanSchema,
                "frameCap": MCPRuntimeSupport.integerSchema,
            ]
        ) { args in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            guard current.isWindows else {
                throw MCPFailure.unavailable("A Mac application has no Launch settings.")
            }
            let reset = try MCPRuntimeSupport.optionalBool(args, "reset") ?? false
            let mutableKeys = [
                "arguments", "engine", "graphics", "rayTracing", "compatibility", "renderPercent",
                "metalfxSpatial", "lowLatency", "emulateModes", "scrollPercent", "performanceHud",
                "gameMode", "frameCap",
            ]
            guard reset || mutableKeys.contains(where: { args[$0] != nil }) else {
                throw MCPFailure.invalid("Provide reset or at least one Launch settings choice.")
            }
            let base: LaunchChoices
            if reset {
                base = LaunchChoices()
            } else {
                let loaded: LaunchSettings?
                do { loaded = try await added.loadLaunchSettings(current) } catch {
                    throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not read the Launch settings.")
                }
                guard let settings = loaded else {
                    throw MCPFailure.unavailable("Launch settings are not available for this program.")
                }
                base = settings.choices
            }
            var choices = base
            if let arguments = try MCPRuntimeSupport.optionalString(args, "arguments") {
                let trimmed = arguments.trimmingCharacters(in: .whitespacesAndNewlines)
                choices.arguments = trimmed.isEmpty ? nil : trimmed
            }
            if let engine = try MCPRuntimeSupport.optionalString(args, "engine") {
                choices.engine = try MCPRuntimeSupport.parseLaunchEngine(engine)
            }
            if let graphics = try MCPRuntimeSupport.optionalString(args, "graphics") {
                choices.graphics = try MCPRuntimeSupport.parseLaunchGraphics(graphics)
            }
            if args.keys.contains("rayTracing") {
                choices.rayTracing = try MCPRuntimeSupport.optionalBool(args, "rayTracing")
            }
            if let value = try MCPRuntimeSupport.optionalBool(args, "compatibility") {
                choices.compatibility = value
            }
            if let percent = try MCPRuntimeSupport.optionalInt(args, "renderPercent") {
                guard percent >= 0, percent <= Int(UInt32.max) else {
                    throw MCPFailure.invalid("Argument 'renderPercent' is out of range.")
                }
                choices.renderPercent = UInt32(percent)
            }
            if let value = try MCPRuntimeSupport.optionalBool(args, "metalfxSpatial") {
                choices.metalfxSpatial = value
            }
            if let value = try MCPRuntimeSupport.optionalBool(args, "lowLatency") {
                choices.lowLatency = value
            }
            if let value = try MCPRuntimeSupport.optionalBool(args, "emulateModes") {
                choices.emulateModes = value
            }
            if let percent = try MCPRuntimeSupport.optionalInt(args, "scrollPercent") {
                guard percent >= 0, percent <= Int(UInt16.max) else {
                    throw MCPFailure.invalid("Argument 'scrollPercent' is out of range.")
                }
                choices.scrollPercent = UInt16(percent)
            }
            if let value = try MCPRuntimeSupport.optionalBool(args, "performanceHud") {
                choices.performanceHud = value
            }
            if args.keys.contains("gameMode") {
                choices.gameMode = try MCPRuntimeSupport.optionalBool(args, "gameMode")
            }
            if args.keys.contains("frameCap") {
                if let cap = try MCPRuntimeSupport.optionalInt(args, "frameCap") {
                    guard cap >= 0, cap <= Int(UInt32.max) else {
                        throw MCPFailure.invalid("Argument 'frameCap' is out of range.")
                    }
                    choices.frameCap = UInt32(cap)
                } else {
                    choices.frameCap = nil
                }
            }
            let saved: LaunchSettings?
            do { saved = try await added.saveLaunchSettings(current, choices: choices) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not save the Launch settings.")
            }
            guard let saved else {
                throw MCPFailure.unavailable("Obelisk could not save the Launch settings.")
            }
            return ["status": "saved", "program": id, "launchSettings": MCPRuntimeSupport.launchSettings(saved)]
        }
    }

    private func mcpProgramLaunch(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "launch",
            "Launches the Added program, or runs its installer."
        ) { _ in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            let action = added.action(for: current, in: .page)
            guard case .launch = action.kind, action.isAvailable else {
                throw MCPFailure.unavailable("The program cannot launch now: \(action.title).")
            }
            added.launch(current)
            return ["status": "launching", "program": id]
        }
    }

    private func mcpProgramCancelLaunch(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "cancelLaunch",
            "Stops the Added program's launch while it still prepares."
        ) { _ in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            let action = added.action(for: current, in: .page)
            guard action.isCancellable else {
                throw MCPFailure.unavailable("The program is not launching.")
            }
            added.cancelLaunch(current)
            return ["status": "cancelling", "program": id]
        }
    }

    private func mcpProgramQuit(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "quit",
            "Asks the running Added program to quit."
        ) { _ in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            let action = added.action(for: current, in: .page)
            guard action.isAvailable, case .running(.quit) = action.kind else {
                throw MCPFailure.unavailable("The program cannot be asked to quit now.")
            }
            await added.quit(current)
            return ["status": "quitRequested", "program": id]
        }
    }

    private func mcpProgramForceQuit(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "forceQuit",
            "Force quits the Added program after it ignored Quit."
        ) { _ in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            let action = added.action(for: current, in: .page)
            guard action.isAvailable, case .running(.forceQuit) = action.kind else {
                throw MCPFailure.unavailable("The program may not be forced to quit yet.")
            }
            await added.gameSessions.forceQuit()
            return ["status": "forceQuitRequested", "program": id]
        }
    }

    private func mcpProgramRemove(_ program: AddedProgram, added: AddedProgramsModel) -> MCPAction {
        let id = program.id
        return MCPAction(
            "remove",
            "Forgets the Added program with what Obelisk made for it."
        ) { _ in
            guard let current = added.program(id) else {
                throw MCPFailure.notFound("Added program '\(id)' was not found.")
            }
            if added.launching == id || added.gameSessions.activeGame?.game == id {
                throw MCPFailure.unavailable("The program is busy launching or running.")
            }
            do { try await added.removeProgram(current) } catch {
                throw MCPRuntimeSupport.failure(error, fallback: "Obelisk could not remove the program.")
            }
            return ["status": "removed", "program": id]
        }
    }
}
