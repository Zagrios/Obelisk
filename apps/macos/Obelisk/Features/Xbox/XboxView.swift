import SwiftUI

struct XboxView: View {
    @Bindable var model: XboxModel
    @State private var libraryScroll = LibraryScrollMemory()

    var body: some View {
        Group {
            if model.showsLibrary {
                browser
            } else {
                WebSignInView(
                    model: model,
                    section: .xbox,
                    title: L10n.string("ui.xbox.sign_in_title"),
                    subtitle: L10n.string("ui.xbox.sign_in_subtitle"),
                    connecting: L10n.string("ui.xbox.connecting"),
                    accountSignIn: L10n.string("ui.xbox.account_sign_in"),
                    instructions: L10n.string("ui.xbox.sign_in_instructions"),
                    signInLabel: L10n.string("ui.xbox.sign_in")
                )
            }
        }
        .task { await model.start() }
        .errorAlert(L10n.string("ui.store.xbox"), message: $model.errorMessage)
    }

    private var browser: some View {
        StorefrontBrowser(
            model: model,
            libraryTitle: L10n.string("ui.xbox.library"),
            accountName: model.accountName,
            avatarURL: model.avatarURL,
            storePage: model.storePage,
            scrollMemory: libraryScroll,
            heroArtwork: Self.heroArtwork,
            heroLogo: Self.heroLogo,
            artwork: Self.cover
        ) {
            accountMenu
        } gamePage: { game, context in
            XboxGameDetailView(model: model, game: game, context: context)
        }
    }

    /// A game's wide artwork, as its library's hero and its page show it.
    static func heroArtwork(_ game: XboxGame) -> StorefrontArtwork {
        StorefrontArtwork(imageURL: game.headerImageUrl ?? game.imageUrl, maxPixelSize: 2048)
    }

    /// The game's title: the Store's wide artwork leaves out its name.
    static func heroLogo(_ game: XboxGame) -> LibraryHeroLogo {
        LibraryHeroLogo(url: nil, title: game.title)
    }

    static func cover(_ game: XboxGame) -> StorefrontArtwork {
        StorefrontArtwork(imageURL: game.imageUrl ?? game.headerImageUrl)
    }

    @ViewBuilder private var accountMenu: some View {
        AccountMenuName(name: model.accountName ?? L10n.string("ui.xbox.account"), status: model.onlineStatus)
        Text(L10n.string("ui.library.account_game_count", Int64(model.library.games.count)))
        Divider()
        if model.canRetryPageSignIn {
            Button(L10n.string("ui.xbox.page_sign_in_retry"), systemImage: "globe", action: model.retryPageSignIn)
                .disabled(model.isConnecting)
        }
        Button(L10n.string("ui.library.refresh"), systemImage: "arrow.clockwise", action: model.refresh)
            .disabled(model.isLoadingGames)
        Toggle(L10n.string("ui.account.remember_me"), isOn: $model.rememberSession)
    }
}
