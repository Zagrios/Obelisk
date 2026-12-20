import AppKit
import SwiftUI

/// Native Steam Workshop navigator embedded on Workshop-enabled Steam game pages.
struct SteamWorkshopView: View {
    @Bindable var model: SteamModel
    let game: SteamGame

    private enum Mode: Hashable {
        case subscribed
        case browse
    }

    @State private var mode: Mode = .subscribed
    @State private var subscribed: [WorkshopItemInfo] = []
    @State private var isLoadingSubscribed = false
    @State private var subscribedError: String?

    @State private var searchQuery = ""
    @State private var submittedQuery = ""
    @State private var sortOrder: WorkshopSortOrder = .trending
    @State private var browseItems: [WorkshopItemInfo] = []
    @State private var browseTotal: UInt32 = 0
    @State private var browsePage: UInt32 = 1
    @State private var isLoadingBrowse = false
    @State private var browseError: String?
    @State private var hasLoadedBrowse = false

    @State private var isSyncing = false
    @State private var syncBanner: String?
    @State private var actionError: String?
    @State private var busyItemIds: Set<UInt64> = []
    @State private var selectedItem: WorkshopItemInfo?
    @State private var showingSteamWeb = false
    @State private var webItemId: UInt64?

    @Namespace private var modeHighlight

