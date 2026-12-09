import os

/// Writes what the Rust runtime tells to the unified log, where a bug report
/// finds it: where a storage failure happened, a file Wine is missing.
final class UnifiedRuntimeLog: RuntimeLog {
    private static let logger = Logger(subsystem: AppIdentity.storageIdentifier, category: "Runtime")

    func write(message: String) {
        Self.logger.error("\(message, privacy: .public)")
    }
}
