import Foundation
import XCTest
@testable import Obelisk

private enum MCPRuntimeTestError: Error {
    case missingAction(String)
}

@MainActor
private func mcpTarget(_ area: MCPArea, _ ids: [String] = []) -> MCPTarget {
    try! MCPTarget(MCPTarget.uri(area, ids))
}

@MainActor
private func mcpAction(_ node: MCPNode, _ name: String,
                       file: StaticString = #filePath, line: UInt = #line) throws -> MCPAction {
    guard let action = node.actions.first(where: { $0.name == name }) else {
        XCTFail("Missing action '\(name)'; offered \(node.actions.map(\.name))", file: file, line: line)
        throw MCPRuntimeTestError.missingAction(name)
    }
    return action
}

@MainActor
private func mcpActionNames(_ node: MCPNode) -> [String] { node.actions.map(\.name) }

@MainActor
private final class MCPRuntimeFixture {
    let root: URL
    let defaults: UserDefaults
    let suite: String
    let steamSessions: SteamGameSessions
    let epicSessions = EpicGameSessions()
    let gogSessions = GogGameSessions()
    let xboxSessions = XboxGameSessions()
    let addedSessions = AddedGameSessions()
    let app: AppModel

    init(
        added: AddedProgramsModel? = nil,
        downloads: ((UserDefaults) -> DownloadsModel)? = nil,
        gamesFolder: ((URL) -> GamesFolderModel)? = nil,
        updates: ((UserDefaults) -> AppUpdates)? = nil,
        support: ((UserDefaults) -> SupportModel)? = nil,
        steamSessions: SteamGameSessions? = nil,
        overlay: GameOverlayEnvironment = .inert
    ) throws {
        let root = FileManager.default.temporaryDirectory.appending(path: "ObeliskMCPRuntime-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        self.root = root
        let suite = "ObeliskTests.MCPRuntime.\(UUID().uuidString)"
        self.suite = suite
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        self.defaults = defaults
        let sessions = steamSessions ?? SteamGameSessions()
        self.steamSessions = sessions
        let addedModel = added ?? AddedProgramsModel(core: nil, gameSessions: addedSessions)
        let updatesModel = updates?(defaults) ?? AppUpdates(starts: false, defaults: defaults, keepVoileChoice: { _ in })
        app = AppModel(
            directory: root,
            defaults: defaults,
            defaultsDomain: suite,
            steam: SteamModel(directory: root, gameSessions: sessions),
            epic: EpicModel(directory: root, keychain: MemoryStore<WebAccountCredentials>(nil),
                            gameSessions: epicSessions),
            gog: GogModel(directory: root, keychain: MemoryStore<WebAccountCredentials>(nil),
                          gameSessions: gogSessions),
            xbox: XboxModel(directory: root, keychain: MemoryStore<WebAccountCredentials>(nil),
                            gameSessions: xboxSessions),
            added: addedModel,
            downloads: downloads?(defaults),
            gamesFolder: gamesFolder?(root),
            updates: updatesModel,
            support: support?(defaults),
            overlay: overlay
        )
    }

    func finish() {
        defaults.removePersistentDomain(forName: suite)
        try? FileManager.default.removeItem(at: root)
    }
}

@MainActor
final class MCPRuntimeTests: XCTestCase {
    // MARK: Transfers

