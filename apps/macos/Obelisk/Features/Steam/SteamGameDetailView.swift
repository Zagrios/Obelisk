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

            workshopSection

            newsSection
        }
    }

    // This view is only shown for `model.selectedGame`, so the receipts agree.
    private var sizeText: String {
        let bytes = installations.selectedReceipt?.totalBytes ?? estimatedBytes
        return bytes > 0 ? GameFormatting.bytes(bytes) : "—"
    }

    @ViewBuilder
    private var workshopSection: some View {
        let workshop = model.workshop
        if workshop.showsSection {
            GamePageSection(title: L10n.string("ui.steam.workshop")) {
                VStack(alignment: .leading, spacing: 10) {
                    if let error = workshop.error {
                        HStack {
                            Text(L10n.message(error)).font(.system(size: 12)).foregroundStyle(.secondary)
                            Button(L10n.string("ui.common.retry"), action: workshop.retry)
                                .obeliskButtonStyle(.glass)
                                .controlSize(.small)
                        }
                    } else if !workshop.items.isEmpty {
                        ObeliskCard {
                            ForEach(Array(workshop.items.enumerated()), id: \.element.id) { index, item in
                                if index > 0 { ObeliskCardDivider() }
                                workshopRow(item)
                            }
                        }
                    }
                    if let error = workshop.itemError {
                        Text(L10n.message(error)).font(.system(size: 12)).foregroundStyle(.secondary)
                    }
                }
                .accessibilityIdentifier("game-workshop")
            }
        }
    }

    private func workshopRow(_ item: WorkshopItemInfo) -> some View {
        let workshop = model.workshop
        let installed = workshop.installed[item.id]
        let transfer = workshop.transfer(for: item.id)
        let downloading = transfer.map { SteamWorkshopModel.isActive($0.state) } ?? false
        let active = workshop.downloadingItem != nil
        return ObeliskRow(title: item.title) {
            SymbolTile(name: "puzzlepiece.extension.fill", colors: TileColors.blue)
        } detail: {
            VStack(alignment: .leading, spacing: 4) {
                if !item.description.isEmpty {
                    Text(item.description).lineLimit(2)
                }
                Text(workshopDetail(item, installed: installed))
                if downloading, let transfer {
                    if transfer.totalBytes > 0 {
                        let completed = min(transfer.completedBytes, transfer.totalBytes)
                        ProgressView(value: Double(completed), total: Double(transfer.totalBytes))
                            .progressViewStyle(.linear)
                            .frame(maxWidth: 260)
                        Text(L10n.string("ui.steam.workshop_progress",
                                         GameFormatting.bytes(completed),
                                         GameFormatting.bytes(transfer.totalBytes)))
                    } else {
                        ProgressView().controlSize(.mini)
                    }
                } else if let transfer, transfer.state == .failed || transfer.state == .cancelled,
                          !transfer.message.isEmpty {
                    Text(L10n.message(transfer.message))
                }
            }
        } accessory: {
            HStack(spacing: 8) {
                if downloading {
                    GlassCapsuleButton(title: L10n.string("ui.common.cancel"), systemImage: "xmark",
                                       accessibilityLabel: L10n.string("ui.steam.workshop_cancel_named", item.title),
                                       identifier: "workshop-item-cancel") {
                        workshop.cancel()
                    }
                } else if item.manifestId == nil && installed == nil {
                    Text(L10n.string("ui.steam.workshop_unavailable"))
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.tertiary)
                } else {
                    if let manifest = item.manifestId, installed?.manifestId != manifest {
                        let updating = installed != nil
                        AccentCapsuleButton(
                            title: L10n.string(updating ? "model.game.update" : "model.game.download"),
                            systemImage: "arrow.down",
                            accessibilityLabel: L10n.string(updating ? "ui.steam.workshop_update_named"
                                                                       : "ui.steam.workshop_download_named",
                                                             item.title),
                            identifier: "workshop-item-download"
                        ) {
                            workshop.download(item)
                        }
                        .disabled(active)
                    }
                    if installed != nil {
                        GlassCapsuleButton(title: L10n.string("ui.steam.workshop_remove"), systemImage: "trash",
                                           accessibilityLabel: L10n.string("ui.steam.workshop_remove_named", item.title),
                                           identifier: "workshop-item-remove") {
                            workshop.remove(item)
                        }
                        .disabled(active)
                    }
                }
            }
        }
    }

    private func workshopDetail(_ item: WorkshopItemInfo, installed: WorkshopInstalled?) -> String {
        var parts: [String] = []
        if let installed {
            parts.append(L10n.string("ui.steam.workshop_installed"))
            if installed.size > 0 { parts.append(GameFormatting.bytes(installed.size)) }
            if let manifest = item.manifestId, manifest != installed.manifestId {
                parts.append(L10n.string("ui.steam.workshop_update_available"))
            }
        } else {
            if item.fileSize > 0 { parts.append(GameFormatting.bytes(item.fileSize)) }
            if item.updatedAt > 0 {
                parts.append(GameFormatting.lastPlayed(Date(timeIntervalSince1970: TimeInterval(item.updatedAt))))
            }
        }
        return parts.map { $0.replacingOccurrences(of: " ", with: "\u{00A0}") }.joined(separator: " · ")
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
