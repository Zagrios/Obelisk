import SwiftUI

/// A game of any of the player's storefronts, as Home shows it beside the
/// other storefronts' games: what orders and names it, what its cover and hero
/// show, and what its buttons do.
@MainActor
struct HomeGame: Identifiable {
    /// The game within its account's library.
    struct ID: Hashable, Sendable {
        let slot: AccountSlot
        let game: String

        /// Its storefront's section.
        var section: LibrarySection { slot.section }

        /// The game on its storefront, whichever of its accounts lists it.
        var onStorefront: ID { ID(slot: AccountSlot(section), game: game) }
    }

    /// A storefront game's wide artwork and what names the game over it.
    struct Hero {
        let artwork: () -> AnyView
        let logo: () -> AnyView
    }

    let id: ID
    let title: String
    let lastPlayed: Date?
    let playtime: Duration?
    /// What the game's card and hero buttons show and do.
    let action: GameAction
    let cover: () -> AnyView
    let hero: Hero
    /// Opens the game's page in its storefront.
    let open: () -> Void
}

/// One account's library as Home shows it, built only for the games Home lists.
@MainActor
struct HomeLibrary {
    let featured: HomeGame?
    /// Its played games, the last played first: one more than a shelf holds,
    /// as the hero may be one of them.
    let recent: [HomeGame]
    /// Its installed games, the last played first.
    let installed: [HomeGame]
    /// Its Obelisk Verified games, the last played first: as many as a shelf holds.
    let verified: [HomeGame]
    /// The first games of its last played order, as its tile shows them.
    let covers: [HomeGame]
}

extension HomeGame {
    /// `game` of `library`, named, dated and timed as the library knows it.
    init<Store, Game>(_ game: Game, of library: AccountLibrary<Store, Game>, in slot: AccountSlot,
                      action: GameAction, cover: @escaping () -> AnyView, hero: Hero, open: @escaping () -> Void) {
        self.init(id: ID(slot: slot, game: "\(game.id)"), title: game.title,
                  lastPlayed: library.lastPlayed(of: game), playtime: library.playtime(of: game),
                  action: action, cover: cover, hero: hero, open: open)
    }
}

extension HomeLibrary {
    /// `library` as Home shows it; `home` makes each game Home lists.
    init<Store, Game>(_ library: AccountLibrary<Store, Game>,
                      verified: Set<Store.GameID> = ObeliskVerified.games(of: Store.self),
                      home: (Game) -> HomeGame) {
        let order = library.games(by: .lastPlayed)
        self.init(
            featured: library.featured.map(home),
            recent: order.prefix { library.lastPlayed(of: $0) != nil }.prefix(HomeShelves.shelfLimit + 1).map(home),
            installed: library.games(by: .lastPlayed, filter: .installed).map(home),
            verified: order.lazy.filter { verified.contains($0.id) }.prefix(HomeShelves.shelfLimit).map(home),
            covers: order.prefix(3).map(home)
        )
    }
}

extension LibraryStorefront {
    /// The account's library as Home shows it, in the storefront's own artwork.
    func homeLibrary<Cover: View, Artwork: View, Logo: View>(
        cover: @escaping (Game) -> Cover,
        heroArtwork: @escaping (Game) -> Artwork,
        heroLogo: @escaping (Game) -> Logo
    ) -> HomeLibrary {
        let actions = GameActions(installations, in: .library)
        return HomeLibrary(library) { game in
            homeGame(game, actions: actions, cover: cover, heroArtwork: heroArtwork, heroLogo: heroLogo)
        }
    }

    /// The account's games whose title matches `query`, by name.
    func homeResults<Cover: View, Artwork: View, Logo: View>(
        matching query: String,
        cover: @escaping (Game) -> Cover,
        heroArtwork: @escaping (Game) -> Artwork,
        heroLogo: @escaping (Game) -> Logo
    ) -> [HomeGame] {
        let actions = GameActions(installations, in: .library)
        return library.games(by: .name, matching: query).map { game in
            homeGame(game, actions: actions, cover: cover, heroArtwork: heroArtwork, heroLogo: heroLogo)
        }
    }