    func testTransfersReadLiveQueueActOnItemsAgainAndKeepSpeedSettings() async throws {
        let backend = FakeDownloads()
        backend.publish {
            $0.running = .fixture(1, game: "100")
            $0.waiting = [.fixture(2, game: "200", paused: true), .fixture(3, game: "300"),
                          .fixture(4, game: "400")]
            $0.waiting[1].launching = true
        }
        let fixture = try MCPRuntimeFixture(downloads: { defaults in
            DownloadsModel(backend: backend, period: .seconds(10), defaults: defaults)
        })
        defer { fixture.finish() }
        let app = fixture.app

        let rootNode = try await app.mcpRuntime(mcpTarget(.transfers))
        XCTAssertEqual(rootNode.data["count"] as? Int, 4)
        XCTAssertEqual((rootNode.data["children"] as? [String])?.count, 4)
        XCTAssertEqual(rootNode.data["speedUnit"] as? String, "bytes")

        let setLimit = try mcpAction(rootNode, "setSpeedLimit")
        do {
            _ = try await setLimit.perform(["bytesPerSecond": -1])
            XCTFail("A negative speed limit is refused")
        } catch MCPFailure.invalid { }
        let limited = try await setLimit.perform(["bytesPerSecond": 2_000_000])
        XCTAssertEqual(limited["speedLimit"] as? Int, 2_000_000)
        XCTAssertEqual(backend.speedLimit, 2_000_000)
        XCTAssertEqual(app.downloads.speedLimit, 2_000_000)

        let setUnit = try mcpAction(rootNode, "setSpeedUnit")
        _ = try await setUnit.perform(["unit": "bits"])
        XCTAssertEqual(app.downloads.speedUnit, .bits)
        do {
            _ = try await setUnit.perform(["unit": "furlongs"])
            XCTFail("An unknown unit is refused")
        } catch MCPFailure.invalid { }

        // Paused waiting item: resume, not pause; it is already first, so no moveToTop.
        let pausedNode = try await app.mcpRuntime(mcpTarget(.transfer, ["2"]))
        XCTAssertFalse(mcpActionNames(pausedNode).contains("pause"))
        XCTAssertFalse(mcpActionNames(pausedNode).contains("moveToTop"))
        let resume = try mcpAction(pausedNode, "resume")
        _ = try await resume.perform([:])
        XCTAssertEqual(backend.calls, [.resume(2)])
        backend.publish { $0.waiting[0].paused = false }
        try await eventually { app.downloads.waiting.first?.paused == false }
        do {
            _ = try await resume.perform([:])
            XCTFail("Resuming a transfer that is no longer paused is refused")
        } catch MCPFailure.unavailable { }

        // A launching Transfer has no pause or reorder controls, only cancel.
        let launchingNode = try await app.mcpRuntime(mcpTarget(.transfer, ["3"]))
        XCTAssertEqual(mcpActionNames(launchingNode), ["cancel"])
        let cancelLaunching = try mcpAction(launchingNode, "cancel")
        _ = try await cancelLaunching.perform([:])
        XCTAssertEqual(backend.calls.last, .remove(3))

        // A later waiting item may move to the top or pause.
        let waitingNode = try await app.mcpRuntime(mcpTarget(.transfer, ["4"]))
        XCTAssertTrue(mcpActionNames(waitingNode).contains("moveToTop"))
        let move = try mcpAction(waitingNode, "moveToTop")
        _ = try await move.perform([:])
        XCTAssertEqual(backend.calls.last, .moveToTop(4))

        // Pause checks the live queue: a change after the node was read is seen.
        let pause = try mcpAction(waitingNode, "pause")
        backend.publish { $0.waiting[2].paused = true }
        try await eventually { app.downloads.waiting.last?.paused == true }
        do {
            _ = try await pause.perform([:])
            XCTFail("Pausing a Transfer that became paused is refused")
        } catch MCPFailure.unavailable { }

        backend.publish { $0.waiting = [] }
        try await eventually { app.downloads.waiting.isEmpty }
        let stale = try mcpAction(waitingNode, "cancel")
        do {
            _ = try await stale.perform([:])
            XCTFail("Removing a Transfer that left the queue is refused")
        } catch MCPFailure.notFound { }
        do {
            _ = try await app.mcpRuntime(mcpTarget(.transfer, ["999"]))
            XCTFail("A Transfer not in the queue is not found")
        } catch MCPFailure.notFound { } catch {
            XCTFail("Unexpected error: \(error)")
        }
    }

    // MARK: Programs