    private static var browseColumns: [GridItem] {
        [GridItem(.adaptive(minimum: 250), spacing: 16, alignment: .top)]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            toolbar
            if let syncBanner {
                statusBanner(syncBanner, isError: false) { self.syncBanner = nil }
            }
            if let actionError {
                statusBanner(actionError, isError: true) { self.actionError = nil }
            }
            switch mode {
            case .subscribed:
                subscribedContent
            case .browse:
                browseContent
            }
        }
        .task(id: game.appId) {
            resetForGameChange()
            await loadSubscribed()
        }
        .sheet(item: $selectedItem) { item in
            SteamWorkshopItemSheet(
                model: model,
                game: game,
                item: item,
                isBusy: busyItemIds.contains(item.publishedFileId),
                onToggleSubscription: { target in
                    await toggleSubscription(target)
                },
                onOpenOnSteam: { itemId in
                    selectedItem = nil
                    webItemId = itemId
                    showingSteamWeb = true
                }
            )
        }
        .sheet(isPresented: $showingSteamWeb) {
            WebPagePanel(
                start: { await model.workshopPage(appId: game.appId, itemId: webItemId) },
                close: { showingSteamWeb = false },
                showsCloseButton: true,
                placeholderTitle: "\(game.name) — \(L10n.string("ui.game.workshop"))",
                identifier: "steam-workshop-web",
                isPanel: false,
                store: .steam
            )
            .frame(minWidth: 960, idealWidth: 1120, minHeight: 680, idealHeight: 760)
        }
    }

    // MARK: - Toolbar

    private var toolbar: some View {
        HStack(spacing: 12) {
            HStack(spacing: 2) {
                modePill(
                    .subscribed,
                    icon: "tray.full.fill",
                    title: subscribed.isEmpty
                        ? L10n.string("ui.workshop.subscribed")
                        : "\(L10n.string("ui.workshop.subscribed")) (\(subscribed.count))"
                )
                modePill(
                    .browse,
                    icon: "safari.fill",
                    title: L10n.string("ui.workshop.browse")
                )
            }
            .padding(3)
            .frame(height: 34)
            .modifier(StorefrontControlGlass(interactive: false))

            Spacer(minLength: 8)

            Button {
                Task { await syncAllSubscribed() }
            } label: {
                HStack(spacing: 6) {
                    if isSyncing {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: "arrow.triangle.2.circlepath")
                            .font(.system(size: 12, weight: .semibold))
                    }
                    Text(isSyncing
                         ? L10n.string("ui.workshop.syncing")
                         : L10n.string("ui.workshop.sync_mods"))
                        .font(.system(size: 12, weight: .semibold))
                }
            }
            .obeliskButtonStyle(.glass)
            .controlSize(.small)
            .disabled(isSyncing)
            .pointerCursor()

            Button {
                webItemId = nil
                showingSteamWeb = true
            } label: {
                Label(L10n.string("ui.workshop.open_on_steam"), systemImage: "arrow.up.right")
                    .font(.system(size: 12, weight: .semibold))
            }
            .obeliskButtonStyle(.glass)
            .controlSize(.small)
            .pointerCursor()
        }
    }

    private func modePill(_ target: Mode, icon: String, title: String) -> some View {
        let isChosen = mode == target
        return Button {
            withAnimation(.snappy(duration: 0.2)) { mode = target }
            if target == .browse && !hasLoadedBrowse {
                Task { await loadBrowse(reset: true) }
            }
        } label: {
            HStack(spacing: 5) {
                Image(systemName: icon)
                    .font(.system(size: 11, weight: .semibold))
                Text(title)
                    .font(.system(size: 12, weight: .semibold))
            }
            .foregroundStyle(isChosen ? AnyShapeStyle(Color(nsColor: .windowBackgroundColor))
                             : AnyShapeStyle(.secondary))
            .padding(.horizontal, 12)
            .frame(maxHeight: .infinity)
            .background {
                if isChosen {
                    Capsule()
                        .fill(Color(nsColor: .labelColor).opacity(0.9))
                        .matchedGeometryEffect(id: "workshop-mode", in: modeHighlight)
                }
            }
            .contentShape(.capsule)
        }
        .obeliskButtonStyle(.plain)
        .pointerCursor()
    }

    private func statusBanner(_ message: String, isError: Bool, dismiss: @escaping () -> Void) -> some View {
        HStack(spacing: 10) {
            Image(systemName: isError ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                .foregroundStyle(isError ? Color.orange : Color.green)
                .font(.system(size: 13))
            Text(message)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.primary)
            Spacer(minLength: 8)
            Button(action: dismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(.secondary)
            }
            .obeliskButtonStyle(.plain)
            .pointerCursor()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill((isError ? Color.orange : Color.green).opacity(0.12))
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .stroke((isError ? Color.orange : Color.green).opacity(0.28), lineWidth: 1)
                )
        )
    }

    // MARK: - Subscribed Tab

    @ViewBuilder
    private var subscribedContent: some View {
        if isLoadingSubscribed && subscribed.isEmpty {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(L10n.string("ui.workshop.loading"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
            }
        } else if let error = subscribedError, subscribed.isEmpty {
            HStack(spacing: 10) {
                Text(error).font(.system(size: 12)).foregroundStyle(.secondary)
                Button(L10n.string("ui.common.retry")) {
                    Task { await loadSubscribed() }
                }
                .obeliskButtonStyle(.glass)
                .controlSize(.small)
            }
        } else if subscribed.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                Text(L10n.string("ui.workshop.empty_subscribed_title"))
                    .font(.system(size: 14, weight: .semibold))
                Text(L10n.string("ui.workshop.empty_subscribed_body"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                Button {
                    withAnimation(.snappy(duration: 0.2)) { mode = .browse }
                    if !hasLoadedBrowse {
                        Task { await loadBrowse(reset: true) }
                    }
                } label: {
                    Label(L10n.string("ui.workshop.browse"), systemImage: "safari.fill")
                        .font(.system(size: 12, weight: .semibold))
                }
                .obeliskButtonStyle(.glass)
                .controlSize(.small)
                .pointerCursor()
            }
            .modifier(GamePageCard())
        } else {
            VStack(spacing: 10) {
                ForEach(subscribed) { item in
                    subscribedRow(item)
                }
            }
        }
    }

    private func subscribedRow(_ item: WorkshopItemInfo) -> some View {
        let isBusy = busyItemIds.contains(item.publishedFileId)
        return HStack(spacing: 14) {
            WorkshopThumbnail(urlString: item.previewUrl)
                .frame(width: 96, height: 54)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

            VStack(alignment: .leading, spacing: 4) {
                Text(item.title.isEmpty ? "#\(item.publishedFileId)" : item.title)
                    .font(.system(size: 14, weight: .semibold))
                    .lineLimit(1)

                HStack(spacing: 8) {
                    statusPill(for: item)
                    if item.fileSize > 0 {
                        Text(GameFormatting.bytes(item.fileSize))
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                    }
                    if item.timeUpdated > 0 {
                        Text("·")
                            .font(.system(size: 11))
                            .foregroundStyle(.tertiary)
                        Text(
                            Date(timeIntervalSince1970: TimeInterval(item.timeUpdated)),
                            format: .dateTime.day().month(.abbreviated).year().locale(L10n.locale)
                        )
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                    }
                }
            }

            Spacer(minLength: 10)

            HStack(spacing: 8) {
                if !item.isInstalled || item.needsUpdate {
                    Button {
                        Task { await downloadSingle(item) }
                    } label: {
                        if isBusy {
                            ProgressView().controlSize(.small)
                        } else {
                            Label(
                                item.needsUpdate
                                    ? L10n.string("ui.workshop.update")
                                    : L10n.string("ui.workshop.download"),
                                systemImage: "arrow.down.circle"
                            )
                            .font(.system(size: 11, weight: .semibold))
                        }
                    }
                    .obeliskButtonStyle(.glass)
                    .controlSize(.small)
                    .disabled(isBusy)
                    .pointerCursor()
                }

                if let localPath = item.localPath {
                    Button {
                        NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: localPath)
                    } label: {
                        Image(systemName: "folder")
                            .font(.system(size: 12, weight: .medium))
                    }
                    .obeliskButtonStyle(.glass)
                    .controlSize(.small)
                    .help(L10n.string("ui.game.show_files"))
                    .pointerCursor()
                }

                Button {
                    Task { await toggleSubscription(item) }
                } label: {
                    if isBusy {
                        ProgressView().controlSize(.small)
                    } else {
                        Text(L10n.string("ui.workshop.unsubscribe"))
                            .font(.system(size: 11, weight: .semibold))
                    }
                }
                .obeliskButtonStyle(.glass)
                .controlSize(.small)
                .disabled(isBusy)
                .pointerCursor()
            }
        }
        .modifier(GamePageCard())
        .contentShape(Rectangle())
        .onTapGesture { selectedItem = item }
        .pointerCursor()
    }

    private func statusPill(for item: WorkshopItemInfo) -> some View {
        let (label, icon, tint): (String, String, Color) = {
            if item.isInstalled && item.needsUpdate {
                return (L10n.string("ui.workshop.status.update_available"), "arrow.triangle.2.circlepath", .orange)
            }
            if item.isInstalled {
                return (L10n.string("ui.workshop.status.installed"), "checkmark.circle.fill", .green)
            }
            return (L10n.string("ui.workshop.status.not_downloaded"), "icloud.and.arrow.down", .secondary)
        }()
        return HStack(spacing: 4) {
            Image(systemName: icon)
                .font(.system(size: 10, weight: .semibold))
            Text(label)
                .font(.system(size: 10, weight: .semibold))
        }
        .foregroundStyle(tint)
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(Capsule().fill(tint.opacity(0.14)))
    }

    // MARK: - Browse Tab

    private var browseContent: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 10) {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                    TextField(L10n.string("ui.workshop.search_placeholder"), text: $searchQuery)
                        .textFieldStyle(.plain)
                        .font(.system(size: 13))
                        .onSubmit {
                            submittedQuery = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
                            Task { await loadBrowse(reset: true) }
                        }
                    if !searchQuery.isEmpty {
                        Button {
                            searchQuery = ""
                            if !submittedQuery.isEmpty {
                                submittedQuery = ""
                                Task { await loadBrowse(reset: true) }
                            }
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 12))
                                .foregroundStyle(.secondary)
                        }
                        .obeliskButtonStyle(.plain)
                        .pointerCursor()
                    }
                }
                .padding(.horizontal, 12)
                .frame(height: 34)
                .modifier(StorefrontControlGlass(interactive: false))

                Picker("", selection: $sortOrder) {
                    Text(L10n.string("ui.workshop.sort.trending")).tag(WorkshopSortOrder.trending)
                    Text(L10n.string("ui.workshop.sort.most_subscribed")).tag(WorkshopSortOrder.mostSubscribed)
                    Text(L10n.string("ui.workshop.sort.top_rated")).tag(WorkshopSortOrder.topRated)
                    Text(L10n.string("ui.workshop.sort.most_recent")).tag(WorkshopSortOrder.mostRecent)
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .frame(width: 170)
                .onChange(of: sortOrder) { _, _ in
                    Task { await loadBrowse(reset: true) }
                }
            }

            if isLoadingBrowse && browseItems.isEmpty {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(L10n.string("ui.workshop.loading"))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                }
            } else if let error = browseError, browseItems.isEmpty {
                HStack(spacing: 10) {
                    Text(error).font(.system(size: 12)).foregroundStyle(.secondary)
                    Button(L10n.string("ui.common.retry")) {
                        Task { await loadBrowse(reset: true) }
                    }
                    .obeliskButtonStyle(.glass)
                    .controlSize(.small)
                }
            } else if browseItems.isEmpty {
                Text(L10n.string("ui.workshop.no_results"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
            } else {
                LazyVGrid(columns: Self.browseColumns, alignment: .leading, spacing: 16) {
                    ForEach(browseItems) { item in
                        browseCard(item)
                    }
                }

                if UInt32(browseItems.count) < browseTotal {
                    HStack {
                        Spacer()
                        Button {
                            Task { await loadBrowse(reset: false) }
                        } label: {
                            if isLoadingBrowse {
                                ProgressView().controlSize(.small)
                            } else {
                                Text(L10n.string("ui.workshop.load_more"))
                                    .font(.system(size: 12, weight: .semibold))
                            }
                        }
                        .obeliskButtonStyle(.glass)
                        .controlSize(.regular)
                        .disabled(isLoadingBrowse)
                        .pointerCursor()
                        Spacer()
                    }
                    .padding(.top, 4)
                }
            }
        }
    }

    private func browseCard(_ item: WorkshopItemInfo) -> some View {
        let isBusy = busyItemIds.contains(item.publishedFileId)
        return VStack(alignment: .leading, spacing: 10) {
            WorkshopThumbnail(urlString: item.previewUrl)
                .aspectRatio(16 / 9, contentMode: .fill)
                .frame(maxWidth: .infinity)
                .frame(height: 136)
                .clipped()
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

            VStack(alignment: .leading, spacing: 4) {
                Text(item.title.isEmpty ? "#\(item.publishedFileId)" : item.title)
                    .font(.system(size: 14, weight: .semibold))
                    .lineLimit(1)

                let summary = WorkshopBBCode.plainSummary(
                    item.shortDescription.isEmpty ? item.description : item.shortDescription
                )
                if !summary.isEmpty {
                    Text(summary)
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .frame(minHeight: 28, alignment: .topLeading)
                }
            }

            HStack(spacing: 8) {
                if item.subscriptions > 0 {
                    Label(WorkshopFormatting.compactCount(item.subscriptions), systemImage: "person.2.fill")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(.secondary)
                }
                if item.votesUp + item.votesDown > 0 {
                    Label {
                        Text(Double(item.voteScore), format: .percent.precision(.fractionLength(0)))
                    } icon: {
                        Image(systemName: "hand.thumbsup.fill")
                    }
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 4)
                if item.fileSize > 0 {
                    Text(GameFormatting.bytes(item.fileSize))
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(.secondary)
                }
            }

            Button {
                Task { await toggleSubscription(item) }
            } label: {
                HStack(spacing: 6) {
                    if isBusy {
                        ProgressView().controlSize(.small)
                    } else if item.isSubscribed {
                        Image(systemName: "checkmark.circle.fill")
                            .foregroundStyle(.green)
                    } else {
                        Image(systemName: "plus.circle.fill")
                    }
                    Text(
                        isBusy
                            ? (item.isSubscribed
                                ? L10n.string("ui.workshop.removing")
                                : L10n.string("ui.workshop.downloading"))
                            : (item.isSubscribed
                                ? L10n.string("ui.workshop.subscribed_state")
                                : L10n.string("ui.workshop.subscribe"))
                    )
                    .font(.system(size: 12, weight: .semibold))
                }
                .frame(maxWidth: .infinity)
            }
            .obeliskButtonStyle(.glass)
            .controlSize(.small)
            .disabled(isBusy)
            .pointerCursor()
        }
        .modifier(GamePageCard())
        .contentShape(Rectangle())
        .onTapGesture { selectedItem = item }
        .pointerCursor()
    }

    // MARK: - Actions

    private func resetForGameChange() {
        mode = .subscribed
        subscribed = []
        subscribedError = nil
        browseItems = []
        browseTotal = 0
        browsePage = 1
        browseError = nil
        hasLoadedBrowse = false
        searchQuery = ""
        submittedQuery = ""
        syncBanner = nil
        actionError = nil
        busyItemIds = []
        selectedItem = nil
    }

    private func loadSubscribed() async {
        isLoadingSubscribed = true
        subscribedError = nil
        let appId = game.appId
        do {
            let items = try await model.workshopSubscribed(appId: appId)
            guard game.appId == appId else { return }
            subscribed = items
            isLoadingSubscribed = false
        } catch {
            guard game.appId == appId else { return }
            subscribedError = SteamModel.message(error)
            isLoadingSubscribed = false
        }
    }

    private func loadBrowse(reset: Bool) async {
        let appId = game.appId
        let nextPage: UInt32 = reset ? 1 : browsePage + 1
        isLoadingBrowse = true
        browseError = nil
        do {
            let result = try await model.workshopBrowse(
                appId: appId,
                search: submittedQuery,
                sort: sortOrder,
                page: nextPage
            )
            guard game.appId == appId else { return }
            if reset {
                browseItems = result.items
            } else {
                let existing = Set(browseItems.map(\.publishedFileId))
                browseItems.append(contentsOf: result.items.filter { !existing.contains($0.publishedFileId) })
            }
            browseTotal = result.total
            browsePage = nextPage
            hasLoadedBrowse = true
            isLoadingBrowse = false
        } catch {
            guard game.appId == appId else { return }
            browseError = SteamModel.message(error)
            isLoadingBrowse = false
        }
    }

    private func syncAllSubscribed() async {
        guard !isSyncing else { return }
        isSyncing = true
        actionError = nil
        syncBanner = nil
        let appId = game.appId
        do {
            let summary = try await model.workshopSync(appId: appId)
            guard game.appId == appId else { return }
            await loadSubscribed()
            let changed = summary.downloadedCount + summary.updatedCount
            if summary.failedCount > 0 {
                syncBanner = L10n.string(
                    "ui.workshop.sync_partial",
                    Int(summary.installedCount),
                    Int(summary.failedCount)
                )
            } else if changed > 0 {
                syncBanner = L10n.string("ui.workshop.sync_downloaded", Int(changed))
            } else {
                syncBanner = L10n.string("ui.workshop.sync_up_to_date")
            }
        } catch {
            guard game.appId == appId else { return }
            actionError = SteamModel.message(error)
        }
        isSyncing = false
    }

    private func downloadSingle(_ item: WorkshopItemInfo) async {
        let id = item.publishedFileId
        guard !busyItemIds.contains(id) else { return }
        busyItemIds.insert(id)
        actionError = nil
        defer { busyItemIds.remove(id) }
        do {
            let updated = try await model.workshopSubscribe(appId: game.appId, itemId: id)
            replaceItem(updated)
        } catch {
            actionError = SteamModel.message(error)
        }
    }

    private func toggleSubscription(_ item: WorkshopItemInfo) async {
        let id = item.publishedFileId
        guard !busyItemIds.contains(id) else { return }
        busyItemIds.insert(id)
        actionError = nil
        defer { busyItemIds.remove(id) }
        do {
            if item.isSubscribed {
                try await model.workshopUnsubscribe(appId: game.appId, itemId: id)
                subscribed.removeAll { $0.publishedFileId == id }
                var unsubscribed = item
                unsubscribed.isSubscribed = false
                unsubscribed.isInstalled = false
                unsubscribed.needsUpdate = false
                unsubscribed.localPath = nil
                updateBrowseAndSelection(unsubscribed)
            } else {
                let installed = try await model.workshopSubscribe(appId: game.appId, itemId: id)
                replaceItem(installed)
            }
        } catch {
            actionError = SteamModel.message(error)
        }
    }

    private func replaceItem(_ item: WorkshopItemInfo) {
        if let idx = subscribed.firstIndex(where: { $0.publishedFileId == item.publishedFileId }) {
            subscribed[idx] = item
        } else if item.isSubscribed {
            subscribed.insert(item, at: 0)
        }
        updateBrowseAndSelection(item)
    }

    private func updateBrowseAndSelection(_ item: WorkshopItemInfo) {
        if let idx = browseItems.firstIndex(where: { $0.publishedFileId == item.publishedFileId }) {
            browseItems[idx] = item
        }
        if selectedItem?.publishedFileId == item.publishedFileId {
            selectedItem = item
        }
    }
}

