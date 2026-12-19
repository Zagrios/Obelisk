import AppKit
import Foundation

/// Support, bug reports and the diagnostics a report attaches, as Settings
/// and a game's SOS button use them.
@MainActor
extension AppModel {
    func mcpRuntimeDiagnosticsNode(_ target: MCPTarget) throws -> MCPNode {
        try MCPRuntimeSupport.rootTarget(target)
        let now = Date()
        let locations = ObeliskLocations.of(library: URL(fileURLWithPath: libraryDirectory, isDirectory: true))
        let support = self.support
        var supportData: MCPObject = [
            "isPresented": support.isPresented,
            "isDue": support.isDue,
        ]
        MCPRuntimeSupport.put(&supportData, "stars", support.stars)
        MCPRuntimeSupport.put(&supportData, "members", support.members)

        var data: MCPObject = [
            "uri": target.uri,
            "children": [],
            "version": AppIdentity.version,
            "diagnosticFiles": diagnosticFiles(locations: locations, subject: .app, now: now),
            "support": supportData,
            "featureRequestURL": GitHubIssues.feature(obeliskVersion: AppIdentity.version).absoluteString,
        ]
        let hardware = MacHardware.current
        data["mac"] = [
            "chip": hardware.chip,
            "model": hardware.model,
            "macOSVersion": hardware.macOSVersion,
        ]
        MCPRuntimeSupport.put(&data, "voileVersion", installedVoileRelease(locations: locations))
        MCPRuntimeSupport.put(&data, "bugReport", bugReport.map(self.mcpRuntimeBugReportData))

        var actions: [MCPAction] = []
        actions.append(mcpDiagnosticsSendBugReport())
        actions.append(mcpDiagnosticsOpenBugReport())
        actions.append(mcpDiagnosticsLoadBugReportFiles())
        if bugReport != nil {
            actions.append(mcpDiagnosticsOpenBugReportIssue())
            actions.append(mcpDiagnosticsRevealBugReportFiles())
        }
        actions.append(mcpDiagnosticsListFiles())
        actions.append(mcpDiagnosticsReadLog())
        actions.append(mcpDiagnosticsOpenSupport())
        actions.append(mcpDiagnosticsCloseSupport())
        actions.append(mcpDiagnosticsRequestFeature())
        return MCPNode(data, actions: actions)
    }

    // MARK: Bug report and diagnostics actions

    private func mcpDiagnosticsSendBugReport() -> MCPAction {
        let subjectProperties: [String: Any] = [
            "storefront": MCPRuntimeSupport.enumSchema(["steam", "epic", "gog", "xbox", "added"]),
            "game": MCPRuntimeSupport.stringSchema,
            "gameName": MCPRuntimeSupport.stringSchema,
        ]
        return MCPAction(
            "sendBugReport",
            "Sends a bug report with the redacted diagnostics of Obelisk or of one game, returning the site's code.",
            properties: subjectProperties.merging([
                "description": MCPRuntimeSupport.stringSchema,
                "contact": MCPRuntimeSupport.stringSchema,
                "attachLogs": MCPRuntimeSupport.booleanSchema,
            ]) { _, new in new },
            required: ["description"]
        ) { args in
            let subject = try self.mcpRuntimeBugReportSubject(args)
            let description = try MCPRuntimeSupport.string(args, "description")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !description.isEmpty else {
                throw MCPFailure.invalid("Argument 'description' must not be empty.")
            }
            let contact = try MCPRuntimeSupport.optionalString(args, "contact") ?? ""
            let attachLogs = try MCPRuntimeSupport.optionalBool(args, "attachLogs") ?? true
            let model: BugReportModel
            if let existing = self.bugReport, existing.subject == subject.subject {
                switch existing.phase {
                case .sending:
                    throw MCPFailure.unavailable("A bug report is already being sent.")
                case .sent:
                    model = BugReportModel(subject: subject.subject, sources: .live)
                    self.bugReport = model
                case .editing, .failed(_):
                    model = existing
                }
            } else {
                model = BugReportModel(subject: subject.subject, sources: .live)
                self.bugReport = model
            }
            model.description = description
            model.contact = contact
            model.attachesLogs = attachLogs
            if attachLogs {
                await model.load()
            }
            await model.send()
            switch model.phase {
            case .sent(let code):
                var result: MCPObject = [
                    "status": "sent",
                    "code": code,
                    "files": model.files.map(\.name),
                    "subject": self.mcpRuntimeBugReportSubjectData(subject.subject),
                ]
                if let issue = model.issue {
                    result["issue"] = issue.absoluteString
                }
                return result
            case .failed(let tooMany):
                throw MCPFailure.unavailable(tooMany
                    ? "The bug report service turned away more reports from this network for now."
                    : "The bug report could not be sent.")
            case .sending:
                throw MCPFailure.unavailable("The bug report is still being sent.")
            case .editing:
                throw MCPFailure.invalid("The bug report has no description to send.")
            }
        }
    }