    func testProgramCRUDArtworkLaunchAndAdmissionFollowTheProgramModel() async throws {
        let core = FakeAddedPrograms()
        core.publish {
            $0.programs = [
                .make(id: "a", title: "osu!", kind: .windows),
                .make(id: "m", title: "Native", kind: .mac),
            ]
        }
        let added = AddedProgramsModel(core: core, gameSessions: AddedGameSessions())
        let fixture = try MCPRuntimeFixture(added: added)
        defer { fixture.finish() }
        let app = fixture.app

        let rootNode = try await app.mcpRuntime(mcpTarget(.programs))
        XCTAssertEqual((rootNode.data["children"] as? [String])?.count, 2)

        let pick = try mcpAction(rootNode, "pick")
        let picked = try await pick.perform(["path": "/Games/Sample.exe"])
        XCTAssertEqual(picked["title"] as? String, "Sample")
        do {
            _ = try await pick.perform(["path": "relative/Sample.exe"])
            XCTFail("A relative path is refused")
        } catch MCPFailure.invalid { }

        let add = try mcpAction(rootNode, "add")
        let addedResult = try await add.perform(["path": "/Games/New Game.exe", "title": "New Game"])
        XCTAssertEqual(addedResult["status"] as? String, "added")
        let newID = try XCTUnwrap(addedResult["program"] as? String)
        XCTAssertNotNil(added.program(newID))

        core.failure = "backend.added.arm"
        do {
            _ = try await add.perform(["path": "/Games/Other.exe"])
            XCTFail("A refused addition is reported")
        } catch MCPFailure.unavailable { }
        XCTAssertNil(added.program("Other"))
        core.failure = nil

        // Mac application: launches, never has Windows-only actions.
        let macNode = try await app.mcpRuntime(mcpTarget(.program, ["m"]))
        XCTAssertFalse(mcpActionNames(macNode).contains("chooseProgram"))
        XCTAssertFalse(mcpActionNames(macNode).contains("setLaunchSettings"))
        let launchMac = try mcpAction(macNode, "launch")
        _ = try await launchMac.perform([:])
        XCTAssertEqual(core.launches, ["m"])
        core.publish { $0.launching = "m" }
        try await eventually { added.launching == "m" }
        let preparingNode = try await app.mcpRuntime(mcpTarget(.program, ["m"]))
        XCTAssertFalse(mcpActionNames(preparingNode).contains("launch"))
        XCTAssertTrue(mcpActionNames(preparingNode).contains("cancelLaunch"))
        let cancel = try mcpAction(preparingNode, "cancelLaunch")
        _ = try await cancel.perform([:])
        XCTAssertEqual(core.cancels, ["m"])

        // Windows program: crud, artwork, choosing a program, and refusal while busy.
        core.publish { $0.launching = nil }
        try await eventually { added.launching == nil }
        let windowsNode = try await app.mcpRuntime(mcpTarget(.program, ["a"]))
        let rename = try mcpAction(windowsNode, "rename")
        do {
            _ = try await rename.perform(["title": "   "])
            XCTFail("An empty title is refused")
        } catch MCPFailure.invalid { }
        _ = try await rename.perform(["title": "osu!lazer"])

        let setArtwork = try mcpAction(windowsNode, "setArtwork")
        do {
            _ = try await setArtwork.perform(["artwork": "cover", "path": "cover.png"])
            XCTFail("A relative artwork path is refused")
        } catch MCPFailure.invalid { }
        let artwork = try await setArtwork.perform(["artwork": "cover", "path": "/tmp/cover.png"])
        XCTAssertEqual(artwork["status"] as? String, "updated")
        let clearArtwork = try mcpAction(windowsNode, "clearArtwork")
        _ = try await clearArtwork.perform(["artwork": "hero"])

        let choose = try mcpAction(windowsNode, "chooseProgram")
        let chosen = try await choose.perform(["path": "/Games/Other.exe", "arguments": ["-windowed"]])
        XCTAssertEqual(chosen["status"] as? String, "chosen")
        let settingsAction = try mcpAction(windowsNode, "setLaunchSettings")
        do {
            _ = try await settingsAction.perform([:])
            XCTFail("No changes is refused")
        } catch MCPFailure.invalid { }

        core.publish { $0.launching = "a" }
        try await eventually { added.launching == "a" }
        let busyNode = try await app.mcpRuntime(mcpTarget(.program, ["a"]))
        XCTAssertFalse(mcpActionNames(busyNode).contains("remove"))
        XCTAssertFalse(mcpActionNames(busyNode).contains("chooseProgram"))
        core.publish { $0.launching = nil }
        try await eventually { added.launching == nil }
        let idleNode = try await app.mcpRuntime(mcpTarget(.program, ["a"]))
        let remove = try mcpAction(idleNode, "remove")
        let removed = try await remove.perform([:])
        XCTAssertEqual(removed["status"] as? String, "removed")

        do {
            _ = try await app.mcpRuntime(mcpTarget(.program, ["missing"]))
            XCTFail("A missing Added program is not found")
        } catch MCPFailure.notFound { } catch {
            XCTFail("Unexpected error: \(error)")
        }
    }

