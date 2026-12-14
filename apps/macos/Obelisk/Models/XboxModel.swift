import Foundation

typealias XboxModel = WebAccountModel<XboxGames>

extension XboxGames: WebStorefront {
    typealias Game = XboxGame

    static let storeID = "xbox"
    /// The Xbox store's PC games. Microsoft's site takes no sign-in from the
    /// app, whose sign-in keeps nothing: the player signs in on the page.
    static let storeURL = URL(string: "https://www.xbox.com/games/browse?PlayWith=PC")!
    static let webSignIn = WebSignIn.xbox
    static func keychain(of slot: AccountSlot) -> any CredentialStore<WebAccountCredentials> {
        XboxKeychain(slot: slot)
    }

    static func games(_ listed: WebAccountGames) -> [XboxGame] {
        if case let .xbox(games) = listed { games } else { [] }
    }
    static func cachedLibrary(in cache: LibraryCache, account: String)
        -> [(game: XboxGame, playtimeSeconds: UInt64?, achievements: Double?)] {
        cache.xboxLibrary(xuid: account).map { ($0.game, $0.playtimeSeconds, $0.achievementShare) }
    }
    /// A full language tag, such as "fr-FR". Obelisk reads no Xbox
    /// achievements yet.
    static func achievementLocale(_ language: String) -> String {
        Locale(identifier: language).identifier(.bcp47)
    }
    @MainActor static func describe(_ error: Error) -> String {
        switch error {
        case WebAccountError.Network: L10n.string("model.xbox.network")
        case WebAccountError.Unauthorized: L10n.string("model.xbox.unauthorized")
        // Microsoft refused the sign-in its page carried out.
        case WebAccountError.InvalidCode: L10n.string("model.xbox.invalidCode")
        case WebAccountError.InvalidResponse: L10n.string("model.xbox.invalidResponse")
        case let WebAccountError.Service(message): L10n.message(message)
        case let browserError as WebAuthenticationError: browserError.localizedDescription
        case let failure as GameInstallationFailure: failure.localizedDescription
        default: L10n.string("model.xbox.failure")
        }
    }

    static var sessionNotSaved: String { L10n.string("model.xbox.sessionNotSaved") }
    static var revocationUnconfirmed: String { L10n.string("model.xbox.revocationUnconfirmed") }
    static var otherGameRunning: String { L10n.string("model.xbox.otherGameRunning") }
    /// Xbox asks no Cloud question: Obelisk does not sync its saves.
    static var cloudTitle: String { L10n.string("ui.store.xbox") }
}

extension XboxGame: WebGame {
    public var id: String { productId }

    /// The Store serves an Xbox game's PC build alone.
    var macos: Bool { false }
    var windows: Bool { true }

    var product: GameOffer { .xbox(productId: productId, title: title) }

    func libraryValue(for sort: StorefrontLibrarySort) -> Double? {
        sort == .dateAdded ? addedAt.map { Double($0) } : nil
    }
}
