import Foundation

/// Where Obelisk installs games, moving them there, and the library's own
/// folder.
@MainActor
extension AppModel {
    func mcpRuntimeStorageNode(_ target: MCPTarget) throws -> MCPNode {
        try MCPRuntimeSupport.rootTarget(target)
        let folder = gamesFolder
        var data: MCPObject = [
            "uri": target.uri,
            "children": [],
            "libraryDirectory": libraryDirectory,
            "gamesOutsideFolder": gamesOutsideFolder,
            "gamesMoving": gamesMoving,
        ]
        data["gamesFolder"] = mcpRuntimeGamesFolderData(folder)

        let proposeFolder = MCPAction(
            "proposeFolder",
            "Inspects a folder as the games folder and proposes moving the games there; nothing moves until confirmFolderChange.",
            properties: ["folder": MCPRuntimeSupport.stringSchema],
            required: ["folder"]
        ) { args in
            let path = try MCPRuntimeSupport.absolutePath(try MCPRuntimeSupport.string(args, "folder"), argument: "folder")
            folder.propose(URL(fileURLWithPath: path, isDirectory: true))
            if let failure = folder.failure {
                throw MCPFailure.invalid(failure)
            }
            guard let proposal = folder.proposal else {
                throw MCPFailure.invalid("The folder cannot hold Obelisk's games.")
            }
            return [
                "status": "proposed",
                "proposal": self.mcpRuntimeGamesFolderProposal(proposal),
                "gamesFolder": self.mcpRuntimeGamesFolderData(folder),
            ]
        }

        let proposeDefault = MCPAction(
            "proposeDefaultFolder",
            "Proposes moving the games back to Obelisk's own folder inside the library."
        ) { _ in
            folder.proposeDefault()
            if let failure = folder.failure {
                throw MCPFailure.invalid(failure)
            }
            guard let proposal = folder.proposal else {
                throw MCPFailure.invalid("Obelisk's own games folder cannot be used.")
            }
            return [
                "status": "proposed",
                "proposal": self.mcpRuntimeGamesFolderProposal(proposal),
                "gamesFolder": self.mcpRuntimeGamesFolderData(folder),
            ]
        }

        let confirm = MCPAction(
            "confirmFolderChange",
            "Agrees to the proposed games folder and queues the move of every installation into it."
        ) { _ in
            guard let proposal = folder.proposal else {
                throw MCPFailure.unavailable("No games folder change is proposed.")
            }
            guard proposal.canChoose else {
                let reason = proposal.isReadOnly ? "The proposed folder is read-only."
                    : proposal.lacksSpace ? "The proposed folder does not have enough free space."
                    : "The proposed folder cannot hold the games."
                throw MCPFailure.invalid(reason)
            }
            folder.confirm()
            if let failure = folder.failure {
                throw MCPFailure.invalid(failure)
            }
            return [
                "status": "confirmed",
                "gamesFolder": self.mcpRuntimeGamesFolderData(folder),
                "gamesMoving": self.gamesMoving,
                "gamesOutsideFolder": self.gamesOutsideFolder,
            ]
        }

        let cancel = MCPAction(
            "cancelFolderChange",
            "Discards the proposed games folder without moving any game."
        ) { _ in
            guard folder.proposal != nil else {
                return ["status": "unchanged"]
            }
            folder.proposal = nil
            return ["status": "cancelled"]
        }

        let gather = MCPAction(
            "gatherGames",
            "Queues the move of every installed game still outside the games folder into it."
        ) { _ in
            guard self.gamesMoving == 0 else {
                throw MCPFailure.unavailable("Games are already moving into the games folder.")
            }
            guard self.gamesOutsideFolder > 0 else {
                return ["status": "nothingToMove", "gamesOutsideFolder": self.gamesOutsideFolder]
            }
            folder.gather()
            return ["status": "requested", "gamesOutsideFolder": self.gamesOutsideFolder]
        }

        return MCPNode(data, actions: [proposeFolder, proposeDefault, confirm, cancel, gather])
    }

    private func mcpRuntimeGamesFolderData(_ folder: GamesFolderModel) -> MCPObject {
        var data: MCPObject = [
            "path": folder.path,
            "isDefault": folder.isDefault,
            "isConnected": folder.isConnected,
        ]
        MCPRuntimeSupport.put(&data, "proposal", folder.proposal.map(self.mcpRuntimeGamesFolderProposal))
        MCPRuntimeSupport.put(&data, "failure", folder.failure)
        return data
    }

    private func mcpRuntimeGamesFolderProposal(_ proposal: GamesFolderProposal) -> MCPObject {
        var data: MCPObject = [
            "isDefault": proposal.chosen == nil,
            "path": proposal.path,
            "games": proposal.games,
            "copiedBytes": MCPRuntimeSupport.size(proposal.copiedBytes),
            "volume": proposal.volume,
            "isReadOnly": proposal.isReadOnly,
            "lacksSpace": proposal.lacksSpace,
            "canChoose": proposal.canChoose,
        ]
        MCPRuntimeSupport.put(&data, "chosen", proposal.chosen?.path)
        MCPRuntimeSupport.put(&data, "availableBytes", proposal.availableBytes.map(MCPRuntimeSupport.size))
        MCPRuntimeSupport.put(&data, "format", proposal.format)
        return data
    }
}
