import SwiftUI

struct SteamGameDetailView: View {
    @Bindable var model: SteamModel
    let game: SteamGame
    let context: GamePageContext<SteamArtwork, SteamArtwork>

    private var installations: SteamInstallations { model.installations }

    private var estimatedBytes: UInt64 {
        let platform = installations.selectedBuildChoice?.chosen ?? model.platform
        return platform == .mac ? model.details?.macosBytes ?? 0 : model.details?.windowsBytes ?? 0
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

            if model.isLoadingDlc || model.dlcError != nil || !model.dlc.isEmpty {
                dlcSection
            }

            newsSection
        }
        // A finished Transfer, or the other build shown, changes which DLC
        // the installation holds.
        .onChange(of: installations.selectedReceipt) { model.reloadDlc() }
    }

    // This view is only shown for `model.selectedGame`, so the receipts agree.
    private var sizeText: String {
        let bytes = installations.selectedReceipt?.totalBytes ?? estimatedBytes
        return bytes > 0 ? GameFormatting.bytes(bytes) : "—"
    }

    /// The owned DLC first, each group in Steam's order.
    private var listedDlc: [SteamDlc] {
        model.dlc.filter(\.owned) + model.dlc.filter { !$0.owned }
    }

    private var dlcSection: some View {
        GamePageSection(title: L10n.string("ui.steam.dlc.title")) {
            if model.isLoadingDlc {
                ProgressView(L10n.string("ui.steam.dlc.loading")).controlSize(.small)
            } else if let error = model.dlcError {
                HStack {
                    Text(L10n.message(error)).font(.system(size: 12)).foregroundStyle(.secondary)
                    Button(L10n.string("ui.common.retry"), action: model.reloadDlc)
                        .obeliskButtonStyle(.glass)
                        .controlSize(.small)
                }
            } else {
                VStack(spacing: 8) {
                    ForEach(listedDlc, id: \.appId) { dlc in
                        dlcRow(dlc)
                    }
                }
            }
        }
    }

    private func dlcRow(_ dlc: SteamDlc) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(dlc.name.isEmpty ? L10n.string("ui.steam.dlc.unnamed", String(dlc.appId)) : dlc.name)
                    .font(.system(size: 13, weight: .semibold))
                    .lineLimit(2)
                Text(dlcStatus(dlc))
                    .font(.system(size: 11)).foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            if dlc.owned && dlc.hasContent && !dlc.installed && installations.selectedReceipt != nil {
                Button(L10n.string("ui.steam.dlc.download"), systemImage: "arrow.down.circle",
                       action: model.installMissingDlc)
                    .obeliskButtonStyle(.glass)
                    .controlSize(.small)
                    .disabled(!installations.canVerifySelectedGame)
            } else if !dlc.owned, let store = URL(string: "https://store.steampowered.com/app/\(dlc.appId)") {
                Link(destination: store) { Label(L10n.string("ui.steam.dlc.store"), systemImage: "arrow.up.right") }
                    .font(.system(size: 11, weight: .semibold))
                    .pointerCursor()
            }
        }
        .modifier(GamePageCard(padding: 12))
    }

    /// Whether `dlc` is owned and installed, and what its files weigh.
    private func dlcStatus(_ dlc: SteamDlc) -> String {
        let status: String
        if dlc.soundtrack {
            status = L10n.string("ui.steam.dlc.soundtrack")
        } else if !dlc.owned {
            status = L10n.string("ui.steam.dlc.not_owned")
        } else if !dlc.hasContent {
            status = L10n.string("ui.steam.dlc.included")
        } else if installations.selectedReceipt == nil {
            status = L10n.string("ui.steam.dlc.with_game")
        } else {
            status = L10n.string(dlc.installed ? "ui.steam.dlc.installed" : "ui.steam.dlc.missing")
        }
        guard dlc.hasContent, dlc.sizeBytes > 0 else { return status }
        return "\(status) · \(GameFormatting.bytes(dlc.sizeBytes))"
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
