import Foundation

/// The shared download queue: every storefront's Transfers, their order,
/// their pause and cancel actions, and the speed limit.
@MainActor
extension AppModel {
    func mcpRuntimeTransfersNode(_ target: MCPTarget) throws -> MCPNode {
        try MCPRuntimeSupport.rootTarget(target)
        let downloads = self.downloads
        let items = (downloads.running.map { [$0] } ?? []) + downloads.waiting
        var data: MCPObject = [
            "uri": target.uri,
            "children": items.map { target.child(.transfer, String($0.id)) },
            "count": downloads.count,
            "isVisible": downloads.isVisible,
            "held": downloads.held,
            "waitsForGame": downloads.waitsForGame,
            "waitingCount": downloads.waiting.count,
            "speedLimit": downloads.speedLimit,
            "speedUnit": downloads.speedUnit.rawValue,
            "peakSpeed": downloads.peakSpeed,
            "sampleCount": downloads.samples.count,
        ]
        MCPRuntimeSupport.put(&data, "running", downloads.running.map { self.mcpRuntimeTransferItem($0, downloads: downloads) })
        data["waiting"] = downloads.waiting.map { self.mcpRuntimeTransferItem($0, downloads: downloads) }
        MCPRuntimeSupport.put(&data, "currentSpeed", downloads.currentSpeed)

        let setSpeedLimit = MCPAction(
            "setSpeedLimit",
            "Limits what every storefront may download in all, in bytes per second; zero is unlimited.",
            properties: ["bytesPerSecond": MCPRuntimeSupport.integerSchema],
            required: ["bytesPerSecond"]
        ) { args in
            let limit = try MCPRuntimeSupport.int(args, "bytesPerSecond")
            guard limit >= 0 else {
                throw MCPFailure.invalid("Argument 'bytesPerSecond' must not be negative.")
            }
            downloads.speedLimit = limit
            return [
                "status": "updated",
                "speedLimit": downloads.speedLimit,
                "speedUnit": downloads.speedUnit.rawValue,
            ]
        }

        let setSpeedUnit = MCPAction(
            "setSpeedUnit",
            "Chooses whether download speeds read in bytes or bits per second.",
            properties: ["unit": MCPRuntimeSupport.enumSchema(["bytes", "bits"])],
            required: ["unit"]
        ) { args in
            let raw = try MCPRuntimeSupport.string(args, "unit")
            guard let unit = DownloadSpeedUnit(rawValue: raw) else {
                throw MCPFailure.invalid("Argument 'unit' must be 'bytes' or 'bits'.")
            }
            downloads.speedUnit = unit
            return ["status": "updated", "speedUnit": downloads.speedUnit.rawValue]
        }

        return MCPNode(data, actions: [setSpeedLimit, setSpeedUnit])
    }

    func mcpRuntimeTransferNode(_ target: MCPTarget) throws -> MCPNode {
        let rawID = try MCPRuntimeSupport.leafID(target)
        guard let id = UInt64(rawID) else {
            throw MCPFailure.notFound("Transfer '\(rawID)' was not found.")
        }
        let downloads = self.downloads
        guard let location = mcpRuntimeTransferItem(id, downloads: downloads) else {
            throw MCPFailure.notFound("Transfer '\(rawID)' is no longer in the queue.")
        }
        let item = location.item
        var data = mcpRuntimeTransferItem(item, downloads: downloads)
        data["uri"] = target.uri
        data["children"] = []
        data["location"] = location.running ? "running" : "waiting"
        MCPRuntimeSupport.put(&data, "waitingIndex", location.waitingIndex)
        MCPRuntimeSupport.put(&data, "progress", location.progress.map(self.mcpRuntimeTransferProgress))
        if location.running {
            MCPRuntimeSupport.put(&data, "speed", downloads.currentSpeed)
        }
        data["canPause"] = !item.launching && !item.paused
        data["canResume"] = !item.launching && item.paused
        data["canMoveToTop"] = !location.running && !item.launching && (location.waitingIndex ?? 0) > 0
        data["canCancel"] = true

        var actions: [MCPAction] = []
        if !item.launching && item.paused {
            actions.append(mcpTransferResume(id, downloads: downloads))
        } else if !item.launching {
            actions.append(mcpTransferPause(id, downloads: downloads))
        }
        if location.running == false, !item.launching, (location.waitingIndex ?? 0) > 0 {
            actions.append(mcpTransferMoveToTop(id, downloads: downloads))
        }
        actions.append(mcpTransferCancel(id, downloads: downloads))
        return MCPNode(data, actions: actions)
    }

    // MARK: Transfer lookups and actions

    private struct MCPRuntimeTransferLocation {
        let item: DownloadItem
        let running: Bool
        let waitingIndex: Int?
        let progress: GameTransfer?
    }