    // MARK: Sessions

    func testSessionsOfferQuitAdmissionPromptsAndSteamAnswers() async throws {
        let quitting = FakeQuitting()
        let sessions = SteamGameSessions(quitting: quitting.quitting)
        let fixture = try MCPRuntimeFixture(steamSessions: sessions)
        defer { fixture.finish() }
        let app = fixture.app
        sessions.fake.show(.steam(appID: 620, accountID: 42, id: "portal"))
        try await eventually { app.steam.gameSessions.active?.id == "portal" }

        let rootNode = try await app.mcpRuntime(mcpTarget(.sessions))
        XCTAssertTrue((rootNode.data["children"] as? [String] ?? []).contains(mcpTarget(.sessions).child(.session, "portal")))
        XCTAssertEqual(rootNode.data["runsGame"] as? Bool, true)

        let sessionNode = try await app.mcpRuntime(mcpTarget(.session, ["portal"]))
        XCTAssertEqual(sessionNode.data["storefront"] as? String, "steam")
        XCTAssertEqual(sessionNode.data["game"] as? String, "620")
        XCTAssertEqual(sessionNode.data["account"] as? String, "42")
        XCTAssertTrue(mcpActionNames(sessionNode).contains("quit"))

        let quit = try mcpAction(sessionNode, "quit")
        _ = try await quit.perform([:])
        XCTAssertEqual(sessions.fake.quits, ["portal"])
        try await eventually { sessions.quitStage == .closing }
        let closingNode = try await app.mcpRuntime(mcpTarget(.session, ["portal"]))
        XCTAssertFalse(mcpActionNames(closingNode).contains("quit"))
        XCTAssertFalse(mcpActionNames(closingNode).contains("forceQuit"))

        try await eventually { quitting.waiting == 1 }
        quitting.wake()
        try await eventually { sessions.quitStage == .forceQuit }
        let forceableNode = try await app.mcpRuntime(mcpTarget(.session, ["portal"]))
        let forceQuit = try mcpAction(forceableNode, "forceQuit")
        _ = try await forceQuit.perform([:])
        XCTAssertEqual(sessions.fake.forceQuits, ["portal"])
        try await eventually { quitting.waiting == 1 }
        quitting.wake()

        // Voile update offer: skipping a required release is refused.
        sessions.fake.publish {
            $0.active?.voileUpdate = VoileUpdateOffer(version: "v2", required: true, releases: [
                VoileReleaseNotes(version: "v2", notes: "New engine"),
            ])
        }
        try await eventually { sessions.active?.voileUpdate != nil }
        let voileNode = try await app.mcpRuntime(mcpTarget(.session, ["portal"]))
        let answerVoile = try mcpAction(voileNode, "answerVoileUpdate")
        do {
            _ = try await answerVoile.perform(["answer": "skip"])
            XCTFail("A required Voile release cannot be skipped")
        } catch MCPFailure.invalid { }
        XCTAssertTrue(sessions.fake.voileAnswers.isEmpty)
        _ = try await answerVoile.perform(["answer": "update"])
        XCTAssertEqual(sessions.fake.voileAnswers, [.update])

        // Rosetta prompt: declining reaches the sessions; installing is not
        // offered without an account model to run macOS's installer.
        sessions.fake.requireRosetta(decisionID: 7)
        try await eventually { sessions.rosettaPrompt(accountId: 42) != nil }
        let rosettaNode = try await app.mcpRuntime(mcpTarget(.session, ["portal"]))
        XCTAssertTrue(mcpActionNames(rosettaNode).contains("installRosetta"))
        let installRosetta = try mcpAction(rosettaNode, "installRosetta")
        do {
            _ = try await installRosetta.perform([:])
            XCTFail("Rosetta install without a connected account model is unavailable")
        } catch MCPFailure.unavailable { }
        let cancelRosetta = try mcpAction(rosettaNode, "cancelRosetta")
        _ = try await cancelRosetta.perform([:])
        XCTAssertEqual(sessions.fake.declines.map(\.decisionID), [7])

        // Invitations and a purchase the game waits on.
        let invite = SteamReceivedInvite(friendSteamId: 7, appId: 620, invite: .none, receivedAt: 5)
        sessions.fake.publish {
            $0.active?.receivedInvites = [invite]
            $0.active?.microTxn = SteamMicroTxn(orderId: 99, appId: 620)
        }
        try await eventually { sessions.active?.microTxn?.orderId == 99 }
        let steamNode = try await app.mcpRuntime(mcpTarget(.session, ["portal"]))
        let accept = try mcpAction(steamNode, "acceptInvite")
        let accepted = try await accept.perform(["friendSteamId": "7", "appId": 620])
        XCTAssertEqual(accepted["status"] as? String, "accepted")
        XCTAssertEqual(sessions.fake.acceptedInvites, [
            .init(session: "portal", friend: 7, invite: .none),
        ])

        let purchase = try mcpAction(steamNode, "answerPurchase")
        let paid = try await purchase.perform(["approve": true])
        XCTAssertEqual(paid["status"] as? String, "approved")
        XCTAssertEqual(sessions.fake.microTxnAnswers, [
            .init(session: "portal", orderID: 99, approve: true),
        ])
        do {
            _ = try await purchase.perform(["approve": false])
            XCTFail("An answered purchase cannot be answered again")
        } catch MCPFailure.notFound { }

        XCTAssertFalse(mcpActionNames(rootNode).contains("stopAllGames"))
    }

