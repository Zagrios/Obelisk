import Foundation

/// The MCP resources of Obelisk's runtime surfaces: added programs, the
/// download queue, Game sessions, storage, runtimes, app updates, diagnostics
/// and the in-game overlay. Each reads the same live models the window reads.
@MainActor
extension AppModel {
    func mcpRuntime(_ target: MCPTarget) async throws -> MCPNode {
        switch target.area {
        case .programs:
            return try mcpRuntimeProgramsNode(target)
        case .program:
            return try await mcpRuntimeProgramNode(target)
        case .transfers:
            return try mcpRuntimeTransfersNode(target)
        case .transfer:
            return try mcpRuntimeTransferNode(target)
        case .sessions:
            return try mcpRuntimeSessionsNode(target)
        case .session:
            return try mcpRuntimeSessionNode(target)
        case .storage:
            return try mcpRuntimeStorageNode(target)
        case .runtime:
            return try mcpRuntimeRuntimeNode(target)
        case .updates:
            return try mcpRuntimeUpdatesNode(target)
        case .diagnostics:
            return try mcpRuntimeDiagnosticsNode(target)
        case .overlay:
            return try mcpRuntimeOverlayNode(target)
        default:
            throw MCPFailure.notFound("The area \(target.area.rawValue) is not part of the runtime surface.")
        }
    }
}