    private func mcpRuntimeTransferItem(_ id: UInt64, downloads: DownloadsModel)
        -> MCPRuntimeTransferLocation? {
        if let running = downloads.running, running.id == id {
            return MCPRuntimeTransferLocation(item: running, running: true, waitingIndex: nil,
                                              progress: downloads.currentTransfer)
        }
        if let index = downloads.waiting.firstIndex(where: { $0.id == id }) {
            return MCPRuntimeTransferLocation(item: downloads.waiting[index], running: false,
                                              waitingIndex: index, progress: nil)
        }
        return nil
    }

    private func mcpRuntimeTransferItem(_ item: DownloadItem, downloads: DownloadsModel) -> MCPObject {
        let game = downloadGame(item)
        var data: MCPObject = [
            "id": String(item.id),
            "storefront": MCPRuntimeSupport.storefrontName(item.storefront),
            "account": item.account,
            "game": item.game,
            "name": item.name,
            "displayTitle": game.title,
            "source": game.source,
            "kind": MCPRuntimeSupport.downloadKind(item.kind),
            "automatic": item.automatic,
            "launching": item.launching,
            "paused": item.paused,
        ]
        if downloads.running?.id == item.id, let transfer = downloads.currentTransfer {
            data["progress"] = mcpRuntimeTransferProgress(transfer)
        }
        return data
    }

    private func mcpRuntimeTransferProgress(_ transfer: GameTransfer) -> MCPObject {
        var data: MCPObject = [
            "game": transfer.game,
            "state": MCPRuntimeSupport.transferState(transfer.state),
            "completedBytes": MCPRuntimeSupport.size(transfer.completedBytes),
            "totalBytes": MCPRuntimeSupport.size(transfer.totalBytes),
            "networkBytes": MCPRuntimeSupport.size(transfer.networkBytes),
            "contentBytes": MCPRuntimeSupport.size(transfer.contentBytes),
            "currentFile": transfer.currentFile,
            "message": transfer.message,
        ]
        if transfer.totalBytes > 0 {
            data["fraction"] = Double(transfer.completedBytes) / Double(transfer.totalBytes)
        }
        return data
    }

    private func mcpTransferPause(_ id: UInt64, downloads: DownloadsModel) -> MCPAction {
        MCPAction(
            "pause",
            "Pauses the Transfer; the running one stops and waits first."
        ) { _ in
            guard let location = self.mcpRuntimeTransferItem(id, downloads: downloads) else {
                throw MCPFailure.notFound("Transfer '\(id)' is no longer in the queue.")
            }
            guard !location.item.launching else {
                throw MCPFailure.unavailable("A Transfer its game's launch waits on cannot be paused.")
            }
            guard !location.item.paused else {
                throw MCPFailure.unavailable("The Transfer is already paused.")
            }
            downloads.pause(location.item)
            return ["status": "pauseRequested", "transfer": String(id)]
        }
    }

    private func mcpTransferResume(_ id: UInt64, downloads: DownloadsModel) -> MCPAction {
        MCPAction(
            "resume",
            "Resumes the paused Transfer."
        ) { _ in
            guard let location = self.mcpRuntimeTransferItem(id, downloads: downloads) else {
                throw MCPFailure.notFound("Transfer '\(id)' is no longer in the queue.")
            }
            guard !location.item.launching else {
                throw MCPFailure.unavailable("A Transfer its game's launch waits on cannot be resumed.")
            }
            guard location.item.paused else {
                throw MCPFailure.unavailable("The Transfer is not paused.")
            }
            downloads.resume(location.item)
            return ["status": "resumeRequested", "transfer": String(id)]
        }
    }

    private func mcpTransferMoveToTop(_ id: UInt64, downloads: DownloadsModel) -> MCPAction {
        MCPAction(
            "moveToTop",
            "Moves the waiting Transfer to the front of the queue; the running Transfer goes on."
        ) { _ in
            guard let location = self.mcpRuntimeTransferItem(id, downloads: downloads) else {
                throw MCPFailure.notFound("Transfer '\(id)' is no longer in the queue.")
            }
            guard !location.running, let index = location.waitingIndex else {
                throw MCPFailure.unavailable("The running Transfer cannot be reordered.")
            }
            guard !location.item.launching else {
                throw MCPFailure.unavailable("A Transfer its game's launch waits on cannot be reordered.")
            }
            guard index > 0 else {
                throw MCPFailure.unavailable("The Transfer is already first in the queue.")
            }
            downloads.moveToTop(location.item)
            return ["status": "moveRequested", "transfer": String(id)]
        }
    }

    private func mcpTransferCancel(_ id: UInt64, downloads: DownloadsModel) -> MCPAction {
        MCPAction(
            "cancel",
            "Takes the Transfer out of the queue, stopping it when it runs."
        ) { _ in
            guard let location = self.mcpRuntimeTransferItem(id, downloads: downloads) else {
                throw MCPFailure.notFound("Transfer '\(id)' is no longer in the queue.")
            }
            downloads.remove(location.item)
            return ["status": "cancelRequested", "transfer": String(id)]
        }
    }
}