// MARK: - Detail Sheet

private struct SteamWorkshopItemSheet: View {
    @Bindable var model: SteamModel
    let game: SteamGame
    let item: WorkshopItemInfo
    let isBusy: Bool
    let onToggleSubscription: (WorkshopItemInfo) async -> Void
    let onOpenOnSteam: (UInt64) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var selectedPreview: String = ""
    @State private var dependencies: [WorkshopItemInfo] = []
    @State private var isLoadingDependencies = false

    private var gallery: [String] {
        var urls: [String] = []
        if !item.previewUrl.isEmpty { urls.append(item.previewUrl) }
        for url in item.previewImages where !url.isEmpty && !urls.contains(url) {
            urls.append(url)
        }
        return urls
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Text(item.title.isEmpty ? "#\(item.publishedFileId)" : item.title)
                    .font(.system(size: 16, weight: .semibold))
                    .lineLimit(1)
                Spacer()
                Button { dismiss() } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 18))
                        .foregroundStyle(.secondary)
                }
                .obeliskButtonStyle(.plain)
                .pointerCursor()
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    if let activeURL = selectedPreview.isEmpty ? gallery.first : selectedPreview {
                        WorkshopThumbnail(urlString: activeURL)
                            .aspectRatio(16 / 9, contentMode: .fit)
                            .frame(maxWidth: .infinity)
                            .frame(maxHeight: 320)
                            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    }

                    if gallery.count > 1 {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(gallery, id: \.self) { url in
                                    let isActive = (selectedPreview.isEmpty ? gallery.first : selectedPreview) == url
                                    WorkshopThumbnail(urlString: url)
                                        .frame(width: 96, height: 54)
                                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                                .stroke(isActive ? Color.accentColor : Color.clear, lineWidth: 2)
                                        )
                                        .onTapGesture { selectedPreview = url }
                                        .pointerCursor()
                                }
                            }
                        }
                    }

                    HStack(spacing: 14) {
                        if item.fileSize > 0 {
                            Label(GameFormatting.bytes(item.fileSize), systemImage: "internaldrive")
                        }
                        if item.subscriptions > 0 {
                            Label(WorkshopFormatting.compactCount(item.subscriptions), systemImage: "person.2.fill")
                        }
                        if item.views > 0 {
                            Label(WorkshopFormatting.compactCount(item.views), systemImage: "eye.fill")
                        }
                        if item.votesUp + item.votesDown > 0 {
                            Label {
                                Text(Double(item.voteScore), format: .percent.precision(.fractionLength(0)))
                            } icon: {
                                Image(systemName: "hand.thumbsup.fill")
                            }
                        }
                        if item.timeUpdated > 0 {
                            Label(
                                Date(timeIntervalSince1970: TimeInterval(item.timeUpdated))
                                    .formatted(.dateTime.day().month(.abbreviated).year().locale(L10n.locale)),
                                systemImage: "clock"
                            )
                        }
                    }
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(.secondary)

                    if !item.tags.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 6) {
                                ForEach(item.tags, id: \.self) { tag in
                                    Text(tag)
                                        .font(.system(size: 11, weight: .medium))
                                        .padding(.horizontal, 9)
                                        .padding(.vertical, 4)
                                        .background(Capsule().fill(Color.primary.opacity(0.08)))
                                }
                            }
                        }
                    }

                    let bodyText = WorkshopBBCode.plainDescription(
                        item.description.isEmpty ? item.shortDescription : item.description
                    )
                    if !bodyText.isEmpty {
                        Text(bodyText)
                            .font(.system(size: 13))
                            .foregroundStyle(.primary)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    if !item.dependencies.isEmpty {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(L10n.string("ui.workshop.required_items"))
                                .font(.system(size: 13, weight: .semibold))
                            if isLoadingDependencies {
                                ProgressView().controlSize(.small)
                            } else {
                                ForEach(dependencies) { dep in
                                    HStack {
                                        Text(dep.title.isEmpty ? "#\(dep.publishedFileId)" : dep.title)
                                            .font(.system(size: 12, weight: .medium))
                                        Spacer()
                                        if dep.isSubscribed {
                                            Label(L10n.string("ui.workshop.subscribed_state"), systemImage: "checkmark.circle.fill")
                                                .font(.system(size: 11, weight: .semibold))
                                                .foregroundStyle(.green)
                                        } else {
                                            Button(L10n.string("ui.workshop.subscribe")) {
                                                Task {
                                                    await onToggleSubscription(dep)
                                                    await loadDependencies()
                                                }
                                            }
                                            .obeliskButtonStyle(.glass)
                                            .controlSize(.small)
                                            .pointerCursor()
                                        }
                                    }
                                    .padding(10)
                                    .background(RoundedRectangle(cornerRadius: 8).fill(Color.primary.opacity(0.05)))
                                }
                            }
                        }
                    }
                }
                .padding(20)
            }

            Divider()

            HStack(spacing: 10) {
                Button {
                    onOpenOnSteam(item.publishedFileId)
                } label: {
                    Label(L10n.string("ui.workshop.open_on_steam"), systemImage: "arrow.up.right")
                }
                .obeliskButtonStyle(.glass)
                .pointerCursor()

                if let localPath = item.localPath {
                    Button {
                        NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: localPath)
                    } label: {
                        Label(L10n.string("ui.game.show_files"), systemImage: "folder")
                    }
                    .obeliskButtonStyle(.glass)
                    .pointerCursor()
                }

                Spacer()

                Button {
                    Task { await onToggleSubscription(item) }
                } label: {
                    HStack(spacing: 6) {
                        if isBusy {
                            ProgressView().controlSize(.small)
                        }
                        Text(
                            isBusy
                                ? (item.isSubscribed
                                    ? L10n.string("ui.workshop.removing")
                                    : L10n.string("ui.workshop.downloading"))
                                : (item.isSubscribed
                                    ? L10n.string("ui.workshop.unsubscribe")
                                    : L10n.string("ui.workshop.subscribe_and_download"))
                        )
                    }
                }
                .obeliskButtonStyle(.glass)
                .disabled(isBusy)
                .pointerCursor()
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)
        }
        .frame(minWidth: 640, idealWidth: 720, minHeight: 520, idealHeight: 620)
        .task(id: item.publishedFileId) {
            selectedPreview = gallery.first ?? ""
            await loadDependencies()
        }
    }

    private func loadDependencies() async {
        guard !item.dependencies.isEmpty else { return }
        isLoadingDependencies = true
        dependencies = (try? await model.workshopItemDetails(appId: game.appId, ids: item.dependencies)) ?? []
        isLoadingDependencies = false
    }
}

