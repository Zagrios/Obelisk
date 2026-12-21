import SwiftUI

/// The Steam Workshop section of a game's page. Steam confirms subscriptions
/// and revisions; downloads stage content locally and only publish the exact
/// current revision. The UI never claims the game loaded Workshop content.
struct WorkshopSectionView: View {
    enum Tab: String, CaseIterable, Identifiable {
        case browse, subscriptions

        var id: String { rawValue }

        var title: String {
            switch self {
            case .browse: L10n.string("ui.workshop.browse")
            case .subscriptions: L10n.string("ui.workshop.subscriptions")
            }
        }
    }

    @Bindable var workshop: WorkshopModel
    let appId: UInt32
    let gameName: String

    @State private var tab: Tab = .browse
    @State private var query = ""
    @State private var selection: WorkshopSelection?
    @State private var started = false
    @Environment(\.colorScheme) private var colorScheme

    private static var columns: [GridItem] {
        [GridItem(.adaptive(minimum: 260), spacing: 16, alignment: .top)]
    }

    var body: some View {
        GamePageSection(title: L10n.string("ui.workshop.title")) {
            VStack(alignment: .leading, spacing: 14) {
                controls
                if let storage = workshop.storageError(appId: appId) {
                    SheetNotice(kind: .failure, text: storage)
                }
                switch tab {
                case .browse: browseContent
                case .subscriptions: subscriptionsContent
                }
                disclaimer
            }
        }
        .task(id: appId) { await startIfNeeded() }
        .sheet(item: $selection) { selected in
            WorkshopItemDetailView(workshop: workshop, appId: appId, gameName: gameName,
                                   fileId: selected.fileId, fallback: selected.fallback)
        }
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                Picker(L10n.string("ui.workshop.tab"), selection: $tab) {
                    ForEach(Tab.allCases) { tab in
                        Text(tab.title).tag(tab)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(maxWidth: 280)
                Spacer(minLength: 0)
                StorefrontGlassButton(systemName: "arrow.clockwise", size: 13,
                                      label: L10n.string("ui.workshop.refresh"),
                                      help: L10n.string("ui.workshop.refresh_help"),
                                      identifier: "workshop-refresh") {
                    refresh()
                }
                .disabled(workshop.isLoadingSubscriptions(appId: appId) || workshop.browseState(appId: appId).isLoading)
            }
            if tab == .browse {
                HStack(spacing: 10) {
                    TextField(L10n.string("ui.workshop.search_placeholder"), text: $query)
                        .textFieldStyle(.roundedBorder)
                        .onSubmit { search(page: 1) }
                    GlassCapsuleButton(title: L10n.string("ui.workshop.search"), systemImage: "magnifyingglass",
                                       identifier: "workshop-search", action: { search(page: 1) })
                }
            }
        }
    }

    @ViewBuilder private var browseContent: some View {
        let state = workshop.browseState(appId: appId)
        if state.isLoading && state.items.isEmpty {
            ProgressView(L10n.string("ui.workshop.loading")).controlSize(.small)
        } else if let error = state.error, state.items.isEmpty {
            SheetFailure(message: error) {
                GlassCapsuleButton(title: L10n.string("ui.common.retry"), systemImage: "arrow.clockwise",
                                   identifier: "workshop-browse-retry",
                                   action: { search(page: state.page) })
            }
            .frame(minHeight: 140)
        } else if state.items.isEmpty {
            Text(L10n.string("ui.workshop.no_items"))
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
        } else {
            if let error = state.error { SheetNotice(kind: .failure, text: error) }
            LazyVGrid(columns: Self.columns, alignment: .leading, spacing: 16) {
                ForEach(state.items) { item in
                    WorkshopItemCard(workshop: workshop, appId: appId, item: item) {
                        selection = WorkshopSelection(fileId: item.fileId, fallback: item)
                    }
                }
            }
            pager(state: state)
        }
    }

    private func pager(state: WorkshopModel.BrowseState) -> some View {
        HStack(spacing: 12) {
            GlassCapsuleButton(title: L10n.string("ui.workshop.previous_page"), systemImage: "chevron.left",
                               identifier: "workshop-previous-page",
                               action: { search(page: max(state.page - 1, WorkshopModel.firstPage)) })
                .disabled(state.page <= WorkshopModel.firstPage || state.isLoading)
            Text(L10n.string("ui.workshop.page", Int64(state.page)))
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
                .monospacedDigit()
            GlassCapsuleButton(title: L10n.string("ui.workshop.next_page"), systemImage: "chevron.right",
                               identifier: "workshop-next-page",
                               action: { search(page: state.page + 1) })
                .disabled(state.isLoading || state.items.isEmpty)
            if state.isLoading { ProgressView().controlSize(.small) }
        }
    }

