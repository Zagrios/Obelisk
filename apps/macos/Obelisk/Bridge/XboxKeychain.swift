import Foundation

/// Only what renews the session is persisted: the account's record, which
/// holds the device this Mac is for it and its Microsoft tokens. Xbox Live's
/// own tokens remain in the Rust session.
struct XboxKeychain: CredentialStore {
    private let store: KeychainStore<StoredXboxCredentials>

    /// The item of `slot`'s account.
    init(slot: AccountSlot = AccountSlot(.xbox), service: String = AppIdentity.keychainService + ".xbox") {
        store = KeychainStore(service: service, account: "xbox-session" + slot.suffix,
                              label: L10n.string("model.brand.xbox"))
    }

    func load() async throws -> WebAccountCredentials? {
        try await store.load().map {
            WebAccountCredentials(accountId: $0.xuid, name: $0.gamertag, refreshToken: $0.record)
        }
    }

    func save(_ credentials: WebAccountCredentials) async throws {
        try await store.save(StoredXboxCredentials(
            xuid: credentials.accountId,
            gamertag: credentials.name,
            record: credentials.refreshToken
        ))
    }

    func remove() async throws {
        try await store.remove()
    }
}

/// The item as the Keychain keeps it, under Xbox's own names.
private struct StoredXboxCredentials: Codable {
    let xuid: String
    let gamertag: String
    let record: String
}

/// The device this Mac is to Microsoft, which every Xbox account signs in
/// on: one item for the storefront, that an account signing out leaves.
struct XboxDeviceKeychain: Sendable {
    private let store: KeychainStore<StoredXboxDevice>

    init(service: String = AppIdentity.keychainService + ".xbox") {
        store = KeychainStore(service: service, account: "xbox-device", label: L10n.string("model.brand.xbox"))
    }

    /// The device's record as the last sign-in left it; none before the
    /// first.
    func load() async throws -> String? {
        try await store.load()?.record
    }

    func save(_ record: String) async throws {
        try await store.save(StoredXboxDevice(record: record))
    }
}

private struct StoredXboxDevice: Codable {
    let record: String
}