    // MARK: Storage

    func testStorageProposesConfirmsCancelsAndRejectsBadFolders() async throws {
        let backend = FakeGamesFolder()
        let fixture = try MCPRuntimeFixture(gamesFolder: { root in
            GamesFolderModel(library: root, backend: backend, workspace: NotificationCenter())
        })
        defer { fixture.finish() }
        let app = fixture.app
        let chosen = fixture.root.appending(path: "Chosen Games")
        try FileManager.default.createDirectory(at: chosen, withIntermediateDirectories: true)
        backend.inspection = .ready(path: chosen.appending(path: "Obelisk Games").path, games: 2, copiedBytes: 1_000)

        let rootNode = try await app.mcpRuntime(mcpTarget(.storage))
        XCTAssertTrue(rootNode.data["gamesFolder"] is MCPObject)

        let propose = try mcpAction(rootNode, "proposeFolder")
        do {
            _ = try await propose.perform(["folder": "relative"])
            XCTFail("A relative games folder path is refused")
        } catch MCPFailure.invalid { }
        let proposed = try await propose.perform(["folder": chosen.path])
        XCTAssertEqual(proposed["status"] as? String, "proposed")
        let proposal = try XCTUnwrap(proposed["proposal"] as? MCPObject)
        XCTAssertEqual(proposal["games"] as? Int, 2)
        XCTAssertEqual(proposal["canChoose"] as? Bool, true)
        XCTAssertTrue(backend.calls.isEmpty, "Nothing moves before the player confirms")

        let nodeWithProposal = try await app.mcpRuntime(mcpTarget(.storage))
        let confirm = try mcpAction(nodeWithProposal, "confirmFolderChange")
        let confirmed = try await confirm.perform([:])
        XCTAssertEqual(confirmed["status"] as? String, "confirmed")
        XCTAssertEqual(backend.calls, [.choose(chosen.path)])
        do {
            _ = try await confirm.perform([:])
            XCTFail("Confirming without a proposal is refused")
        } catch MCPFailure.unavailable { }

        // Cancelling discards a proposal.
        _ = try await propose.perform(["folder": chosen.path])
        let withProposal = try await app.mcpRuntime(mcpTarget(.storage))
        let cancel = try mcpAction(withProposal, "cancelFolderChange")
        let cancelled = try await cancel.perform([:])
        XCTAssertEqual(cancelled["status"] as? String, "cancelled")
        XCTAssertNil(app.gamesFolder.proposal)
        let unchanged = try await cancel.perform([:])
        XCTAssertEqual(unchanged["status"] as? String, "unchanged")

        // Missing or inside folders are reported, never proposed.
        backend.inspection = .inside
        do {
            _ = try await propose.perform(["folder": chosen.path])
            XCTFail("An invalid folder is refused")
        } catch MCPFailure.invalid { }
        XCTAssertNil(app.gamesFolder.proposal)

        // The default folder goes through the same proposal and confirmation.
        backend.inspection = .ready(path: chosen.appending(path: "Default").path, games: 0, copiedBytes: 0)
        let defaultProposal = try mcpAction(rootNode, "proposeDefaultFolder")
        _ = try await defaultProposal.perform([:])
        let defaultNode = try await app.mcpRuntime(mcpTarget(.storage))
        let confirmDefault = try mcpAction(defaultNode, "confirmFolderChange")
        _ = try await confirmDefault.perform([:])
        XCTAssertEqual(backend.calls.last, .chooseDefault)

        // A proposal that lacks room cannot be confirmed.
        let full = GamesFolderProposal(chosen: chosen, path: chosen.appending(path: "Obelisk Games").path,
                                       games: 4, copiedBytes: 100, volume: "Disk", availableBytes: 10,
                                       format: nil, isReadOnly: false)
        app.gamesFolder.proposal = full
        let fullNode = try await app.mcpRuntime(mcpTarget(.storage))
        let confirmFull = try mcpAction(fullNode, "confirmFolderChange")
        do {
            _ = try await confirmFull.perform([:])
            XCTFail("A folder without room is refused")
        } catch MCPFailure.invalid { }
        XCTAssertEqual(app.gamesFolder.proposal?.id, full.id)
    }

