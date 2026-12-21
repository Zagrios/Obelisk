import Foundation

/// Voile and the other runtimes Windows games and Steam launches wait for:
/// what is installed, pre-release choice, pending downloads and offers.
@MainActor
extension AppModel {
    func mcpRuntimeRuntimeNode(_ target: MCPTarget) throws -> MCPNode {
        try MCPRuntimeSupport.rootTarget(target)
        let locations = ObeliskLocations.of(library: URL(fileURLWithPath: libraryDirectory, isDirectory: true))
        let installed = installedVoileRelease(locations: locations)
        var voile: MCPObject = [
            "path": locations.voile,
            "installed": installed != nil,
            "takesPrereleases": updates.takesBetaReleases,
        ]
        MCPRuntimeSupport.put(&voile, "release", installed)
        let active = mcpRuntimeSessionHandles().filter(\.isActive)
        let installs = active.compactMap { handle -> MCPObject? in
            guard let install = handle.runtimeInstall else { return nil }
            return [
                "session": handle.id,
                "storefront": handle.storefront,
                "game": handle.game,
                "component": MCPRuntimeSupport.runtimeComponent(install.component),
                "fraction": install.fraction,
            ]
        }
        let offers = active.compactMap { handle -> MCPObject? in
            guard let offer = handle.voileUpdate else { return nil }
            var data = MCPRuntimeSupport.voileOffer(offer)
            data["session"] = handle.id
            data["storefront"] = handle.storefront
            data["game"] = handle.game
            return data
        }
        let rosetta = active.filter(\.rosettaPresent).map { handle -> MCPObject in
            [
                "session": handle.id,
                "storefront": handle.storefront,
                "game": handle.game,
                "installing": handle.rosettaInstalling,
                "failed": handle.rosettaFailed,
            ]
        }
        var data: MCPObject = [
            "uri": target.uri,
            "children": [],
            "voile": voile,
            "betaReleases": updates.takesBetaReleases,
            "runtimeInstalls": installs,
            "voileUpdateOffers": offers,
            "rosettaPrompts": rosetta,
        ]
        MCPRuntimeSupport.put(&data, "installedVoileRelease", installed)
        MCPRuntimeSupport.put(&data, "steamRuntimePackage", locations.steamRuntimePackage)
        MCPRuntimeSupport.put(&data, "steamRuntimeCache", locations.steamRuntimeCache)

        let setBeta = MCPAction(
            "setBetaReleases",
            "Chooses whether Obelisk and Voile take their pre-releases too; the next Voile launch follows the choice.",
            properties: ["enabled": MCPRuntimeSupport.booleanSchema],
            required: ["enabled"]
        ) { args in
            let enabled = try MCPRuntimeSupport.bool(args, "enabled")
            self.updates.takesBetaReleases = enabled
            return [
                "status": "updated",
                "betaReleases": self.updates.takesBetaReleases,
                "voile": ["takesPrereleases": self.updates.takesBetaReleases] as MCPObject,
            ]
        }

        return MCPNode(data, actions: [setBeta])
    }
}
