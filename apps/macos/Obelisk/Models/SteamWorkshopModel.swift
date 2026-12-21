import Foundation
import Observation

extension WorkshopSnapshot {
    static let empty = WorkshopSnapshot(revision: 0, installed: [], transfer: nil)
}

/// The Workshop items of the game on the page: what the account subscribes
/// to, what the library has downloaded, and the one download under way.
@MainActor @Observable
final class SteamWorkshopModel {
    private(set) var items: [WorkshopItemInfo] = []
    private(set) var snapshot = WorkshopSnapshot.empty
    private(set) var isLoading = false
    private(set) var error: String?
    private(set) var itemError: String?
    @ObservationIgnored private(set) var appId: UInt32?

    /// Reads the account's subscribed items of a game.
    @ObservationIgnored var itemsLoader: @MainActor (UInt32) async throws -> [WorkshopItemInfo] = { _ in [] }
    /// The snapshot in the library now, without waiting.
    @ObservationIgnored var snapshotReader: @MainActor () -> WorkshopSnapshot = { .empty }
    /// The snapshot once its revision passes the given one.
    @ObservationIgnored var snapshotWaiter: @MainActor (UInt64) async -> WorkshopSnapshot = { _ in .empty }
    @ObservationIgnored var installer: @MainActor (UInt32, UInt64) -> Void = { _, _ in }
    @ObservationIgnored var canceller: @MainActor () -> Void = {}
    @ObservationIgnored var remover: @MainActor (UInt32, UInt64) throws -> Void = { _, _ in }
    @ObservationIgnored var describer: @MainActor (Error) -> String = { $0.localizedDescription }

    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var loadingTask: Task<Void, Never>?
    @ObservationIgnored private var watchingTask: Task<Void, Never>?

    deinit {
        loadingTask?.cancel()
        watchingTask?.cancel()
    }

    /// The library's downloaded items of the game on the page, by item ID.
    var installed: [UInt64: WorkshopInstalled] {
        guard let appId else { return [:] }
        return Dictionary(
            snapshot.installed.filter { $0.appId == appId }.map { ($0.itemId, $0) },
            uniquingKeysWith: { _, latest in latest }
        )
    }

    /// The download of `itemId` if one is under way or last ended for it.
    func transfer(for itemId: UInt64) -> WorkshopTransfer? {
        guard let transfer = snapshot.transfer, transfer.appId == appId, transfer.itemId == itemId else { return nil }
        return transfer
    }

    /// The item downloading now in this game, if any.
    var downloadingItem: UInt64? {
        guard let transfer = snapshot.transfer, transfer.appId == appId, Self.isActive(transfer.state) else { return nil }
        return transfer.itemId
    }

    /// Whether the game's page shows the Workshop section.
    var showsSection: Bool { !items.isEmpty || error != nil || itemError != nil }

    static func isActive(_ state: TransferState) -> Bool {
        switch state {
        case .preparing, .verifying, .downloading, .moving: return true
        default: return false
        }
    }

    /// Reads the subscriptions of `appId` and follows the library's snapshot.
    func open(_ appId: UInt32) {
        generation += 1
        let current = generation
        loadingTask?.cancel()
        watchingTask?.cancel()
        self.appId = appId
        items = []
        error = nil
        itemError = nil
        isLoading = true
        snapshot = snapshotReader()
        let load = itemsLoader
        let describe = describer
        loadingTask = Task { [weak self] in
            let result: Result<[WorkshopItemInfo], Error>
            do {
                result = .success(try await load(appId))
            } catch {
                result = .failure(error)
            }
            guard !Task.isCancelled, let self, self.generation == current else { return }
            switch result {
            case let .success(loaded):
                self.items = loaded
            case let .failure(failure):
                self.error = describe(failure)
            }
            self.isLoading = false
        }
        let wait = snapshotWaiter
        watchingTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let revision = self?.snapshot.revision, let generation = self?.generation,
                      generation == current else { return }
                let next = await wait(revision)
                guard !Task.isCancelled, let self, self.generation == current else { return }
                if next != self.snapshot {
                    self.snapshot = next
                } else if next.revision <= revision {
                    try? await Task.sleep(nanoseconds: 250_000_000)
                }
            }
        }
    }

    func close() {
        generation += 1
        loadingTask?.cancel()
        loadingTask = nil
        watchingTask?.cancel()
        watchingTask = nil
        appId = nil
        items = []
        error = nil
        itemError = nil
        isLoading = false
        snapshot = .empty
    }

    /// Loads the subscriptions again after a failure.
    func retry() {
        guard let appId else { return }
        open(appId)
    }

    /// Downloads or updates `item` in the library.
    func download(_ item: WorkshopItemInfo) {
        guard let appId, item.manifestId != nil, downloadingItem == nil else { return }
        itemError = nil
        installer(appId, item.id)
    }

    func cancel() {
        canceller()
    }

    /// Forgets a downloaded item and deletes its content.
    func remove(_ item: WorkshopItemInfo) {
        guard let appId else { return }
        itemError = nil
        do {
            try remover(appId, item.id)
        } catch {
            itemError = describer(error)
        }
    }
}
