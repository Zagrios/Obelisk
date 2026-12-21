import Foundation
import Observation

/// A failed download of one revision. The previous ready revision, if any,
/// stays in place.
struct WorkshopDownloadFailure: Codable, Equatable, Sendable {
    let revision: String
    let message: String
}

/// What one account can do with one Workshop item now.
struct WorkshopContentState: Equatable, Sendable {
    enum Status: String, Sendable {
        case notSubscribed
        case subscribed
        case downloading
        case ready
        case updateAvailable
        case updateFailed
        case downloadFailed
    }

    let fileId: UInt64
    let subscribed: Bool
    let wantedRevision: String?
    let readyRevision: String?
    let isReady: Bool
    let hasReadyContent: Bool
    let isDownloading: Bool
    let failure: WorkshopDownloadFailure?
    let status: Status
}

/// One subscription with its local content state, for the window.
struct WorkshopSubscriptionEntry: Identifiable, Equatable, Sendable {
    let fileId: UInt64
    let title: String
    let previewUrl: String
    let sizeBytes: UInt64?
    let content: WorkshopContentState

    var id: UInt64 { fileId }
}

/// The Steam Workshop for the signed-in Steam account of one `SteamModel`.
///
/// Steam confirms subscriptions and revisions. Obelisk stages each download
/// in a unique empty directory and publishes it only when the job and revision
/// are still current; a newer revision, unsubscribe/resubscribe, failed update
/// or sign-out leaves the previous ready version alone. Content lives under
/// `Workshop/steam/<account>/<app>/`, isolated by account, game and item.
@MainActor
@Observable
final class WorkshopModel {
    struct Subscription: Codable, Equatable {
        var wantedRevision: String
        var readyRevision: String?
        var readyPath: String?
        var failure: WorkshopDownloadFailure?
        var title: String?
        var previewUrl: String?
        var sizeBytes: UInt64?
    }

    struct Manifest: Codable {
        var formatVersion: Int
        var subscriptions: [String: Subscription]
    }

    struct Job: Equatable {
        let id: String
        let revision: String
        let stagingPath: String
    }

    struct BrowseState: Equatable {
        var query = ""
        var page: UInt32 = WorkshopModel.firstPage
        var items: [WorkshopItemRecord] = []
        var isLoading = false
        var error: String?
        var requestGeneration = 0
    }

    struct GameState {
        var records: [UInt64: Subscription] = [:]
        var jobs: [UInt64: Job] = [:]
        var busy: Set<UInt64> = []
        var actionErrors: [UInt64: String] = [:]
        var subscriptionsLoaded = false
        var isLoadingSubscriptions = false
        var subscriptionsError: String?
        var storageError: String?
        var browse = BrowseState()
        var details: [UInt64: WorkshopItemRecord] = [:]
        var detailLoading: Set<UInt64> = []
        var detailErrors: [UInt64: String] = [:]
        var subscriptionMutationGeneration = 0
        var subscriptionRefreshGeneration = 0
    }

    private enum JobOutcome: Sendable {
        case success
        case failure(String)
    }

    /// Steam's Workshop pages are one-based.
    nonisolated static let firstPage: UInt32 = 1

    @ObservationIgnored let directory: URL
    @ObservationIgnored private let files = FileManager.default
    @ObservationIgnored private var service: (any WorkshopService)?
    @ObservationIgnored private var epoch = 0
    @ObservationIgnored private var loadedGames: Set<UInt32> = []
    @ObservationIgnored private var jobTasks: [String: Task<Void, Never>] = [:]

    /// The Steam account the Workshop is bound to; nil signed out.
    private(set) var accountID: String?
    /// The per-game observable state for the signed-in account.
    private(set) var games: [UInt32: GameState] = [:]

    init(directory: URL) {
        self.directory = directory
    }

    // MARK: Binding and identity

    var isBound: Bool { service != nil && accountID != nil }

    /// Binds a newly signed-in Steam session. Any older account's in-flight
    /// results are invalidated and cannot touch this account's state.
    func bind(service: any WorkshopService, account: String) {
        if self.accountID != nil || self.service != nil { invalidateIdentity() }
        self.service = service
        self.accountID = account
    }