    // MARK: Runtime and updates

    func testRuntimeAndUpdatesExposeLiveSettingsAndRefuseUnavailableActions() async throws {
        let fixture = try MCPRuntimeFixture(updates: { defaults in
            AppUpdates(starts: false, defaults: defaults, keepVoileChoice: { _ in })
        })
        defer { fixture.finish() }
        let app = fixture.app

        let runtimeNode = try await app.mcpRuntime(mcpTarget(.runtime))
        let voile = try XCTUnwrap(runtimeNode.data["voile"] as? MCPObject)
        XCTAssertTrue((voile["path"] as? String)?.hasPrefix(fixture.root.path) == true)
        XCTAssertEqual(voile["installed"] as? Bool, false)
        XCTAssertEqual(runtimeNode.data["betaReleases"] as? Bool, false)
        let setBeta = try mcpAction(runtimeNode, "setBetaReleases")
        let beta = try await setBeta.perform(["enabled": true])
        XCTAssertEqual(beta["betaReleases"] as? Bool, true)
        XCTAssertTrue(app.updates.takesBetaReleases)
        XCTAssertFalse(mcpActionNames(runtimeNode).contains("endOrphanedWindowsGames"))

        let updatesNode = try await app.mcpRuntime(mcpTarget(.updates))
        XCTAssertEqual(updatesNode.data["gameUpdatesAutomatically"] as? Bool, true)
        XCTAssertEqual(updatesNode.data["takesBetaReleases"] as? Bool, true)
        XCTAssertNil(updatesNode.data["returnStanding"])

        let setGameUpdates = try mcpAction(updatesNode, "setGameUpdatesAutomatically")
        _ = try await setGameUpdates.perform(["enabled": false])
        XCTAssertFalse(app.updatesGamesAutomatically)
        XCTAssertFalse(app.steam.first.installations.updatesAutomatically)

        let setBetaUpdates = try mcpAction(updatesNode, "setBetaReleases")
        _ = try await setBetaUpdates.perform(["enabled": false])
        XCTAssertFalse(app.updates.takesBetaReleases)

        let restart = try mcpAction(updatesNode, "restart")
        do {
            _ = try await restart.perform([:])
            XCTFail("Restarting without a staged release is refused")
        } catch MCPFailure.unavailable { }
        let openDownload = try mcpAction(updatesNode, "openReleaseDownload")
        do {
            _ = try await openDownload.perform([:])
            XCTFail("Opening a download without an unreachable release is refused")
        } catch MCPFailure.unavailable { }
        let check = try mcpAction(updatesNode, "check")
        if !app.updates.canCheck {
            do {
                _ = try await check.perform([:])
                XCTFail("Checking when Sparkle cannot check is refused")
            } catch MCPFailure.unavailable { }
        }
    }