    private func mcpDiagnosticsOpenBugReport() -> MCPAction {
        MCPAction(
            "openBugReport",
            "Opens the bug report sheet over the window for Obelisk or one game.",
            properties: [
                "storefront": MCPRuntimeSupport.enumSchema(["steam", "epic", "gog", "xbox", "added"]),
                "game": MCPRuntimeSupport.stringSchema,
                "gameName": MCPRuntimeSupport.stringSchema,
            ]
        ) { args in
            let subject = try self.mcpRuntimeBugReportSubject(args)
            self.bugReport = BugReportModel(subject: subject.subject, sources: .live)
            return [
                "status": "opened",
                "presented": self.bugReport != nil,
                "subject": self.mcpRuntimeBugReportSubjectData(subject.subject),
            ]
        }
    }

    private func mcpDiagnosticsLoadBugReportFiles() -> MCPAction {
        MCPAction(
            "loadBugReportFiles",
            "Refreshes the list of files the open bug report attaches."
        ) { _ in
            guard let report = self.bugReport else {
                throw MCPFailure.unavailable("No bug report is open.")
            }
            await report.load()
            return [
                "status": "loaded",
                "files": report.files.map(self.mcpRuntimeFileData),
                "subject": self.mcpRuntimeBugReportSubjectData(report.subject),
            ]
        }
    }

    private func mcpDiagnosticsOpenBugReportIssue() -> MCPAction {
        MCPAction(
            "openBugReportIssue",
            "Opens GitHub's bug form filled in from the sent bug report."
        ) { _ in
            guard let report = self.bugReport, let issue = report.issue else {
                throw MCPFailure.unavailable("No sent bug report has an issue to open.")
            }
            NSWorkspace.shared.open(issue)
            return ["status": "opened", "url": issue.absoluteString]
        }
    }

    private func mcpDiagnosticsRevealBugReportFiles() -> MCPAction {
        MCPAction(
            "revealBugReportFiles",
            "Shows the open bug report's attached files on disk in Finder."
        ) { _ in
            guard let report = self.bugReport else {
                throw MCPFailure.unavailable("No bug report is open.")
            }
            let urls = report.files.compactMap(\.url)
            guard !urls.isEmpty else {
                throw MCPFailure.unavailable("The bug report attaches no files on disk.")
            }
            NSWorkspace.shared.activateFileViewerSelecting(urls)
            return ["status": "revealed", "files": urls.map(\.path)]
        }
    }

    private func mcpDiagnosticsListFiles() -> MCPAction {
        MCPAction(
            "listDiagnostics",
            "Lists the files a bug report on Obelisk or one game would attach.",
            properties: [
                "storefront": MCPRuntimeSupport.enumSchema(["steam", "epic", "gog", "xbox", "added"]),
                "game": MCPRuntimeSupport.stringSchema,
                "gameName": MCPRuntimeSupport.stringSchema,
            ]
        ) { args in
            let subject = try self.mcpRuntimeBugReportSubject(args)
            let files = BugReportSources.live.files(for: subject.subject, now: Date())
            return [
                "subject": self.mcpRuntimeBugReportSubjectData(subject.subject),
                "files": files.map(self.mcpRuntimeFileData),
            ]
        }
    }