// MARK: - Helpers

extension WorkshopItemInfo: Identifiable {
    public var id: UInt64 { publishedFileId }
}

private struct WorkshopThumbnail: View {
    let urlString: String

    var body: some View {
        ZStack {
            Rectangle().fill(Color.primary.opacity(0.08))
            if let url = URL(string: urlString), url.scheme == "https" || url.scheme == "http" {
                AsyncImage(url: url) { phase in
                    switch phase {
                    case let .success(image):
                        image.resizable().scaledToFill()
                    case .failure:
                        placeholder
                    case .empty:
                        ProgressView().controlSize(.small)
                    @unknown default:
                        placeholder
                    }
                }
            } else {
                placeholder
            }
        }
    }

    private var placeholder: some View {
        Image(systemName: "puzzlepiece.extension.fill")
            .font(.system(size: 20))
            .foregroundStyle(.tertiary)
    }
}

private enum WorkshopFormatting {
    static func compactCount(_ count: UInt32) -> String {
        if count >= 1_000_000 {
            return String(format: "%.1fM", Double(count) / 1_000_000)
        }
        if count >= 1_000 {
            return String(format: "%.1fK", Double(count) / 1_000)
        }
        return "\(count)"
    }
}

private enum WorkshopBBCode {
    static func plainSummary(_ text: String) -> String {
        plainDescription(text)
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "  ", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    static func plainDescription(_ text: String) -> String {
        guard !text.isEmpty else { return "" }
        var result = text
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "[*]", with: "\n• ")
            .replacingOccurrences(of: "[hr][/hr]", with: "\n")
        // Strip Steam BBCode tags such as [b], [/b], [h1], [url=...], [img]...[/img].
        if let regex = try? NSRegularExpression(pattern: #"\[/?[a-zA-Z0-9]+(?:=[^\]]*)?\]"#, options: []) {
            let range = NSRange(result.startIndex..<result.endIndex, in: result)
            result = regex.stringByReplacingMatches(in: result, options: [], range: range, withTemplate: "")
        }
        while result.contains("\n\n\n") {
            result = result.replacingOccurrences(of: "\n\n\n", with: "\n\n")
        }
        return result.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
