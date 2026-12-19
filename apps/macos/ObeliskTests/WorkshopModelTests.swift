import Foundation
import XCTest
@testable import Obelisk

@MainActor
final class WorkshopModelTests: XCTestCase {
    private let appId: UInt32 = 1206560
    private let fileId: UInt64 = 9001

    private func temporaryRoot() -> URL {
        FileManager.default.temporaryDirectory.appending(path: "WorkshopTests-\(UUID().uuidString)")
    }

    private func item(_ fileId: UInt64, revision: String = "v1", title: String = "Sample",
                      subscribed: Bool = true, appId: UInt32? = nil, size: UInt64 = 1024) -> WorkshopItemRecord {
        WorkshopItemRecord(fileId: fileId, appId: appId ?? self.appId, title: title,
                           description: "Description of \(title)", previewUrl: "", revision: revision,
                           size: size, subscribed: subscribed)
    }

    private func makeModel(_ root: URL, _ service: FakeWorkshopService, account: String = "A") -> WorkshopModel {
        let model = WorkshopModel(directory: root)
        model.bind(service: service, account: account)
        model.prepare(appId: appId)
        return model
    }

    private func firstDownload(_ service: FakeWorkshopService) async throws -> FakeWorkshopService.DownloadCall {
        let calls = await service.downloadCalls()
        return try XCTUnwrap(calls.first)
    }

    private func lastDownload(_ service: FakeWorkshopService) async throws -> FakeWorkshopService.DownloadCall {
        let calls = await service.downloadCalls()
        return try XCTUnwrap(calls.last)
    }

    private func contentFiles(in root: URL, account: String = "A", appId: UInt32? = nil,
                              fileId: UInt64? = nil) -> [URL] {
        let base = root.appending(path: "Workshop/steam/\(account)/\(appId ?? self.appId)",
                                  directoryHint: .isDirectory)
        let directory = fileId.map {
            base.appending(path: "content/\($0)", directoryHint: .isDirectory)
        } ?? base.appending(path: "content", directoryHint: .isDirectory)
        guard let enumerator = FileManager.default.enumerator(at: directory, includingPropertiesForKeys: nil) else {
            return []
        }
        var files: [URL] = []
        for case let url as URL in enumerator where url.pathExtension == "txt" {
            files.append(url)
        }
        return files
    }

    // MARK: Subscribe and ready