    @ViewBuilder private var subscriptionsContent: some View {
        let entries = workshop.subscriptions(appId: appId)
        let loading = workshop.isLoadingSubscriptions(appId: appId)
        let error = workshop.subscriptionsError(appId: appId)
        if loading && entries.isEmpty {
            ProgressView(L10n.string("ui.workshop.loading_subscriptions")).controlSize(.small)
        } else if let error, entries.isEmpty {
            SheetFailure(message: error) {
                GlassCapsuleButton(title: L10n.string("ui.common.retry"), systemImage: "arrow.clockwise",
                                   identifier: "workshop-subscriptions-retry",
                                   action: { Task { await workshop.refreshSubscriptions(appId: appId) } })
            }
            .frame(minHeight: 140)
        } else if entries.isEmpty {
            Text(L10n.string("ui.workshop.no_subscriptions"))
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
        } else {
            if let error { SheetNotice(kind: .failure, text: error) }
            VStack(spacing: 10) {
                ForEach(entries) { entry in
                    WorkshopSubscriptionRow(workshop: workshop, appId: appId, entry: entry) {
                        selection = WorkshopSelection(fileId: entry.fileId, fallback: nil)
                    }
                }
            }
        }
    }

    private var disclaimer: some View {
        Text(L10n.string("ui.workshop.disclaimer"))
            .font(.system(size: 11))
            .foregroundStyle(.tertiary)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func startIfNeeded() async {
        workshop.prepare(appId: appId)
        guard !started else { return }
        started = true
        await workshop.refreshSubscriptions(appId: appId)
        await workshop.search(appId: appId, query: query, page: WorkshopModel.firstPage)
    }

    private func search(page: UInt32) {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        Task { await workshop.search(appId: appId, query: trimmed, page: page) }
    }

    private func refresh() {
        if tab == .browse {
            let state = workshop.browseState(appId: appId)
            Task {
                await workshop.refreshSubscriptions(appId: appId)
                await workshop.search(appId: appId, query: state.query, page: state.page)
            }
        } else {
            Task { await workshop.refreshSubscriptions(appId: appId) }
        }
    }
}

struct WorkshopSelection: Identifiable {
    let fileId: UInt64
    let fallback: WorkshopItemRecord?
    var id: UInt64 { fileId }
}

/// A Workshop item in the browse grid.
struct WorkshopItemCard: View {
    @Bindable var workshop: WorkshopModel
    let appId: UInt32
    let item: WorkshopItemRecord
    let open: () -> Void
    @State private var isHovered = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let content = workshop.contentState(appId: appId, fileId: item.fileId)
        let palette = ObeliskPalette(colorScheme: colorScheme)
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        Button(action: open) {
            VStack(alignment: .leading, spacing: 10) {
                WorkshopPreview(url: item.previewUrl, maxPixelSize: 420)
                    .aspectRatio(16.0 / 9.0, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                Text(item.title.isEmpty ? String(item.fileId) : item.title)
                    .font(.system(size: 14, weight: .semibold))
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                HStack(spacing: 8) {
                    if item.size > 0 {
                        Text(GameFormatting.bytes(item.size))
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                            .monospacedDigit()
                    }
                    if content.subscribed {
                        WorkshopStatusBadge(state: content)
                    }
                }
                Spacer(minLength: 0)
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(isHovered ? ObeliskStyle.accent.opacity(0.1) : palette.surface, in: shape)
            .overlay {
                shape.strokeBorder(isHovered ? ObeliskStyle.accent.opacity(0.7) : palette.border,
                                   lineWidth: isHovered ? 1.5 : 1)
            }
            .contentShape(shape)
        }
        .obeliskButtonStyle(.plain)
        .onHover { isHovered = $0 }
        .animation(.easeOut(duration: 0.15), value: isHovered)
        .accessibilityIdentifier("workshop-item-\(item.fileId)")
        .accessibilityLabel(item.title)
        .accessibilityValue(WorkshopModel.statusLabel(content))
    }
}

/// A subscribed item row with its content actions.
struct WorkshopSubscriptionRow: View {
    @Bindable var workshop: WorkshopModel
    let appId: UInt32
    let entry: WorkshopSubscriptionEntry
    let open: () -> Void