    private func homeGame<Cover: View, Artwork: View, Logo: View>(
        _ game: Game,
        actions: GameActions<Store>,
        cover: @escaping (Game) -> Cover,
        heroArtwork: @escaping (Game) -> Artwork,
        heroLogo: @escaping (Game) -> Logo
    ) -> HomeGame {
        HomeGame(
            game, of: library, in: slot,
            action: actions(librarySelection(game)),
            cover: { AnyView(cover(game)) },
            hero: HomeGame.Hero(artwork: { AnyView(heroArtwork(game)) }, logo: { AnyView(heroLogo(game)) }),
            open: { self.open(game) }
        )
    }
}

extension AddedProgramsModel {
    /// The Added programs as Home shows them, as one more library: all of
    /// them are on the Mac, but for an installer that installed nothing yet.
    func homeLibrary() -> HomeLibrary {
        let order = programs(by: .lastPlayed)
        return HomeLibrary(
            featured: featured.map(homeGame),
            recent: order.prefix { $0.lastPlayed != nil }.prefix(HomeShelves.shelfLimit + 1).map(homeGame),
            installed: order.filter(StorefrontLibraryFilter.installed.keeps).map(homeGame),
            verified: [],
            covers: order.prefix(3).map(homeGame)
        )
    }

    /// The programs whose title matches `query`, by name.
    func homeResults(matching query: String) -> [HomeGame] {
        programs(by: .name, matching: query).map(homeGame)
    }

    private func homeGame(_ program: AddedProgram) -> HomeGame {
        HomeGame(
            id: HomeGame.ID(slot: Self.slot, game: program.id), title: program.title,
            lastPlayed: program.lastPlayedDate, playtime: program.playtimeDuration,
            action: action(for: program, in: .library),
            cover: { AnyView(AddedCover(program: program)) },
            hero: HomeGame.Hero(artwork: { AnyView(AddedHeroArtwork(program: program)) },
                                logo: { AnyView(AddedHeroLogo(program: program)) }),
            open: { [weak self] in self?.open(program) }
        )
    }
}

/// What Home shows of every library at once.
@MainActor
struct HomeShelves {
    /// The game Home shows first: the last one played anywhere, else the most
    /// played, as a library's hero.
    let hero: HomeGame?
    /// The games played before the hero's, the last played first.
    let recent: [HomeGame]
    /// Every game on the Mac, the last played first.
    let installed: [HomeGame]
    /// The games Obelisk was set up to run, the last played first.
    let verified: [HomeGame]

    static let shelfLimit = 20

    /// `libraries` in Home's order, which equal games across libraries keep.
    init(_ libraries: [HomeLibrary]) {
        let featured = Array(libraries.compactMap(\.featured).enumerated())
        let hero = LibraryOrder.featured(featured, title: { $0.element.title }, id: { $0.offset },
                                         lastPlayed: { $0.element.lastPlayed }, playtime: { $0.element.playtime })?.element
        self.hero = hero
        let recent = Self.lastPlayedFirst(libraries.map(\.recent))
        self.recent = Array(recent.filter { $0.id != hero?.id }.prefix(Self.shelfLimit))
        installed = Self.lastPlayedFirst(libraries.map(\.installed))
        verified = Array(Self.lastPlayedFirst(libraries.map(\.verified)).prefix(Self.shelfLimit))
    }

    /// Merges each library's games, each in its last played order.
    private static func lastPlayedFirst(_ games: [[HomeGame]]) -> [HomeGame] {
        LibraryOrder.merge(games, title: \.title, rank: { $0.lastPlayed?.timeIntervalSince1970 }).oncePerStorefront
    }
}

extension [HomeGame] {
    /// Each game once: one that several accounts of a storefront own is
    /// installed once for all of them, and shows for the account that played
    /// it last, where the first of them stood.
    var oncePerStorefront: [HomeGame] {
        var places: [HomeGame.ID: Int] = [:]
        var games: [HomeGame] = []
        for game in self {
            guard let place = places[game.id.onStorefront] else {
                places[game.id.onStorefront] = games.count
                games.append(game)
                continue
            }
            if let played = game.lastPlayed, games[place].lastPlayed.map({ $0 < played }) ?? true {
                games[place] = game
            }
        }
        return games
    }
}

/// The games Obelisk was set up to run, as its profile table names them by
/// their storefronts' ids: Home's Obelisk Verified shelf. Read as Obelisk
/// reads the table, as it starts and as a Windows game launches, so a table
/// read again shows on the next pass.
enum ObeliskVerified {
    /// `Store`'s games of the table.
    static func games<Store: InstallationStorefront>(of store: Store.Type) -> Set<Store.GameID> {
        Set(verifiedGames(storefront: Store.storefront).compactMap(Store.game))
    }
}