    func testSubscribeConfirmsRevisionWithoutMarkingReady() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)

        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).status, .notSubscribed)
        let state = try await model.subscribe(appId: appId, fileId: fileId)
        XCTAssertTrue(state.subscribed)
        XCTAssertEqual(state.wantedRevision, "v1")
        XCTAssertNil(state.readyRevision)
        XCTAssertFalse(state.isReady)
        XCTAssertEqual(state.status, .subscribed)
        let downloadCount = await service.downloadCount()
        XCTAssertEqual(downloadCount, 0, "Subscribing alone does not download")

        let entries = model.subscriptions(appId: appId)
        XCTAssertEqual(entries.map(\.fileId), [fileId])
        XCTAssertEqual(entries.first?.title, "Sample")
    }

    func testDownloadStagesIntoUniqueEmptyDirectoryAndPublishesAcrossRestart() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)

        let queued = try model.download(appId: appId, fileId: fileId)
        XCTAssertEqual(queued.status, .downloading)
        try await eventually { await service.downloadCount() == 1 }
        let calls = await service.downloadCalls()
        let call = try XCTUnwrap(calls.first)
        XCTAssertEqual(call.revision, "v1")
        XCTAssertTrue(call.stagingWasEmpty, "Each job gets a unique empty staging directory")
        XCTAssertTrue(call.directory.contains("/Workshop/steam/A/\(appId)/staging/\(fileId)/"))

        await service.completeDownload(id: call.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }
        let ready = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(ready.readyRevision, "v1")
        XCTAssertTrue(ready.isReady)
        XCTAssertTrue(ready.hasReadyContent)
        XCTAssertNil(ready.failure)
        XCTAssertEqual(contentFiles(in: root).count, 1)
        XCTAssertFalse(FileManager.default.fileExists(atPath: call.directory),
                       "The staging directory moves into the published version")

        // A new process reads the same account/game manifest and ready content.
        let restarted = makeModel(root, FakeWorkshopService())
        let restored = restarted.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(restored.status, .ready)
        XCTAssertEqual(restored.readyRevision, "v1")
        XCTAssertEqual(restored.wantedRevision, "v1")
        XCTAssertEqual(restarted.subscriptions(appId: appId).first?.title, "Sample")

        // Account, game and file are isolated from one another.
        let peer = WorkshopModel(directory: root)
        peer.bind(service: FakeWorkshopService(), account: "B")
        peer.prepare(appId: appId)
        XCTAssertEqual(peer.contentState(appId: appId, fileId: fileId).status, .notSubscribed)
        let otherGame = WorkshopModel(directory: root)
        otherGame.bind(service: FakeWorkshopService(), account: "A")
        otherGame.prepare(appId: 440)
        XCTAssertEqual(otherGame.contentState(appId: 440, fileId: fileId).status, .notSubscribed)
        XCTAssertEqual(restarted.contentState(appId: appId, fileId: fileId + 1).status, .notSubscribed)
        XCTAssertEqual(contentFiles(in: root, account: "B").count, 0)
    }

    func testConcurrentItemsUseSeparateStagingDirectories() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let secondFile: UInt64 = 9002
        let service = FakeWorkshopService()
        await service.setSubscriptionPages(appId: appId, pages: [
            1: [item(fileId, revision: "v1", title: "One"), item(secondFile, revision: "v1", title: "Two")],
        ])
        let model = makeModel(root, service)
        _ = try await model.syncSubscriptions(appId: appId)
        XCTAssertEqual(model.subscriptions(appId: appId).map(\.fileId), [fileId, secondFile])

        try model.download(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: secondFile)
        try await eventually { await service.downloadCount() == 2 }
        let calls = await service.downloadCalls()
        XCTAssertEqual(Set(calls.map(\.directory)).count, 2)
        XCTAssertTrue(calls.allSatisfy(\.stagingWasEmpty))
        for call in calls {
            await service.completeDownload(id: call.id, success: true)
        }
        try await eventually {
            model.contentState(appId: appId, fileId: fileId).isReady
                && model.contentState(appId: appId, fileId: secondFile).isReady
        }
        XCTAssertEqual(contentFiles(in: root, fileId: fileId).count, 1)
        XCTAssertEqual(contentFiles(in: root, fileId: secondFile).count, 1)
    }

    // MARK: Updates, failures and retry

    func testFailedUpdateKeepsReadyVersionAndRetryUsesNewJob() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 1 }
        let first = try await firstDownload(service)
        await service.completeDownload(id: first.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }

        await service.setSubscriptionPages(appId: appId, pages: [1: [item(fileId, revision: "v2")]])
        _ = try await model.syncSubscriptions(appId: appId)
        let offered = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(offered.status, .updateAvailable)
        XCTAssertEqual(offered.wantedRevision, "v2")
        XCTAssertEqual(offered.readyRevision, "v1")
        XCTAssertTrue(offered.hasReadyContent)
        XCTAssertFalse(offered.isReady)

        _ = try model.update(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 2 }
        let update = try await lastDownload(service)
        XCTAssertEqual(update.revision, "v2")
        await service.completeDownload(id: update.id, success: false)

        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .updateFailed }
        let failed = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(failed.readyRevision, "v1", "The ready version survives a failed update")
        XCTAssertTrue(failed.hasReadyContent)
        XCTAssertFalse(failed.isReady)
        XCTAssertEqual(failed.failure?.revision, "v2")
        XCTAssertEqual(contentFiles(in: root, fileId: fileId).count, 1)
        XCTAssertFalse(FileManager.default.fileExists(atPath: update.directory),
                       "Failed staging is removed")

        _ = try model.retry(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 3 }
        let retry = try await lastDownload(service)
        XCTAssertNotEqual(retry.id, update.id)
        XCTAssertEqual(retry.revision, "v2")
        XCTAssertTrue(retry.stagingWasEmpty)
        let retrying = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(retrying.status, .downloading)
        XCTAssertEqual(retrying.readyRevision, "v1", "Old version stays until the new one publishes")

        await service.completeDownload(id: retry.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }
        let updated = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(updated.readyRevision, "v2")
        XCTAssertNil(updated.failure)
        XCTAssertEqual(contentFiles(in: root, fileId: fileId).count, 1)
    }

    func testSameRevisionRefreshDoesNotInterruptTransfer() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 1 }
        let call = try await firstDownload(service)

        await service.setSubscriptionPages(appId: appId, pages: [1: [item(fileId, revision: "v1")]])
        _ = try await model.syncSubscriptions(appId: appId)
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).status, .downloading)

        await service.completeDownload(id: call.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).readyRevision, "v1")
    }

    func testNewerRevisionInvalidatesInFlightJobAndItsLateResult() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 1 }
        let first = try await firstDownload(service)
        await service.completeDownload(id: first.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }

        await service.setSubscriptionPages(appId: appId, pages: [1: [item(fileId, revision: "v2")]])
        _ = try await model.syncSubscriptions(appId: appId)
        _ = try model.update(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 2 }
        let second = try await lastDownload(service)
        XCTAssertEqual(second.revision, "v2")

        // Steam publishes v3 while v2 downloads: v2 is no longer the target.
        await service.setSubscriptionPages(appId: appId, pages: [1: [item(fileId, revision: "v3")]])
        _ = try await model.syncSubscriptions(appId: appId)
        let superseded = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(superseded.wantedRevision, "v3")
        XCTAssertEqual(superseded.readyRevision, "v1")
        XCTAssertEqual(superseded.status, .updateAvailable)
        XCTAssertFalse(superseded.isDownloading)

        await service.completeDownload(id: second.id, success: true)
        try await Task.sleep(for: .milliseconds(30))
        let afterLate = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(afterLate.readyRevision, "v1", "The superseded job does not publish")
        XCTAssertEqual(afterLate.wantedRevision, "v3")
        XCTAssertFalse(FileManager.default.fileExists(atPath: second.directory))

        _ = try model.update(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 3 }
        let third = try await lastDownload(service)
        XCTAssertEqual(third.revision, "v3")
        await service.completeDownload(id: third.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).readyRevision, "v3")
        XCTAssertEqual(contentFiles(in: root, fileId: fileId).count, 1)
    }

    func testPublishFailurePreservesReadyAndFailurePersistsForRetry() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 1 }
        let first = try await firstDownload(service)
        await service.completeDownload(id: first.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }

        await service.setSubscriptionPages(appId: appId, pages: [1: [item(fileId, revision: "v2")]])
        _ = try await model.syncSubscriptions(appId: appId)
        _ = try model.update(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 2 }
        let second = try await lastDownload(service)
        // Even though Steam reports success, a missing staging directory must not publish.
        await service.completeDownload(id: second.id, success: true, removeDirectory: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .updateFailed }
        let failed = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(failed.readyRevision, "v1")
        XCTAssertEqual(failed.failure?.revision, "v2")
        XCTAssertEqual(contentFiles(in: root, fileId: fileId).count, 1)

        // Restart: the failure and old ready version survive, so retry is still offered.
        let restartedService = FakeWorkshopService()
        let restarted = makeModel(root, restartedService)
        let restored = restarted.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(restored.status, .updateFailed)
        XCTAssertEqual(restored.readyRevision, "v1")
        XCTAssertEqual(restored.wantedRevision, "v2")
        _ = try restarted.retry(appId: appId, fileId: fileId)
        try await eventually { await restartedService.downloadCount() == 1 }
        let retry = try await firstDownload(restartedService)
        XCTAssertEqual(retry.revision, "v2")
        XCTAssertTrue(retry.stagingWasEmpty)
        await restartedService.completeDownload(id: retry.id, success: true)
        try await eventually { restarted.contentState(appId: appId, fileId: fileId).status == .ready }
        XCTAssertEqual(restarted.contentState(appId: appId, fileId: fileId).readyRevision, "v2")
    }

    // MARK: Stale subscriptions and identity

    func testLateSuccessAfterUnsubscribePublishesNothing() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 1 }
        let stale = try await firstDownload(service)

        _ = try await model.unsubscribe(appId: appId, fileId: fileId)
        await service.completeDownload(id: stale.id, success: true)
        try await Task.sleep(for: .milliseconds(30))
        let state = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(state.status, .notSubscribed)
        XCTAssertNil(state.readyRevision)
        XCTAssertFalse(state.subscribed)
        XCTAssertFalse(FileManager.default.fileExists(atPath: stale.directory))
        XCTAssertTrue(contentFiles(in: root, fileId: fileId).isEmpty)
        let restarted = makeModel(root, FakeWorkshopService())
        XCTAssertEqual(restarted.contentState(appId: appId, fileId: fileId).status, .notSubscribed)
        XCTAssertTrue(restarted.subscriptions(appId: appId).isEmpty)
    }

    func testUnsubscribeAndResubscribeIgnoreStaleJobs() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 1 }
        let stale = try await firstDownload(service)

        _ = try await model.unsubscribe(appId: appId, fileId: fileId)
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).status, .notSubscribed)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 2 }
        let current = try await lastDownload(service)
        XCTAssertNotEqual(current.id, stale.id)
        XCTAssertTrue(current.stagingWasEmpty)

        // The job from before unsubscribe/resubscribe finishes first and must be ignored.
        await service.completeDownload(id: stale.id, success: true)
        try await Task.sleep(for: .milliseconds(30))
        let waiting = model.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(waiting.status, .downloading)
        XCTAssertNil(waiting.readyRevision, "The stale job must not publish")
        XCTAssertFalse(FileManager.default.fileExists(atPath: stale.directory))

        await service.completeDownload(id: current.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).readyRevision, "v1")
        XCTAssertEqual(contentFiles(in: root, fileId: fileId).count, 1)
    }

    func testSignOutAndAccountChangeDiscardInFlightResults() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let serviceA = FakeWorkshopService()
        await serviceA.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, serviceA, account: "A")
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await serviceA.downloadCount() == 1 }
        let jobA = try await firstDownload(serviceA)

        let serviceB = FakeWorkshopService()
        await serviceB.setSubscribeResult(item(fileId, revision: "v1", title: "Peer"))
        model.bind(service: serviceB, account: "B")
        model.prepare(appId: appId)
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).status, .notSubscribed)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await serviceB.downloadCount() == 1 }
        let jobB = try await firstDownload(serviceB)
        XCTAssertTrue(jobB.directory.contains("/Workshop/steam/B/\(appId)/staging/\(fileId)/"))

        // Account A's late success arrives while B is downloading.
        await serviceA.completeDownload(id: jobA.id, success: true)
        try await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).status, .downloading)
        XCTAssertNil(model.contentState(appId: appId, fileId: fileId).readyRevision)
        XCTAssertFalse(FileManager.default.fileExists(atPath: jobA.directory))
        XCTAssertEqual(contentFiles(in: root, account: "A").count, 0,
                       "The old account's late result publishes nothing")

        await serviceB.completeDownload(id: jobB.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }
        XCTAssertEqual(contentFiles(in: root, account: "B").count, 1)
        XCTAssertEqual(contentFiles(in: root, account: "A").count, 0)

        model.invalidateIdentity()
        XCTAssertFalse(model.isBound)
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).status, .notSubscribed)
        // A comes back in a new process-like state: it never published, B stays ready.
        let again = makeModel(root, FakeWorkshopService(), account: "A")
        XCTAssertEqual(again.contentState(appId: appId, fileId: fileId).status, .subscribed)
        let peer = makeModel(root, FakeWorkshopService(), account: "B")
        XCTAssertEqual(peer.contentState(appId: appId, fileId: fileId).status, .ready)
        XCTAssertEqual(contentFiles(in: root, account: "B").count, 1)
    }

    func testOtherAccountUnsubscribeLeavesReadyContent() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let serviceA = FakeWorkshopService()
        await serviceA.setSubscribeResult(item(fileId, revision: "v1"))
        let modelA = makeModel(root, serviceA, account: "A")
        _ = try await modelA.subscribe(appId: appId, fileId: fileId)
        try modelA.download(appId: appId, fileId: fileId)
        try await eventually { await serviceA.downloadCount() == 1 }
        let jobA = try await firstDownload(serviceA)
        await serviceA.completeDownload(id: jobA.id, success: true)
        try await eventually { modelA.contentState(appId: appId, fileId: fileId).status == .ready }

        let serviceB = FakeWorkshopService()
        await serviceB.setSubscribeResult(item(fileId, revision: "v1"))
        let modelB = makeModel(root, serviceB, account: "B")
        _ = try await modelB.subscribe(appId: appId, fileId: fileId)
        try modelB.download(appId: appId, fileId: fileId)
        try await eventually { await serviceB.downloadCount() == 1 }
        let jobB = try await firstDownload(serviceB)
        await serviceB.completeDownload(id: jobB.id, success: true)
        try await eventually { modelB.contentState(appId: appId, fileId: fileId).status == .ready }

        _ = try await modelB.unsubscribe(appId: appId, fileId: fileId)
        XCTAssertEqual(modelB.contentState(appId: appId, fileId: fileId).status, .notSubscribed)
        XCTAssertEqual(modelA.contentState(appId: appId, fileId: fileId).status, .ready)
        XCTAssertEqual(contentFiles(in: root, account: "A", fileId: fileId).count, 1)
        XCTAssertEqual(contentFiles(in: root, account: "B", fileId: fileId).count, 0)
    }

    // MARK: Authoritative subscriptions and persistence

    func testAuthoritativeSyncPagesAndReconciles() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let secondFile: UInt64 = 9002
        let thirdFile: UInt64 = 9003
        let removedFile: UInt64 = 9004
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1", title: "One"))
        await service.setSubscribeResult(item(secondFile, revision: "v1", title: "Two"))
        await service.setSubscribeResult(item(removedFile, revision: "v1", title: "Removed"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        _ = try await model.subscribe(appId: appId, fileId: secondFile)
        _ = try await model.subscribe(appId: appId, fileId: removedFile)

        await service.setSubscriptionPages(appId: appId, pages: [
            1: [item(fileId, revision: "v1", title: "One"), item(secondFile, revision: "v2", title: "Two")],
            2: [item(thirdFile, revision: "v9", title: "Three")],
        ])
        let remote = try await model.syncSubscriptions(appId: appId)
        XCTAssertEqual(Set(remote.map(\.fileId)), [fileId, secondFile, thirdFile])

        let entries = model.subscriptions(appId: appId)
        XCTAssertEqual(Set(entries.map(\.fileId)), [fileId, secondFile, thirdFile])
        XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).wantedRevision, "v1")
        XCTAssertEqual(model.contentState(appId: appId, fileId: secondFile).wantedRevision, "v2")
        XCTAssertEqual(model.contentState(appId: appId, fileId: thirdFile).wantedRevision, "v9")
        XCTAssertEqual(model.contentState(appId: appId, fileId: removedFile).status, .notSubscribed)
        XCTAssertEqual(entries.first { $0.fileId == thirdFile }?.title, "Three")
        let pages = await service.requestedSubscriptionPages()
        XCTAssertEqual(pages, [1, 2, 3], "Every page is read until Steam returns an empty one")
    }

    func testOrphanStagingIsRemovedAfterRestartAndUpdateResumes() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        let model = makeModel(root, service)
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        try model.download(appId: appId, fileId: fileId)
        try await eventually { await service.downloadCount() == 1 }
        let first = try await firstDownload(service)
        await service.completeDownload(id: first.id, success: true)
        try await eventually { model.contentState(appId: appId, fileId: fileId).status == .ready }

        await service.setSubscriptionPages(appId: appId, pages: [1: [item(fileId, revision: "v2")]])
        _ = try await model.syncSubscriptions(appId: appId)

        // Staging left by an interrupted launch is cleared when the game loads.
        let orphan = root.appending(path: "Workshop/steam/A/\(appId)/staging/\(fileId)/orphan",
                                    directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: orphan, withIntermediateDirectories: true)
        try Data("partial".utf8).write(to: orphan.appending(path: "partial.txt"))

        let restartedService = FakeWorkshopService()
        let restarted = makeModel(root, restartedService)
        XCTAssertFalse(FileManager.default.fileExists(atPath: orphan.path))
        let state = restarted.contentState(appId: appId, fileId: fileId)
        XCTAssertEqual(state.status, .updateAvailable)
        XCTAssertEqual(state.readyRevision, "v1")
        XCTAssertEqual(state.wantedRevision, "v2")
        _ = try restarted.update(appId: appId, fileId: fileId)
        try await eventually { await restartedService.downloadCount() == 1 }
        let resume = try await firstDownload(restartedService)
        XCTAssertTrue(resume.stagingWasEmpty)
        XCTAssertEqual(resume.revision, "v2")
        await restartedService.completeDownload(id: resume.id, success: true)
        try await eventually { restarted.contentState(appId: appId, fileId: fileId).status == .ready }
        XCTAssertEqual(restarted.contentState(appId: appId, fileId: fileId).readyRevision, "v2")
    }

    func testFailedSteamCallsKeepConfirmedState() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setSubscribeFailure(fileId, "subscribe failed")
        let model = makeModel(root, service)
        do {
            _ = try await model.subscribe(appId: appId, fileId: fileId)
            XCTFail("A failed Steam confirmation must not subscribe locally")
        } catch {
            XCTAssertEqual(model.contentState(appId: appId, fileId: fileId).status, .notSubscribed)
            XCTAssertNotNil(model.actionError(appId: appId, fileId: fileId))
        }

        await service.setSubscribeFailure(fileId, nil)
        await service.setSubscribeResult(item(fileId, revision: "v1"))
        _ = try await model.subscribe(appId: appId, fileId: fileId)
        await service.setUnsubscribeFailure(fileId, "unsubscribe failed")
        do {
            _ = try await model.unsubscribe(appId: appId, fileId: fileId)
            XCTFail("A failed Steam unsubscribe must not remove local subscription")
        } catch {
            let state = model.contentState(appId: appId, fileId: fileId)
            XCTAssertTrue(state.subscribed)
            XCTAssertEqual(state.wantedRevision, "v1")
            XCTAssertNotNil(model.actionError(appId: appId, fileId: fileId))
        }
    }

    func testSearchRejectsStalePageResults() async throws {
        let root = temporaryRoot()
        defer { try? FileManager.default.removeItem(at: root) }
        let service = FakeWorkshopService()
        await service.setItemPages(appId: appId, pages: [
            1: [item(fileId, revision: "v1", title: "Map One")],
            2: [item(fileId + 1, revision: "v1", title: "Map Two")],
        ])
        let model = makeModel(root, service)
        await model.search(appId: appId, query: "map", page: 1)
        XCTAssertEqual(model.browseState(appId: appId).items.map(\.fileId), [fileId])
        XCTAssertEqual(model.browseState(appId: appId).page, 1)
        XCTAssertNil(model.browseState(appId: appId).error)

        await model.search(appId: appId, query: "map", page: 2)
        XCTAssertEqual(model.browseState(appId: appId).items.map(\.fileId), [fileId + 1])
        XCTAssertEqual(model.browseState(appId: appId).page, 2)

        // A search that returns nothing keeps the page and finishes loading.
        await model.search(appId: appId, query: "map", page: 3)
        XCTAssertTrue(model.browseState(appId: appId).items.isEmpty)
        XCTAssertFalse(model.browseState(appId: appId).isLoading)
    }
}

