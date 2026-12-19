import AppKit
import Foundation

/// Obelisk's own updates through Sparkle, the beta channel, and the automatic
/// updates of games' installations.
@MainActor
extension AppModel {
    func mcpRuntimeUpdatesNode(_ target: MCPTarget) throws -> MCPNode {
        try MCPRuntimeSupport.rootTarget(target)
        let updates = self.updates
        var data: MCPObject = [
            "uri": target.uri,
            "children": [],
            "version": AppIdentity.version,
            "canCheck": updates.canCheck,
            "installsAutomatically": updates.installsAutomatically,
            "takesBetaReleases": updates.takesBetaReleases,
            "gameUpdatesAutomatically": updatesGamesAutomatically,
            "languageNeedsRestart": languageNeedsRestart,
        ]
        if let standing = updates.returnStanding {
            data["returnStanding"] = mcpRuntimeReturnStanding(standing)
        }

        let check = MCPAction(
            "check",
            "Looks for a new Obelisk version now in Sparkle's update window."
        ) { _ in
            guard updates.canCheck else {
                throw MCPFailure.unavailable("An update check is not available now.")
            }
            updates.check()
            return ["status": "requested"]
        }

        let installAutomatically = MCPAction(
            "setInstallsAutomatically",
            "Chooses whether Sparkle downloads a new Obelisk version by itself and installs it when Obelisk quits.",
            properties: ["enabled": MCPRuntimeSupport.booleanSchema],
            required: ["enabled"]
        ) { args in
            let enabled = try MCPRuntimeSupport.bool(args, "enabled")
            updates.installsAutomatically = enabled
            return ["status": "updated", "installsAutomatically": updates.installsAutomatically]
        }

        let betaReleases = MCPAction(
            "setBetaReleases",
            "Chooses whether Obelisk and Voile take pre-releases too.",
            properties: ["enabled": MCPRuntimeSupport.booleanSchema],
            required: ["enabled"]
        ) { args in
            let enabled = try MCPRuntimeSupport.bool(args, "enabled")
            updates.takesBetaReleases = enabled
            return ["status": "updated", "takesBetaReleases": updates.takesBetaReleases]
        }

        let gameAutomatically = MCPAction(
            "setGameUpdatesAutomatically",
            "Chooses whether every storefront installs a game's newer build as soon as it is published rather than at its next launch.",
            properties: ["enabled": MCPRuntimeSupport.booleanSchema],
            required: ["enabled"]
        ) { args in
            let enabled = try MCPRuntimeSupport.bool(args, "enabled")
            self.updatesGamesAutomatically = enabled
            return ["status": "updated", "gameUpdatesAutomatically": self.updatesGamesAutomatically]
        }

        let restart = MCPAction(
            "restart",
            "Restarts Obelisk so a latest release laid beside a pre-release takes its place."
        ) { _ in
            guard let standing = updates.returnStanding, case .ready(_) = standing else {
                throw MCPFailure.unavailable("No release is staged to replace this one.")
            }
            let restart = self.restart
            restart()
            return ["status": "restarting"]
        }

        let openDownload = MCPAction(
            "openReleaseDownload",
            "Opens the latest release's download when Obelisk may not put it in place itself."
        ) { _ in
            guard let standing = updates.returnStanding, case .unreachable(let release) = standing else {
                throw MCPFailure.unavailable("No release needs a manual download.")
            }
            NSWorkspace.shared.open(release.url)
            return ["status": "opened", "url": release.url.absoluteString, "version": release.version]
        }

        return MCPNode(data, actions: [check, installAutomatically, betaReleases, gameAutomatically, restart, openDownload])
    }

    private func mcpRuntimeReturnStanding(_ standing: AppUpdates.ReturnStanding) -> MCPObject {
        switch standing {
        case .ready(let release):
            return ["state": "ready", "release": mcpRuntimeFeedRelease(release)]
        case .unreachable(let release):
            return ["state": "unreachable", "release": mcpRuntimeFeedRelease(release)]
        }
    }

    private func mcpRuntimeFeedRelease(_ release: FeedRelease) -> MCPObject {
        var data: MCPObject = [
            "version": release.version,
            "displayVersion": release.displayVersion,
            "url": release.url.absoluteString,
            "length": MCPRuntimeSupport.size(release.length),
        ]
        MCPRuntimeSupport.put(&data, "channel", release.channel)
        return data
    }
}