    // MARK: Overlay

    func testOverlayControlsShortcutNavigationAndHonestNoGameResult() async throws {
        let fixture = OverlayFixture()
        defer { fixture.app.overlay.hide() }
        let app = fixture.app

        let idleNode = try await app.mcpRuntime(mcpTarget(.overlay))
        XCTAssertEqual(idleNode.data["isPresented"] as? Bool, false)
        let show = try mcpAction(idleNode, "show")
        do {
            _ = try await show.perform(["view": "home"])
            XCTFail("The overlay does not show without a running game")
        } catch MCPFailure.unavailable { }
        do {
            _ = try await show.perform(["view": "history"])
            XCTFail("An unknown overlay view is refused")
        } catch MCPFailure.invalid { }

        let setShortcut = try mcpAction(idleNode, "setShortcut")
        do {
            _ = try await setShortcut.perform(["keyCode": 0, "modifiers": 0, "key": "A"])
            XCTFail("A plain key without modifiers is refused")
        } catch MCPFailure.invalid { }
        let f8 = try await setShortcut.perform(["keyCode": 100, "modifiers": 0, "key": "F8"])
        XCTAssertEqual((f8["shortcut"] as? MCPObject)?["key"] as? String, "F8")
        XCTAssertEqual(app.overlay.shortcut.key, "F8")
        let reset = try mcpAction(idleNode, "resetShortcut")
        _ = try await reset.perform([:])
        XCTAssertEqual(app.overlay.shortcut, .shiftTab)

        let openFriend = try mcpAction(idleNode, "openFriend")
        do {
            _ = try await openFriend.perform(["steamId": "not-a-number"])
            XCTFail("A bad Steam ID is refused")
        } catch MCPFailure.invalid { }
        let openWeb = try mcpAction(idleNode, "openWebPage")
        do {
            _ = try await openWeb.perform(["url": "file:///etc/passwd"])
            XCTFail("Only http and https pages open in the overlay")
        } catch MCPFailure.invalid { }

        fixture.steamSessions.fake.show(.steam(appID: 620, id: "portal"))
        try await eventually { app.overlay.session != nil }
        let gameNode = try await app.mcpRuntime(mcpTarget(.overlay))
        XCTAssertEqual((gameNode.data["session"] as? MCPObject)?["id"] as? String, "portal")
        let showGame = try mcpAction(gameNode, "show")
        let shown = try await showGame.perform(["view": "achievements"])
        XCTAssertEqual(shown["status"] as? String, "presented")
        XCTAssertTrue(app.overlay.isPresented)
        XCTAssertEqual(app.overlay.request, .achievements)

        let back = try mcpAction(gameNode, "back")
        let backed = try await back.perform([:])
        XCTAssertEqual(backed["status"] as? String, "navigated")
        XCTAssertEqual(app.overlay.request, .home)

        let hide = try mcpAction(gameNode, "hide")
        let hidden = try await hide.perform([:])
        XCTAssertEqual(hidden["status"] as? String, "hidden")
        XCTAssertFalse(app.overlay.isPresented)

        let toggle = try mcpAction(gameNode, "toggle")
        let toggled = try await toggle.perform([:])
        XCTAssertEqual(toggled["status"] as? String, "presented")
        XCTAssertTrue(app.overlay.isPresented)
        _ = try await toggle.perform([:])
        XCTAssertFalse(app.overlay.isPresented)
    }