    var body: some View {
        let content = entry.content
        let busy = workshop.isBusy(appId: appId, fileId: entry.fileId)
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 14) {
                Button(action: open) {
                    WorkshopPreview(url: entry.previewUrl, maxPixelSize: 220)
                        .frame(width: 112, height: 63)
                        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                }
                .obeliskButtonStyle(.plain)
                .accessibilityIdentifier("workshop-subscription-\(entry.fileId)")
                VStack(alignment: .leading, spacing: 4) {
                    Text(entry.title)
                        .font(.system(size: 14, weight: .semibold))
                    HStack(spacing: 8) {
                        WorkshopStatusBadge(state: content)
                        if let size = entry.sizeBytes, size > 0 {
                            Text(GameFormatting.bytes(size))
                                .font(.system(size: 11))
                                .foregroundStyle(.secondary)
                                .monospacedDigit()
                        }
                    }
                    if let failure = content.failure {
                        Text(failure.message)
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if busy { ProgressView().controlSize(.small) }
            }
            if let error = workshop.actionError(appId: appId, fileId: entry.fileId) {
                Text(error).font(.system(size: 11)).foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 10) {
                WorkshopContentActions(workshop: workshop, appId: appId, fileId: entry.fileId,
                                       content: content, busy: busy, identifierPrefix: "workshop-row")
                Spacer(minLength: 0)
                GlassCapsuleButton(title: L10n.string("ui.workshop.details"), systemImage: "info.circle",
                                   identifier: "workshop-row-details-\(entry.fileId)", action: open)
                GlassCapsuleButton(title: L10n.string("ui.workshop.unsubscribe"),
                                   systemImage: "minus.circle", identifier: "workshop-row-unsubscribe-\(entry.fileId)") {
                    Task { try? await workshop.unsubscribe(appId: appId, fileId: entry.fileId) }
                }
                .disabled(busy)
            }
        }
        .modifier(GamePageCard(padding: 14))
    }
}

/// Download, update and retry controls for one item's current content state.
struct WorkshopContentActions: View {
    @Bindable var workshop: WorkshopModel
    let appId: UInt32
    let fileId: UInt64
    let content: WorkshopContentState
    let busy: Bool
    let identifierPrefix: String

    var body: some View {
        switch content.status {
        case .notSubscribed, .ready, .downloading:
            EmptyView()
        case .subscribed:
            GlassCapsuleButton(title: L10n.string("ui.workshop.download"), systemImage: "arrow.down.circle",
                               identifier: "\(identifierPrefix)-download-\(fileId)") {
                _ = try? workshop.download(appId: appId, fileId: fileId)
            }
            .disabled(busy)
        case .updateAvailable:
            GlassCapsuleButton(title: L10n.string("ui.workshop.update"), systemImage: "arrow.triangle.2.circlepath",
                               identifier: "\(identifierPrefix)-update-\(fileId)") {
                _ = try? workshop.update(appId: appId, fileId: fileId)
            }
            .disabled(busy)
        case .updateFailed, .downloadFailed:
            GlassCapsuleButton(title: L10n.string("ui.workshop.retry"), systemImage: "arrow.clockwise",
                               identifier: "\(identifierPrefix)-retry-\(fileId)") {
                _ = try? workshop.retry(appId: appId, fileId: fileId)
            }
            .disabled(busy)
        }
    }
}

struct WorkshopStatusBadge: View {
    let state: WorkshopContentState

    var body: some View {
        HStack(spacing: 5) {
            if state.isDownloading {
                ProgressView().controlSize(.mini)
            } else {
                Image(systemName: symbol)
                    .font(.system(size: 10, weight: .semibold))
            }
            Text(WorkshopModel.statusLabel(state))
                .font(.system(size: 10, weight: .medium))
                .lineLimit(1)
        }
        .foregroundStyle(state.isReady ? Color.green : .secondary)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(.primary.opacity(0.06), in: Capsule())
        .accessibilityElement(children: .combine)
    }

    private var symbol: String {
        switch state.status {
        case .ready: "checkmark.circle.fill"
        case .subscribed: "bookmark"
        case .downloading: "arrow.down.circle"
        case .updateAvailable: "arrow.triangle.2.circlepath"
        case .updateFailed, .downloadFailed: "exclamationmark.triangle"
        case .notSubscribed: "minus.circle"
        }
    }
}

/// A Workshop item's preview image, using the shared decoded artwork cache.
struct WorkshopPreview: View {
    let url: String
    let maxPixelSize: Int

    var body: some View {
        CachedArtwork(url: URL(string: url), maxPixelSize: maxPixelSize) { image in
            image.resizable().scaledToFill()
        } placeholder: {
            ZStack {
                Rectangle().fill(.primary.opacity(0.06))
                Image(systemName: "puzzlepiece.extension")
                    .font(.system(size: 22))
                    .foregroundStyle(.secondary)
            }
        }
        .clipped()
        .accessibilityHidden(true)
    }
}