    /// Signing out or replacing the account. In-flight completions are stale:
    /// they clean their staging directory and publish nothing.
    func invalidateIdentity() {
        epoch += 1
        accountID = nil
        service = nil
        for task in jobTasks.values { task.cancel() }
        jobTasks.removeAll()
        games.removeAll()
        loadedGames.removeAll()
    }

    private func bound() throws -> (any WorkshopService, String, Int) {
        guard let service, let account = accountID else { throw WorkshopError.unavailable }
        return (service, account, epoch)
    }

    /// Loads persisted state for a game and clears staging left by an earlier
    /// launch. Calling it again keeps current jobs and state.
    func prepare(appId: UInt32) {
        ensureLoaded(appId)
    }

    private func ensureLoaded(_ appId: UInt32) {
        guard let account = accountID, service != nil, !loadedGames.contains(appId) else { return }
        loadedGames.insert(appId)
        let root = gameRoot(account: account, appId: appId)
        try? files.removeItem(at: root.appending(path: "staging", directoryHint: .isDirectory))
        var state = GameState()
        do {
            var records = try readManifest(gameRoot: root)
            var changed = false
            for (file, var record) in records {
                if let revision = record.readyRevision, let path = record.readyPath, !revision.isEmpty,
                   let url = containedURL(path, in: root), directoryExists(url) {
                    record.readyRevision = revision
                    record.readyPath = path
                } else if record.readyRevision != nil || record.readyPath != nil {
                    record.readyRevision = nil
                    record.readyPath = nil
                    changed = true
                }
                if record.readyRevision == record.wantedRevision {
                    if record.failure != nil { record.failure = nil; changed = true }
                } else if let failure = record.failure, failure.revision != record.wantedRevision {
                    record.failure = nil
                    changed = true
                }
                records[file] = record
            }
            state.records = records
            games[appId] = state
            if changed { try? saveManifest(appId: appId, records: records) }
        } catch {
            state.storageError = Self.message(error)
            games[appId] = state
        }
    }

    // MARK: Paths and persistence

    private func gameRoot(account: String, appId: UInt32) -> URL {
        directory
            .appending(path: "Workshop", directoryHint: .isDirectory)
            .appending(path: "steam", directoryHint: .isDirectory)
            .appending(path: Self.component(account), directoryHint: .isDirectory)
            .appending(path: String(appId), directoryHint: .isDirectory)
    }