    // MARK: Diagnostics and support

    func testDiagnosticsSupportAndBugReportSendReturnSubstantiveResults() async throws {
        let fixture = try MCPRuntimeFixture(support: { defaults in
            SupportModel(defaults: defaults, stars: { 12 }, members: { 34 })
        })
        defer { fixture.finish() }
        let app = fixture.app

        let node = try await app.mcpRuntime(mcpTarget(.diagnostics))
        XCTAssertEqual(node.data["version"] as? String, AppIdentity.version)
        XCTAssertNotNil(node.data["mac"] as? MCPObject)
        let supportData = try XCTUnwrap(node.data["support"] as? MCPObject)
        XCTAssertEqual(supportData["isPresented"] as? Bool, false)

        let openSupport = try mcpAction(node, "openSupport")
        let opened = try await openSupport.perform([:])
        XCTAssertEqual(opened["status"] as? String, "presented")
        XCTAssertTrue(app.support.isPresented)
        try await eventually { app.support.stars == 12 && app.support.members == 34 }
        let closeSupport = try mcpAction(node, "closeSupport")
        _ = try await closeSupport.perform([:])
        XCTAssertFalse(app.support.isPresented)

        let readLog = try mcpAction(node, "readLog")
        do {
            _ = try await readLog.perform(["file": "  "])
            XCTFail("An empty diagnostic file name is refused")
        } catch MCPFailure.invalid { }

        let sources = BugReportSources(
            diagnostics: { _, _ in [] },
            crashReports: fixture.root.appending(path: "Crashes"),
            process: "ObeliskTests",
            home: "/Users/tester",
            unifiedLog: { "redacted test log" },
            voile: { nil }
        )
        let sent = BugReportModel(
            subject: .app, sources: sources, mac: MacHardware(chip: "ARM", model: "Mac15,1", macOSVersion: "27.0"),
            post: { request in
                let response = HTTPURLResponse(url: request.url ?? BugReportPayload.endpoint,
                                               statusCode: 201, httpVersion: "HTTP/1.1", headerFields: nil)!
                return (Data(#"{"code":"OB-42"}"#.utf8), response)
            }
        )
        app.bugReport = sent
        let send = try mcpAction(node, "sendBugReport")
        let result = try await send.perform(["description": "Overlay closes early", "attachLogs": true])
        XCTAssertEqual(result["status"] as? String, "sent")
        XCTAssertEqual(result["code"] as? String, "OB-42")
        XCTAssertTrue((result["issue"] as? String)?.contains("report-code=OB-42") == true)
        XCTAssertEqual(sent.phase, .sent(code: "OB-42"))
        let afterSent = try await app.mcpRuntime(mcpTarget(.diagnostics))
        let reportData = try XCTUnwrap(afterSent.data["bugReport"] as? MCPObject)
        XCTAssertEqual(reportData["phase"] as? String, "sent")
        XCTAssertEqual(reportData["code"] as? String, "OB-42")

        do {
            _ = try await send.perform(["description": "   "])
            XCTFail("An empty bug report description is refused")
        } catch MCPFailure.invalid { }

        let refused = BugReportModel(
            subject: .app, sources: sources, mac: MacHardware(chip: "ARM", model: "Mac15,1", macOSVersion: "27.0"),
            post: { request in
                let response = HTTPURLResponse(url: request.url ?? BugReportPayload.endpoint,
                                               statusCode: 429, httpVersion: "HTTP/1.1", headerFields: nil)!
                return (Data(), response)
            }
        )
        app.bugReport = refused
        do {
            _ = try await send.perform(["description": "Another failure"])
            XCTFail("A rate-limited report is reported as failed")
        } catch MCPFailure.unavailable { }
        XCTAssertEqual(refused.phase, .failed(tooMany: true))
    }
}
