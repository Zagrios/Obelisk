import Foundation

/// One Steam Workshop item as the Steam bridge reports it, with its current
/// published revision from Steam. Revisions are opaque: only equality matters.
struct WorkshopItemRecord: Equatable, Sendable, Identifiable {
    let fileId: UInt64
    let appId: UInt32
    let title: String
    let description: String
    let previewUrl: String
    let revision: String
    let size: UInt64
    let subscribed: Bool

    var id: UInt64 { fileId }
}

/// The Steam operations the Workshop model uses. The live implementation is
/// `SteamWorkshopService`; tests drive the same state machine through a fake.
protocol WorkshopService: Sendable {
    func items(appId: UInt32, query: String, page: UInt32) async throws -> [WorkshopItemRecord]
    func item(appId: UInt32, fileId: UInt64) async throws -> WorkshopItemRecord
    func subscriptions(appId: UInt32, page: UInt32) async throws -> [WorkshopItemRecord]
    func subscribe(appId: UInt32, fileId: UInt64) async throws -> WorkshopItemRecord
    func unsubscribe(appId: UInt32, fileId: UInt64) async throws
    /// Downloads `revision` of `fileId` into `directory`, which is an empty
    /// directory created for this one job.
    func download(appId: UInt32, fileId: UInt64, revision: String, directory: String) async throws
}

/// The signed-in account's Steam session as a `WorkshopService`.
struct SteamWorkshopService: WorkshopService {
    let session: any SteamSessionProtocol

    func items(appId: UInt32, query: String, page: UInt32) async throws -> [WorkshopItemRecord] {
        try await session.workshopItems(appId: appId, query: query, page: page).map(WorkshopItemRecord.init)
    }

    func item(appId: UInt32, fileId: UInt64) async throws -> WorkshopItemRecord {
        WorkshopItemRecord(try await session.workshopItem(appId: appId, fileId: fileId))
    }

    func subscriptions(appId: UInt32, page: UInt32) async throws -> [WorkshopItemRecord] {
        try await session.workshopSubscriptions(appId: appId, page: page).map(WorkshopItemRecord.init)
    }

    func subscribe(appId: UInt32, fileId: UInt64) async throws -> WorkshopItemRecord {
        WorkshopItemRecord(try await session.workshopSubscribe(appId: appId, fileId: fileId))
    }

    func unsubscribe(appId: UInt32, fileId: UInt64) async throws {
        try await session.workshopUnsubscribe(appId: appId, fileId: fileId)
    }

    func download(appId: UInt32, fileId: UInt64, revision: String, directory: String) async throws {
        try await session.workshopDownload(appId: appId, fileId: fileId, revision: revision, directory: directory)
    }
}

extension WorkshopItemRecord {
    init(_ item: WorkshopItem) {
        self.init(fileId: item.fileId, appId: item.appId, title: item.title, description: item.description,
                  previewUrl: item.previewUrl, revision: item.revision, size: item.size,
                  subscribed: item.subscribed)
    }

    func withSubscribed(_ subscribed: Bool) -> WorkshopItemRecord {
        WorkshopItemRecord(fileId: fileId, appId: appId, title: title, description: description,
                           previewUrl: previewUrl, revision: revision, size: size, subscribed: subscribed)
    }
}

/// Why a Workshop action could not run, or why a job did not publish.
enum WorkshopError: Error, Equatable {
    case unavailable
    case stale
    case notFound
    case notSubscribed
    case busy
    case alreadyReady
    case storage(String)
}
