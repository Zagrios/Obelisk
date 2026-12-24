import SwiftUI

struct XboxGameDetailView: View {
    @Bindable var model: XboxModel
    let game: XboxGame
    let context: GamePageContext<StorefrontArtwork, StorefrontArtwork>

    private var installations: XboxInstallations { model.installations }

    var body: some View {
        GameDetailPage(
            model: model,
            game: game,
            context: context,
            size: (installations.selectedReceipt?.totalBytes ?? model.selectedBuildBytes ?? game.installationBytes)
                .map(GameFormatting.bytes)
        ) {
            GameOperationStatus(installations: installations, game: game.productId)
            GameAboutSection(summary: game.summary, facts: Self.facts(of: game))
        }
    }

    /// What the Store tells of `game`, in the player's language, after how
    /// the account holds it when a subscription does.
    static func facts(of game: XboxGame) -> [GameAboutSection.Fact] {
        var facts: [GameAboutSection.Fact] = []
        func add(_ key: String, _ values: [String]) {
            let values = values.filter { !$0.isEmpty }
            guard !values.isEmpty else { return }
            facts.append(.init(label: L10n.string(key), value: values.formatted(.list(type: .and).locale(L10n.locale))))
        }
        // A game a subscription opens plays for as long as the subscription
        // lasts and includes it.
        if game.subscription {
            add("ui.xbox.access", [L10n.string("ui.xbox.access_subscription")])
        }
        add("ui.game.developer", game.developers)
        add("ui.game.publisher", game.publishers)
        if let released = game.releaseDate {
            var style = Date.FormatStyle(date: .long, time: .omitted, locale: L10n.locale)
            // The Store dates a release in UTC.
            style.timeZone = .gmt
            add("ui.game.release_date", [Date(timeIntervalSince1970: TimeInterval(released)).formatted(style)])
        }
        add("ui.game.genres", game.genres)
        return facts
    }
}
