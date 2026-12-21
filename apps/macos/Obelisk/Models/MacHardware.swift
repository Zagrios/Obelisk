import Foundation

/// The Mac a report says games ran on.
struct MacHardware: Equatable {
    /// As `Apple M2 Pro`.
    let chip: String
    /// As `Mac14,12`.
    let model: String
    /// As `27.0`, or `27.0.1` once patched.
    let macOSVersion: String

    static let current: MacHardware = {
        let version = ProcessInfo.processInfo.operatingSystemVersion
        return MacHardware(
            chip: sysctlString("machdep.cpu.brand_string") ?? "Apple",
            model: sysctlString("hw.model") ?? "Mac",
            macOSVersion: version.patchVersion == 0
                ? "\(version.majorVersion).\(version.minorVersion)"
                : "\(version.majorVersion).\(version.minorVersion).\(version.patchVersion)"
        )
    }()

    private static func sysctlString(_ name: String) -> String? {
        var size = 0
        guard sysctlbyname(name, nil, &size, nil, 0) == 0, size > 0 else { return nil }
        var bytes = [UInt8](repeating: 0, count: size)
        guard sysctlbyname(name, &bytes, &size, nil, 0) == 0 else { return nil }
        return String(decoding: bytes.prefix { $0 != 0 }, as: UTF8.self)
    }
}