    private func mcpDiagnosticsReadLog() -> MCPAction {
        MCPAction(
            "readLog",
            "Reads one diagnostic or log file from a bug report with the player's home folder and device identifiers redacted.",
            properties: [
                "file": MCPRuntimeSupport.stringSchema,
                "storefront": MCPRuntimeSupport.enumSchema(["steam", "epic", "gog", "xbox", "added"]),
                "game": MCPRuntimeSupport.stringSchema,
                "gameName": MCPRuntimeSupport.stringSchema,
            ],
            required: ["file"]
        ) { args in
            let subject = try self.mcpRuntimeBugReportSubject(args)
            let name = try MCPRuntimeSupport.string(args, "file")
            guard !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                throw MCPFailure.invalid("Argument 'file' must not be empty.")
            }
            let sources = BugReportSources.live
            let files = sources.files(for: subject.subject, now: Date())
            guard let file = files.first(where: { $0.name == name }) else {
                throw MCPFailure.notFound("No diagnostic file named '\(name)' is attached for this subject.")
            }
            let contents = await sources.contents(of: [file])
            guard let log = contents.first else {
                throw MCPFailure.unavailable("The diagnostic file '\(name)' could not be read.")
            }
            return [
                "status": "read",
                "name": log.name,
                "text": String(decoding: log.data, as: UTF8.self),
                "characters": log.data.count,
            ]
        }
    }

    private func mcpDiagnosticsOpenSupport() -> MCPAction {
        MCPAction(
            "openSupport",
            "Opens the ways to support Obelisk, reading the repository's stars and the Discord server's members."
        ) { _ in
            self.support.present()
            var result: MCPObject = ["status": "presented", "presented": self.support.isPresented]
            MCPRuntimeSupport.put(&result, "stars", self.support.stars)
            MCPRuntimeSupport.put(&result, "members", self.support.members)
            return result
        }
    }

    private func mcpDiagnosticsCloseSupport() -> MCPAction {
        MCPAction("closeSupport", "Closes the support sheet.") { _ in
            let wasPresented = self.support.isPresented
            self.support.isPresented = false
            return ["status": "closed", "wasPresented": wasPresented]
        }
    }

    private func mcpDiagnosticsRequestFeature() -> MCPAction {
        MCPAction(
            "openFeatureRequest",
            "Opens GitHub's feature request form with the running Obelisk version filled in."
        ) { _ in
            let url = GitHubIssues.feature(obeliskVersion: AppIdentity.version)
            NSWorkspace.shared.open(url)
            return ["status": "opened", "url": url.absoluteString]
        }
    }

    // MARK: Subject and report encoding

    private func mcpRuntimeBugReportSubject(_ args: MCPObject) throws
        -> (subject: BugReportSubject, diagnostics: DiagnosticsSubject) {
        if let raw = try MCPRuntimeSupport.optionalString(args, "storefront") {
            guard !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                throw MCPFailure.invalid("Argument 'storefront' must not be empty.")
            }
            let storefront = try MCPRuntimeSupport.parseStorefront(raw)
            let game = try MCPRuntimeSupport.string(args, "game")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !game.isEmpty else {
                throw MCPFailure.invalid("Argument 'game' is required when 'storefront' is given.")
            }
            let rawName = try MCPRuntimeSupport.optionalString(args, "gameName")?
                .trimmingCharacters(in: .whitespacesAndNewlines)
            let name = rawName.flatMap { $0.isEmpty ? nil : $0 } ?? game
            return (
                subject: .game(store: storefront, id: game, name: name),
                diagnostics: .game(storefront: storefront, id: game)
            )
        }
        if try MCPRuntimeSupport.optionalString(args, "game") != nil
            || MCPRuntimeSupport.optionalString(args, "gameName") != nil {
            throw MCPFailure.invalid("Provide 'storefront' and 'game' for a game's diagnostics.")
        }
        return (subject: .app, diagnostics: .app)
    }

    private func mcpRuntimeBugReportSubjectData(_ subject: BugReportSubject) -> MCPObject {
        switch subject {
        case .app:
            return ["kind": "app"]
        case .game(let store, let id, let name):
            return [
                "kind": "game",
                "storefront": MCPRuntimeSupport.storefrontName(store),
                "game": id,
                "name": name,
            ]
        }
    }

    private func mcpRuntimeBugReportData(_ report: BugReportModel) -> MCPObject {
        var data: MCPObject = [
            "subject": self.mcpRuntimeBugReportSubjectData(report.subject),
            "description": report.description,
            "contact": report.contact,
            "attachesLogs": report.attachesLogs,
            "files": report.files.map(self.mcpRuntimeFileData),
            "canSend": report.canSend,
        ]
        switch report.phase {
        case .editing:
            data["phase"] = "editing"
        case .sending:
            data["phase"] = "sending"
        case .sent(let code):
            data["phase"] = "sent"
            data["code"] = code
        case .failed(let tooMany):
            data["phase"] = "failed"
            data["tooMany"] = tooMany
        }
        MCPRuntimeSupport.put(&data, "issue", report.issue?.absoluteString)
        return data
    }

    private func mcpRuntimeFileData(_ file: BugReportFile) -> MCPObject {
        var data: MCPObject = [
            "name": file.name,
            "source": file.url == nil ? "unifiedLog" : "file",
        ]
        if let url = file.url {
            data["path"] = url.path
            if let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey]) {
                MCPRuntimeSupport.put(&data, "size", values.fileSize)
                MCPRuntimeSupport.put(&data, "modifiedAt", values.contentModificationDate?.timeIntervalSince1970)
            }
        }
        return data
    }
}
