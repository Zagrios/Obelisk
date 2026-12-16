import Foundation
import Network

/// Whether the Mac has a usable network path, as macOS tells it.
enum NetworkPath {
    private static let monitor = NWPathMonitor()
    static let restored = Notification.Name("com.zagrios.obelisk.network-restored")
    @MainActor private static var availability = Availability()

    /// Only a transition back from an observed outage counts. The first
    /// online sample and a switch between two working routes do not.
    struct Availability {
        private var previous: Bool?
        mutating func returned(online: Bool) -> Bool {
            defer { previous = online }
            return online && previous == false
        }
    }

    /// Starts following the path, whose first state arrives shortly after.
    /// Before that, and when never started, the Mac counts as offline.
    static func start() {
        monitor.pathUpdateHandler = { path in
            let online = path.status == .satisfied
            DispatchQueue.main.async {
                if availability.returned(online: online) {
                    NotificationCenter.default.post(name: restored, object: nil)
                }
            }
        }
        monitor.start(queue: DispatchQueue(label: "com.zagrios.obelisk.network-path"))
    }

    static var isOnline: Bool { monitor.currentPath.status == .satisfied }

    /// `message`, a store's that it did not answer, with what may block
    /// Obelisk while the Mac is online.
    static func blocked(_ message: String, online: Bool = isOnline) -> String {
        guard online else { return message }
        // Some reasons end in a transport error, without a full stop.
        let open = message.last.map { $0.isLetter || $0.isNumber } ?? false
        return L10n.string("model.network.blocked", open ? message + "." : message)
    }
}