// MARK: Fake Steam Workshop service

private enum FakeWorkshopFailure: Error, LocalizedError {
    case failed(String)
    var errorDescription: String? {
        switch self { case .failed(let message): message }
    }
}

private actor FakeWorkshopService: WorkshopService {
    struct DownloadCall: Sendable, Equatable {
        let id: Int
        let appId: UInt32
        let fileId: UInt64
        let revision: String
        let directory: String
        let stagingWasEmpty: Bool
    }

    private var itemsByFile: [UInt64: WorkshopItemRecord] = [:]
    private var itemPages: [UInt32: [UInt32: [WorkshopItemRecord]]] = [:]
    private var subscriptionPages: [UInt32: [UInt32: [WorkshopItemRecord]]] = [:]
    private var subscribeResults: [UInt64: WorkshopItemRecord] = [:]
    private var subscribeFailures: [UInt64: String] = [:]
    private var unsubscribeFailures: [UInt64: String] = [:]
    private var nextDownloadID = 1
    private var downloads: [DownloadCall] = []
    private var pending: [Int: CheckedContinuation<Void, Error>] = [:]
    private var requestedSubscriptionPageList: [UInt32] = []

    func setItemPages(appId: UInt32, pages: [UInt32: [WorkshopItemRecord]]) {
        itemPages[appId] = pages
    }

    func setSubscriptionPages(appId: UInt32, pages: [UInt32: [WorkshopItemRecord]]) {
        subscriptionPages[appId] = pages
    }

    func setSubscribeResult(_ item: WorkshopItemRecord) {
        subscribeResults[item.fileId] = item
        itemsByFile[item.fileId] = item
    }

    func setSubscribeFailure(_ fileId: UInt64?, _ message: String?) {
        if let fileId { subscribeFailures[fileId] = message }
    }

    func setUnsubscribeFailure(_ fileId: UInt64, _ message: String?) {
        unsubscribeFailures[fileId] = message
    }

    func downloadCount() -> Int { downloads.count }
    func downloadCalls() -> [DownloadCall] { downloads }
    func requestedSubscriptionPages() -> [UInt32] { requestedSubscriptionPageList }

    func completeDownload(id: Int, success: Bool, removeDirectory: Bool = false) {
        guard let call = downloads.first(where: { $0.id == id }),
              let continuation = pending.removeValue(forKey: id) else { return }
        let directory = URL(fileURLWithPath: call.directory, isDirectory: true)
        if removeDirectory {
            try? FileManager.default.removeItem(at: directory)
        } else if success {
            try? Data("content-\(call.revision)".utf8).write(to: directory.appending(path: "mod.txt"))
        } else {
            try? Data("partial".utf8).write(to: directory.appending(path: "partial.txt"))
        }
        continuation.resume(with: success ? .success(()) : .failure(FakeWorkshopFailure.failed("download failed")))
    }

    func items(appId: UInt32, query: String, page: UInt32) async throws -> [WorkshopItemRecord] {
        let records = itemPages[appId]?[page] ?? []
        guard !query.isEmpty else { return records }
        let needle = query.lowercased()
        return records.filter {
            $0.title.lowercased().contains(needle) || $0.description.lowercased().contains(needle)
        }
    }

    func item(appId: UInt32, fileId: UInt64) async throws -> WorkshopItemRecord {
        guard let item = itemsByFile[fileId] ?? subscribeResults[fileId] else {
            throw FakeWorkshopFailure.failed("missing item")
        }
        return item
    }

    func subscriptions(appId: UInt32, page: UInt32) async throws -> [WorkshopItemRecord] {
        requestedSubscriptionPageList.append(page)
        return subscriptionPages[appId]?[page] ?? []
    }

    func subscribe(appId: UInt32, fileId: UInt64) async throws -> WorkshopItemRecord {
        if let message = subscribeFailures[fileId] { throw FakeWorkshopFailure.failed(message) }
        if var item = subscribeResults[fileId] ?? itemsByFile[fileId] {
            item = item.withSubscribed(true)
            subscribeResults[fileId] = item
            itemsByFile[fileId] = item
            return item
        }
        throw FakeWorkshopFailure.failed("missing item")
    }

    func unsubscribe(appId: UInt32, fileId: UInt64) async throws {
        if let message = unsubscribeFailures[fileId] { throw FakeWorkshopFailure.failed(message) }
    }

    func download(appId: UInt32, fileId: UInt64, revision: String, directory: String) async throws {
        var isDirectory: ObjCBool = false
        let exists = FileManager.default.fileExists(atPath: directory, isDirectory: &isDirectory)
        let contents = (try? FileManager.default.contentsOfDirectory(atPath: directory)) ?? []
        let id = nextDownloadID
        nextDownloadID += 1
        downloads.append(DownloadCall(id: id, appId: appId, fileId: fileId, revision: revision,
                                      directory: directory,
                                      stagingWasEmpty: exists && isDirectory.boolValue && contents.isEmpty))
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            pending[id] = continuation
        }
    }
}