    private static func component(_ value: String) -> String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "._-"))
        if !value.isEmpty, value != ".", value != "..", value.unicodeScalars.allSatisfy({ allowed.contains($0) }) {
            return value
        }
        return "_" + value.utf8.map { String(format: "%02x", $0) }.joined()
    }

    private func containedURL(_ relativePath: String, in root: URL) -> URL? {
        guard !relativePath.isEmpty, !relativePath.hasPrefix("/") else { return nil }
        let url = root.appending(path: relativePath).standardizedFileURL
        let rootPath = root.standardizedFileURL.path
        return url.path.hasPrefix(rootPath + "/") ? url : nil
    }

    private func directoryExists(_ url: URL) -> Bool {
        var isDirectory: ObjCBool = false
        return files.fileExists(atPath: url.path, isDirectory: &isDirectory) && isDirectory.boolValue
    }

    private func readManifest(gameRoot root: URL) throws -> [UInt64: Subscription] {
        let url = root.appending(path: "manifest.json")
        guard files.fileExists(atPath: url.path) else { return [:] }
        let manifest: Manifest
        do {
            manifest = try JSONDecoder().decode(Manifest.self, from: Data(contentsOf: url))
        } catch {
            throw WorkshopError.storage(error.localizedDescription)
        }
        guard manifest.formatVersion == 1 else {
            throw WorkshopError.storage("unsupported workshop manifest version \(manifest.formatVersion)")
        }
        var records: [UInt64: Subscription] = [:]
        for (key, subscription) in manifest.subscriptions {
            guard let fileId = UInt64(key), !subscription.wantedRevision.isEmpty else {
                throw WorkshopError.storage("invalid workshop manifest entry \(key)")
            }
            records[fileId] = subscription
        }
        return records
    }

    private func saveManifest(appId: UInt32, records: [UInt64: Subscription]) throws {
        guard let account = accountID else { throw WorkshopError.unavailable }
        let root = gameRoot(account: account, appId: appId)
        let subscriptions = Dictionary(uniqueKeysWithValues: records.map { (String($0.key), $0.value) })
        let manifest = Manifest(formatVersion: 1, subscriptions: subscriptions)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        let data = try encoder.encode(manifest)
        try files.createDirectory(at: root, withIntermediateDirectories: true)
        try data.write(to: root.appending(path: "manifest.json"), options: .atomic)
    }

    // MARK: Browsing

    /// UI browse: keeps query, page, items and request generation so a late
    /// response from an older query or account is ignored.
    func search(appId: UInt32, query: String, page: UInt32) async {
        guard let service, let account = accountID else {
            setBrowseError(appId, Self.message(WorkshopError.unavailable))
            return
        }
        ensureLoaded(appId)
        let epoch = self.epoch
        let requestedPage = max(page, Self.firstPage)
        guard var game = games[appId] else { return }
        game.browse.requestGeneration += 1
        let generation = game.browse.requestGeneration
        game.browse.query = query
        game.browse.page = requestedPage
        game.browse.isLoading = true
        game.browse.error = nil
        games[appId] = game
        do {
            let items = try await service.items(appId: appId, query: query, page: requestedPage)
            guard epoch == self.epoch, account == self.accountID,
                  var current = games[appId], current.browse.requestGeneration == generation else { return }
            current.browse.items = items
            current.browse.isLoading = false
            current.browse.error = nil
            games[appId] = current
        } catch {
            guard epoch == self.epoch, account == self.accountID,
                  var current = games[appId], current.browse.requestGeneration == generation else { return }
            current.browse.isLoading = false
            current.browse.error = Self.message(error)
            games[appId] = current
        }
    }

    /// MCP browse: same Steam query without changing the window's browse state.
    func browse(appId: UInt32, query: String, page: UInt32) async throws -> [WorkshopItemRecord] {
        let (service, account, epoch) = try bound()
        ensureLoaded(appId)
        let items = try await service.items(appId: appId, query: query, page: max(page, Self.firstPage))
        guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
        return items
    }

    private func setBrowseError(_ appId: UInt32, _ message: String) {
        guard var game = games[appId] else { return }
        game.browse.isLoading = false
        game.browse.error = message
        games[appId] = game
    }

    // MARK: Details

    func loadItem(appId: UInt32, fileId: UInt64) async {
        guard let service, let account = accountID else {
            setDetailError(appId, fileId, Self.message(WorkshopError.unavailable))
            return
        }
        ensureLoaded(appId)
        let epoch = self.epoch
        guard var game = games[appId] else { return }
        game.detailLoading.insert(fileId)
        game.detailErrors[fileId] = nil
        games[appId] = game
        do {
            let item = try await service.item(appId: appId, fileId: fileId)
            guard epoch == self.epoch, account == self.accountID, var current = games[appId] else { return }
            current.detailLoading.remove(fileId)
            current.detailErrors[fileId] = nil
            current.details[fileId] = item
            games[appId] = current
        } catch {
            guard epoch == self.epoch, account == self.accountID, var current = games[appId] else { return }
            current.detailLoading.remove(fileId)
            current.detailErrors[fileId] = Self.message(error)
            games[appId] = current
        }
    }

    /// MCP item detail: reads Steam and refreshes the cached detail.
    func item(appId: UInt32, fileId: UInt64) async throws -> WorkshopItemRecord {
        let (service, account, epoch) = try bound()
        ensureLoaded(appId)
        let item = try await service.item(appId: appId, fileId: fileId)
        guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
        if var game = games[appId] {
            game.details[fileId] = item
            game.detailErrors[fileId] = nil
            games[appId] = game
        }
        return item
    }

    private func setDetailError(_ appId: UInt32, _ fileId: UInt64, _ message: String) {
        guard var game = games[appId] else { return }
        game.detailLoading.remove(fileId)
        game.detailErrors[fileId] = message
        games[appId] = game
    }

    // MARK: Authoritative subscriptions

    /// Fetches every subscription page from Steam and reconciles the account's
    /// local state with Steam's confirmed subscriptions and revisions.
    @discardableResult
    func syncSubscriptions(appId: UInt32) async throws -> [WorkshopItemRecord] {
        let (service, account, epoch) = try bound()
        ensureLoaded(appId)
        guard var game = games[appId] else { throw WorkshopError.unavailable }
        game.subscriptionRefreshGeneration += 1
        let refreshGeneration = game.subscriptionRefreshGeneration
        game.isLoadingSubscriptions = true
        game.subscriptionsError = nil
        games[appId] = game
        var attempt = 0
        while true {
            attempt += 1
            let mutation = games[appId]?.subscriptionMutationGeneration ?? 0
            do {
                let remote = try await fetchAllSubscriptions(service: service, appId: appId, account: account, epoch: epoch)
                guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
                guard var current = games[appId], current.subscriptionRefreshGeneration == refreshGeneration else {
                    throw WorkshopError.stale
                }
                if current.subscriptionMutationGeneration != mutation {
                    if attempt < 3 { continue }
                    current.isLoadingSubscriptions = false
                    current.subscriptionsError = Self.message(WorkshopError.busy)
                    games[appId] = current
                    throw WorkshopError.busy
                }
                return try applySubscriptions(appId: appId, remote: remote, refreshGeneration: refreshGeneration)
            } catch {
                guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
                if var current = games[appId], current.subscriptionRefreshGeneration == refreshGeneration {
                    current.isLoadingSubscriptions = false
                    if !(error is CancellationError) {
                        current.subscriptionsError = Self.message(error)
                    }
                    games[appId] = current
                }
                throw error
            }
        }
    }

    /// UI refresh wrapper; errors stay in the observable state.
    func refreshSubscriptions(appId: UInt32) async {
        do {
            _ = try await syncSubscriptions(appId: appId)
        } catch {
            // `syncSubscriptions` records the error for the game.
        }
    }

    private func fetchAllSubscriptions(service: any WorkshopService, appId: UInt32, account: String,
                                       epoch: Int) async throws -> [WorkshopItemRecord] {
        var page = Self.firstPage
        var seen: Set<UInt64> = []
        var result: [WorkshopItemRecord] = []
        var pages = 0
        while true {
            try Task.checkCancellation()
            let batch = try await service.subscriptions(appId: appId, page: page)
            guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
            if batch.isEmpty { break }
            for item in batch where item.subscribed && seen.insert(item.fileId).inserted {
                result.append(item)
            }
            pages += 1
            guard page < UInt32.max, pages < 1000 else { break }
            page += 1
        }
        return result
    }

    private func applySubscriptions(appId: UInt32, remote: [WorkshopItemRecord],
                                    refreshGeneration: Int) throws -> [WorkshopItemRecord] {
        guard var game = games[appId], let account = accountID else { throw WorkshopError.unavailable }
        let root = gameRoot(account: account, appId: appId)
        let remoteMap = Dictionary(remote.map { ($0.fileId, $0) }, uniquingKeysWith: { first, _ in first })
        var records = game.records
        var jobs = game.jobs
        var details = game.details
        var removed: [UInt64] = []

        for file in records.keys where remoteMap[file] == nil {
            records.removeValue(forKey: file)
            jobs.removeValue(forKey: file)
            removed.append(file)
            if let detail = details[file] { details[file] = detail.withSubscribed(false) }
        }
        for (file, item) in remoteMap {
            if var old = records[file] {
                let sameRevision = old.wantedRevision == item.revision
                old.wantedRevision = item.revision
                old.title = Self.nonEmpty(item.title) ?? old.title
                old.previewUrl = Self.nonEmpty(item.previewUrl) ?? old.previewUrl
                old.sizeBytes = item.size > 0 ? item.size : old.sizeBytes
                if !sameRevision {
                    old.failure = nil
                    jobs.removeValue(forKey: file)
                }
                records[file] = old
            } else {
                records[file] = Subscription(
                    wantedRevision: item.revision, readyRevision: nil, readyPath: nil, failure: nil,
                    title: Self.nonEmpty(item.title), previewUrl: Self.nonEmpty(item.previewUrl),
                    sizeBytes: item.size > 0 ? item.size : nil
                )
            }
            details[file] = item
        }
        if records != game.records {
            do { try saveManifest(appId: appId, records: records) }
            catch { throw WorkshopError.storage(error.localizedDescription) }
        }
        game.records = records
        game.jobs = jobs
        game.details = details
        game.isLoadingSubscriptions = false
        game.subscriptionsLoaded = true
        game.subscriptionsError = nil
        games[appId] = game
        for file in removed {
            let content = root.appending(path: "content", directoryHint: .isDirectory)
                .appending(path: String(file), directoryHint: .isDirectory)
            try? files.removeItem(at: content)
        }
        return remote.filter { remoteMap[$0.fileId] != nil }
    }

    // MARK: Subscribe and unsubscribe

    @discardableResult
    func subscribe(appId: UInt32, fileId: UInt64) async throws -> WorkshopContentState {
        let (service, account, epoch) = try bound()
        ensureLoaded(appId)
        guard var game = games[appId] else { throw WorkshopError.unavailable }
        if game.busy.contains(fileId) { throw WorkshopError.busy }
        game.busy.insert(fileId)
        game.actionErrors[fileId] = nil
        games[appId] = game
        do {
            let item = try await service.subscribe(appId: appId, fileId: fileId)
            guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
            guard item.fileId == fileId, item.appId == appId, !item.revision.isEmpty else {
                throw WorkshopError.unavailable
            }
            let state = try confirmSubscription(appId: appId, item: item)
            clearBusy(appId, fileId)
            return state
        } catch {
            guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
            let mapped = Self.map(error)
            setActionError(appId, fileId, Self.message(mapped))
            clearBusy(appId, fileId)
            throw mapped
        }
    }

    /// Steam confirmed the subscription and its current revision. A changed
    /// revision invalidates the item's active job and keeps any ready version.
    private func confirmSubscription(appId: UInt32, item: WorkshopItemRecord) throws -> WorkshopContentState {
        guard var game = games[appId] else { throw WorkshopError.unavailable }
        var records = game.records
        var jobs = game.jobs
        let file = item.fileId
        if var record = records[file] {
            let sameRevision = record.wantedRevision == item.revision
            record.wantedRevision = item.revision
            record.title = Self.nonEmpty(item.title) ?? record.title
            record.previewUrl = Self.nonEmpty(item.previewUrl) ?? record.previewUrl
            record.sizeBytes = item.size > 0 ? item.size : record.sizeBytes
            if !sameRevision {
                record.failure = nil
                jobs.removeValue(forKey: file)
            }
            records[file] = record
        } else {
            records[file] = Subscription(
                wantedRevision: item.revision, readyRevision: nil, readyPath: nil, failure: nil,
                title: Self.nonEmpty(item.title), previewUrl: Self.nonEmpty(item.previewUrl),
                sizeBytes: item.size > 0 ? item.size : nil
            )
        }
        do { try saveManifest(appId: appId, records: records) }
        catch { throw WorkshopError.storage(error.localizedDescription) }
        game.records = records
        game.jobs = jobs
        game.details[file] = item
        game.actionErrors[file] = nil
        game.subscriptionMutationGeneration += 1
        games[appId] = game
        return computeContentState(appId: appId, fileId: file)
    }

    @discardableResult
    func unsubscribe(appId: UInt32, fileId: UInt64) async throws -> WorkshopContentState {
        let (service, account, epoch) = try bound()
        ensureLoaded(appId)
        guard var game = games[appId] else { throw WorkshopError.unavailable }
        guard game.records[fileId] != nil else { throw WorkshopError.notSubscribed }
        if game.busy.contains(fileId) { throw WorkshopError.busy }
        game.busy.insert(fileId)
        game.actionErrors[fileId] = nil
        games[appId] = game
        do {
            try await service.unsubscribe(appId: appId, fileId: fileId)
            guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
            let state = try removeSubscription(appId: appId, fileId: fileId)
            clearBusy(appId, fileId)
            return state
        } catch {
            guard epoch == self.epoch, account == self.accountID else { throw WorkshopError.stale }
            let mapped = Self.map(error)
            setActionError(appId, fileId, Self.message(mapped))
            clearBusy(appId, fileId)
            throw mapped
        }
    }

    /// Steam confirmed the account no longer follows the item. Its local
    /// content reference goes; an in-flight job for it becomes stale.
    private func removeSubscription(appId: UInt32, fileId: UInt64) throws -> WorkshopContentState {
        guard var game = games[appId], let account = accountID else { throw WorkshopError.unavailable }
        var records = game.records
        guard records.removeValue(forKey: fileId) != nil else { throw WorkshopError.notSubscribed }
        do { try saveManifest(appId: appId, records: records) }
        catch { throw WorkshopError.storage(error.localizedDescription) }
        game.records = records
        game.jobs.removeValue(forKey: fileId)
        game.actionErrors[fileId] = nil
        if let detail = game.details[fileId] { game.details[fileId] = detail.withSubscribed(false) }
        game.subscriptionMutationGeneration += 1
        games[appId] = game
        let root = gameRoot(account: account, appId: appId)
        let content = root.appending(path: "content", directoryHint: .isDirectory)
            .appending(path: String(fileId), directoryHint: .isDirectory)
        try? files.removeItem(at: content)
        return computeContentState(appId: appId, fileId: fileId)
    }

    private func clearBusy(_ appId: UInt32, _ fileId: UInt64) {
        guard var game = games[appId] else { return }
        game.busy.remove(fileId)
        games[appId] = game
    }

    private func setActionError(_ appId: UInt32, _ fileId: UInt64, _ message: String) {
        guard var game = games[appId] else { return }
        game.actionErrors[fileId] = message
        games[appId] = game
    }

    // MARK: Download, update and retry

    /// Queues a download when the item is followed, no download is active,
    /// and the ready version is not the wanted revision. Every window and MCP
    /// action goes through this one operation.
    @discardableResult
    func download(appId: UInt32, fileId: UInt64) throws -> WorkshopContentState {
        try recordActionError(appId: appId, fileId: fileId) {
            try queueDownload(appId: appId, fileId: fileId)
        }
    }

    /// The window's Update action: the same download operation when a newer
    /// Steam revision is wanted.
    @discardableResult
    func update(appId: UInt32, fileId: UInt64) throws -> WorkshopContentState {
        try download(appId: appId, fileId: fileId)
    }

    /// The window's Retry action after a failed job: the same download
    /// operation, assigning a fresh job identity.
    @discardableResult
    func retry(appId: UInt32, fileId: UInt64) throws -> WorkshopContentState {
        try download(appId: appId, fileId: fileId)
    }

    private func recordActionError(appId: UInt32, fileId: UInt64,
                                   _ action: () throws -> WorkshopContentState) throws -> WorkshopContentState {
        do {
            return try action()
        } catch {
            setActionError(appId, fileId, Self.message(error))
            throw error
        }
    }

    private func queueDownload(appId: UInt32, fileId: UInt64) throws -> WorkshopContentState {
        let (service, account, epoch) = try bound()
        ensureLoaded(appId)
        guard var game = games[appId] else { throw WorkshopError.unavailable }
        guard let record = game.records[fileId] else { throw WorkshopError.notSubscribed }
        guard game.jobs[fileId] == nil else { throw WorkshopError.busy }
        guard !(record.readyRevision != nil && record.readyRevision == record.wantedRevision) else {
            throw WorkshopError.alreadyReady
        }
        let root = gameRoot(account: account, appId: appId)
        let itemStaging = root.appending(path: "staging", directoryHint: .isDirectory)
            .appending(path: String(fileId), directoryHint: .isDirectory)
        try files.createDirectory(at: itemStaging, withIntermediateDirectories: true)
        var jobID = ""
        var staging = itemStaging
        repeat {
            jobID = UUID().uuidString.lowercased()
            staging = itemStaging.appending(path: jobID, directoryHint: .isDirectory)
        } while files.fileExists(atPath: staging.path)
        do {
            try files.createDirectory(at: staging, withIntermediateDirectories: false)
            guard try files.contentsOfDirectory(atPath: staging.path).isEmpty else {
                throw WorkshopError.storage("staging directory is not empty")
            }
        } catch {
            try? files.removeItem(at: staging)
            throw WorkshopError.storage(error.localizedDescription)
        }
        var records = game.records
        var updated = record
        updated.failure = nil
        records[fileId] = updated
        do { try saveManifest(appId: appId, records: records) }
        catch {
            try? files.removeItem(at: staging)
            throw WorkshopError.storage(error.localizedDescription)
        }
        let job = Job(id: jobID, revision: updated.wantedRevision, stagingPath: staging.path)
        game.records = records
        game.jobs[fileId] = job
        game.actionErrors[fileId] = nil
        games[appId] = game

        let revision = updated.wantedRevision
        let task = Task { [weak self] in
            let outcome: JobOutcome
            if Task.isCancelled {
                outcome = .failure(Self.message(CancellationError()))
            } else {
                do {
                    try await service.download(appId: appId, fileId: fileId, revision: revision,
                                               directory: staging.path)
                    outcome = .success
                } catch {
                    outcome = .failure(Self.message(error))
                }
            }
            self?.finishDownload(appId: appId, fileId: fileId, jobID: jobID, revision: revision,
                                 staging: staging, epoch: epoch, account: account, outcome: outcome)
        }
        jobTasks[jobID] = task
        return computeContentState(appId: appId, fileId: fileId)
    }

    /// Completes one download. Only the item's exact current job and revision
    /// under the same account identity may publish; anything else cleans its
    /// staging directory and changes nothing.
    private func finishDownload(appId: UInt32, fileId: UInt64, jobID: String, revision: String,
                                staging: URL, epoch: Int, account: String, outcome: JobOutcome) {
        jobTasks[jobID] = nil
        guard self.epoch == epoch, self.accountID == account,
              var game = games[appId],
              let job = game.jobs[fileId], job.id == jobID, job.revision == revision,
              let record = game.records[fileId], record.wantedRevision == revision else {
            try? files.removeItem(at: staging)
            return
        }
        switch outcome {
        case .failure(let message):
            finishFailed(game: &game, appId: appId, fileId: fileId, revision: revision,
                         staging: staging, message: message)
            games[appId] = game
        case .success:
            publish(game: &game, appId: appId, fileId: fileId, jobID: jobID, revision: revision,
                    staging: staging, account: account)
            games[appId] = game
        }
    }

    private func finishFailed(game: inout GameState, appId: UInt32, fileId: UInt64, revision: String,
                              staging: URL, message: String) {
        var records = game.records
        var updated = records[fileId]!
        updated.failure = WorkshopDownloadFailure(revision: revision, message: message)
        records[fileId] = updated
        game.jobs[fileId] = nil
        game.records = records
        do { try saveManifest(appId: appId, records: records) }
        catch {
            game.storageError = Self.message(WorkshopError.storage(error.localizedDescription))
        }
        try? files.removeItem(at: staging)
    }

    private func publish(game: inout GameState, appId: UInt32, fileId: UInt64, jobID: String,
                         revision: String, staging: URL, account: String) {
        let root = gameRoot(account: account, appId: appId)
        let content = root.appending(path: "content", directoryHint: .isDirectory)
            .appending(path: String(fileId), directoryHint: .isDirectory)
        let final = content.appending(path: jobID, directoryHint: .isDirectory)
        let relativePath = "content/\(fileId)/\(jobID)"
        let oldPath = game.records[fileId]?.readyPath
        var moved = false
        do {
            guard directoryExists(staging) else {
                throw WorkshopError.storage("staging directory is missing")
            }
            guard !files.fileExists(atPath: final.path) else {
                throw WorkshopError.storage("content version already exists")
            }
            try files.createDirectory(at: content, withIntermediateDirectories: true)
            try files.moveItem(at: staging, to: final)
            moved = true
            guard let record = game.records[fileId], record.wantedRevision == revision else {
                throw WorkshopError.stale
            }
            var updated = record
            updated.readyRevision = revision
            updated.readyPath = relativePath
            updated.failure = nil
            var records = game.records
            records[fileId] = updated
            try saveManifest(appId: appId, records: records)
            game.jobs[fileId] = nil
            game.records = records
            game.actionErrors[fileId] = nil
            if let oldPath, oldPath != relativePath, let old = containedURL(oldPath, in: root) {
                try? files.removeItem(at: old)
            }
        } catch {
            if moved { try? files.removeItem(at: final) }
            else { try? files.removeItem(at: staging) }
            finishFailed(game: &game, appId: appId, fileId: fileId, revision: revision,
                         staging: staging, message: Self.message(error))
        }
    }

    // MARK: Observable state

    func contentState(appId: UInt32, fileId: UInt64) -> WorkshopContentState {
        ensureLoaded(appId)
        return computeContentState(appId: appId, fileId: fileId)
    }

    private func computeContentState(appId: UInt32, fileId: UInt64) -> WorkshopContentState {
        guard let game = games[appId], let record = game.records[fileId] else {
            return WorkshopContentState(fileId: fileId, subscribed: false, wantedRevision: nil,
                                        readyRevision: nil, isReady: false, hasReadyContent: false,
                                        isDownloading: false, failure: nil, status: .notSubscribed)
        }
        let hasReady = record.readyRevision != nil && record.readyPath != nil
        let isReady = hasReady && record.readyRevision == record.wantedRevision
        let downloading = game.jobs[fileId] != nil
        let failure = record.failure?.revision == record.wantedRevision ? record.failure : nil
        let status: WorkshopContentState.Status
        if downloading {
            status = .downloading
        } else if isReady {
            status = .ready
        } else if hasReady {
            status = failure == nil ? .updateAvailable : .updateFailed
        } else {
            status = failure == nil ? .subscribed : .downloadFailed
        }
        return WorkshopContentState(
            fileId: fileId, subscribed: true, wantedRevision: record.wantedRevision,
            readyRevision: record.readyRevision, isReady: isReady, hasReadyContent: hasReady,
            isDownloading: downloading, failure: failure, status: status
        )
    }

    func subscriptions(appId: UInt32) -> [WorkshopSubscriptionEntry] {
        ensureLoaded(appId)
        guard let game = games[appId] else { return [] }
        return game.records.map { file, record in
            let detail = game.details[file]
            return WorkshopSubscriptionEntry(
                fileId: file,
                title: Self.nonEmpty(record.title) ?? Self.nonEmpty(detail?.title) ?? String(file),
                previewUrl: Self.nonEmpty(record.previewUrl) ?? Self.nonEmpty(detail?.previewUrl) ?? "",
                sizeBytes: record.sizeBytes ?? detail.flatMap { $0.size > 0 ? $0.size : nil },
                content: computeContentState(appId: appId, fileId: file)
            )
        }
        .sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
    }

    func browseState(appId: UInt32) -> BrowseState {
        ensureLoaded(appId)
        return games[appId]?.browse ?? BrowseState()
    }

    func isLoadingSubscriptions(appId: UInt32) -> Bool {
        ensureLoaded(appId)
        return games[appId]?.isLoadingSubscriptions ?? false
    }

    func subscriptionsError(appId: UInt32) -> String? {
        ensureLoaded(appId)
        return games[appId]?.subscriptionsError
    }

    func storageError(appId: UInt32) -> String? {
        ensureLoaded(appId)
        return games[appId]?.storageError
    }

    func detail(appId: UInt32, fileId: UInt64) -> WorkshopItemRecord? {
        ensureLoaded(appId)
        return games[appId]?.details[fileId]
    }

    func isLoadingDetail(appId: UInt32, fileId: UInt64) -> Bool {
        ensureLoaded(appId)
        return games[appId]?.detailLoading.contains(fileId) ?? false
    }

    func detailError(appId: UInt32, fileId: UInt64) -> String? {
        ensureLoaded(appId)
        return games[appId]?.detailErrors[fileId]
    }

    func actionError(appId: UInt32, fileId: UInt64) -> String? {
        ensureLoaded(appId)
        return games[appId]?.actionErrors[fileId]
    }

    func isBusy(appId: UInt32, fileId: UInt64) -> Bool {
        ensureLoaded(appId)
        return games[appId]?.busy.contains(fileId) ?? false
    }

    // MARK: Errors and labels

    private static func nonEmpty(_ value: String?) -> String? {
        guard let value, !value.isEmpty else { return nil }
        return value
    }

    static func map(_ error: Error) -> any Error {
        error is WorkshopError ? error : error
    }

    static func message(_ error: Error) -> String {
        if let workshop = error as? WorkshopError {
            switch workshop {
            case .unavailable: return L10n.string("model.workshop.unavailable")
            case .stale: return L10n.string("model.workshop.unavailable")
            case .notFound: return L10n.string("model.workshop.notFound")
            case .notSubscribed: return L10n.string("model.workshop.notSubscribed")
            case .busy: return L10n.string("model.workshop.busy")
            case .alreadyReady: return L10n.string("model.workshop.alreadyReady")
            case .storage: return L10n.string("model.workshop.storageFailed")
            }
        }
        return SteamModel.message(error)
    }

    static func statusLabel(_ state: WorkshopContentState) -> String {
        switch state.status {
        case .notSubscribed: L10n.string("ui.workshop.status_not_subscribed")
        case .subscribed: L10n.string("ui.workshop.status_subscribed")
        case .downloading: L10n.string("ui.workshop.status_downloading")
        case .ready: L10n.string("ui.workshop.status_ready")
        case .updateAvailable: L10n.string("ui.workshop.status_update_available")
        case .updateFailed: L10n.string("ui.workshop.status_update_failed")
        case .downloadFailed: L10n.string("ui.workshop.status_download_failed")
        }
    }
}
