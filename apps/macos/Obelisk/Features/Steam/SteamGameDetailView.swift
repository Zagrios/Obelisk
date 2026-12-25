import SwiftUI

struct SteamGameDetailView: View {
    @Bindable var model: SteamModel
    let game: SteamGame
    let context: GamePageContext<SteamArtwork, SteamArtwork>

    private var installations: SteamInstallations { model.installations }

    private var estimatedBytes: UInt64 {
        let selection = installations.shownSelection()
        let platform = selection?.platform ?? model.platform
        return Self.estimatedBytes(for: selection, platform: platform, details: model.details)
    }

    /// What the page's version weighs on `platform`: what the storefront told
    /// of that version's build; a non-current version never falls back to the
    /// current version's details.
    static func estimatedBytes(for selection: InstallationSelection<SteamGames>?,
                               platform: GamePlatform,
                               details: SteamGameDetails?) -> UInt64 {
        if let version = selection?.version {
            if let bytes = selection?.versionBytes[version]?[platform], bytes > 0 {
                return bytes
            }
            if !version.isCurrent { return 0 }
        }
        return platform == .mac ? details?.macosBytes ?? 0 : details?.windowsBytes ?? 0
    }

    private static var newsColumns: [GridItem] {
        [GridItem(.adaptive(minimum: 340), spacing: 16, alignment: .top)]
    }

    var body: some View {
        GameDetailPage(
            model: model,
            game: game,
            context: context,
            size: sizeText,
            showsUnplayed: true
        ) {
            if model.isLoadingDetails {
                ProgressView(L10n.string("ui.steam.finding_files")).controlSize(.small)
            } else if let error = model.detailsError {
                HStack {
                    Text(L10n.message(error)).font(.system(size: 12)).foregroundStyle(.secondary)
                    Button(L10n.string("ui.common.retry"), action: model.reloadDetails)
                        .obeliskButtonStyle(.glass)
                        .controlSize(.small)
                }
            }

            GameOperationStatus(installations: installations, game: game.appId)

            newsSection
        }
    }

    // This view is only shown for `model.selectedGame`, so the receipts agree.
    private var sizeText: String {
        let bytes = installations.selectedReceipt?.totalBytes ?? estimatedBytes
        return bytes > 0 ? GameFormatting.bytes(bytes) : "—"
    }

    private var newsSection: some View {
        GamePageSection(title: L10n.string("ui.game.news")) {
            if model.isLoadingNews {
                ProgressView(L10n.string("ui.game.loading_news")).controlSize(.small)
            } else if let error = model.newsError {
                Text(L10n.message(error)).font(.system(size: 12)).foregroundStyle(.secondary)
            } else if model.news.isEmpty {
                Text(L10n.string("ui.game.no_recent_news")).font(.system(size: 12)).foregroundStyle(.secondary)
            } else {
                LazyVGrid(columns: Self.newsColumns, alignment: .leading, spacing: 16) {
                    ForEach(model.news, id: \.id) { article in
                        newsCard(article)
                    }
                }
            }
        }
    }

    private func newsCard(_ article: SteamNews) -> some View {
        VStack(alignment: .leading, spacing: 9) {
            HStack(spacing: 8) {
                Text(article.source)
                Text("·")
                Text(Date(timeIntervalSince1970: TimeInterval(article.date)), format: .dateTime.day().month(.abbreviated).year().locale(L10n.locale))
            }
            .font(.system(size: 10, weight: .medium)).foregroundStyle(.secondary)
            Text(article.title).font(.system(size: 15, weight: .semibold))
            if !article.excerpt.isEmpty {
                Text(article.excerpt).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(5)
            }
            Spacer(minLength: 0)
            if let url = URL(string: article.url), url.scheme == "https", url.host != nil {
                Link(destination: url) { Label(L10n.string("ui.game.read_article"), systemImage: "arrow.up.right") }
                    .font(.system(size: 11, weight: .semibold))
                    .pointerCursor()
            }
        }
        .modifier(GamePageCard())
    }
}
