import SwiftUI

/// The sheet browses one platform at a time. Only Show and Download change
/// the platform and version on the game page.
@MainActor @Observable
final class GameVersionsModel: Identifiable {
    let id = UUID()
    private(set) var platform: GamePlatform
    private(set) var requestID = UUID()

    private enum Catalog {
        case loading
        case loaded([OfferedVersion])
        case failed(String)
    }

    private var catalog = Catalog.loading
    private let choicesFor: @MainActor (GamePlatform) -> GameVersionChoices
    private let load: @MainActor (GamePlatform) async throws -> [OfferedVersion]
    private let describe: @MainActor (Error) -> String

    convenience init?<Model: LibraryStorefront>(store: Model, game: Model.Game) {
        let installations = store.installations
        guard let selection = installations.shownSelection(), selection.game == game.id else { return nil }
        self.init(
            platform: selection.platform,
            choices: { installations.versionChoices(of: game.id, platform: $0) },
            describe: { Model.Store.describe($0) },
            load: { platform in
                if Model.Store.offersVersions {
                    return try await store.versions(of: game, platform: platform)
                }
                // Epic offers the current version of each platform without a catalog.
                return [OfferedVersion(GameVersion(), name: store.currentVersionName(for: platform) ?? "")]
            }
        )
    }

    init(platform: GamePlatform, choices: @escaping @MainActor (GamePlatform) -> GameVersionChoices,
         describe: @escaping @MainActor (Error) -> String,
         load: @escaping @MainActor (GamePlatform) async throws -> [OfferedVersion]) {
        self.platform = platform
        self.choicesFor = choices
        self.describe = describe
        self.load = load
    }

    func selectPlatform(_ platform: GamePlatform) {
        guard self.platform != platform, choicesFor(self.platform).offersBoth else { return }
        self.platform = platform
        reload()
    }

    func reload() {
        catalog = .loading
        requestID = UUID()
    }

    func appear() async {
        let request = requestID
        let result: Catalog
        do {
            result = .loaded(try await load(platform))
        } catch {
            result = .failed(describe(error))
        }
        guard request == requestID, !Task.isCancelled else { return }
        catalog = result
    }

    /// The catalog can arrive before or after a local installation changes.
    /// Always merge it with the latest choices for this platform.
    struct Listing {
        let choices: GameVersionChoices
        let versions: [OfferedVersion]
        let error: String?
    }

    var offersBoth: Bool { choicesFor(platform).offersBoth }

    var listing: Listing? {
        let choices = choicesFor(platform)
        switch catalog {
        case .loading:
            return nil
        case .loaded(let offered):
            let known = Set(offered.map(\.version))
            let local = choices.local.filter { !known.contains($0) }.map { OfferedVersion($0) }
            return Listing(choices: choices, versions: offered + local, error: nil)
        case .failed(let error):
            return Listing(choices: choices, versions: choices.local.map { OfferedVersion($0) }, error: error)
        }
    }
}

private extension OfferedVersion {
    init(_ version: GameVersion, name: String = "") {
        self.init(version: version, buildName: name, description: nil, buildId: nil, updatedAt: nil, sizeBytes: nil)
    }
}

/// A game's Versions sheet: the current version, then the branches its
/// storefront opened, such as Steam's betas, then its past builds, each
/// with what it installs. A version installs beside the others in a folder
/// of its own; an installed one is shown on the page.
struct GameVersionsSheet: View {
    let model: GameVersionsModel
    let gameName: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let both = model.offersBoth
        VStack(alignment: .leading, spacing: 0) {
            SheetHeader(title: L10n.string("ui.game.versions_title"),
                        subtitle: both ? gameName : "\(gameName) · \(model.platform.name)",
                        symbol: "square.stack.3d.up.fill", colors: TileColors.violet, close: { dismiss() },
                        closeIdentifier: "game-versions-close")
                .padding(.horizontal, 24)
                .padding(.top, 24)
                .padding(.bottom, 18)
            if both {
                Picker(L10n.string("ui.game.build"), selection: Binding(
                    get: { model.platform }, set: model.selectPlatform
                )) {
                    Text(GamePlatform.mac.name).tag(GamePlatform.mac)
                    Text(GamePlatform.windows.name).tag(GamePlatform.windows)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .controlSize(.large)
                .accessibilityIdentifier("game-versions-platform")
                .padding(.horizontal, 24)
                .padding(.bottom, 16)
            }
            content
        }
        .frame(width: 540, height: 600)
        .tint(ObeliskStyle.accent)
        .task(id: model.requestID) { await model.appear() }
        .accessibilityIdentifier("game-versions-sheet")
    }

    @ViewBuilder
    private var content: some View {
        if let listing = model.listing {
            if let error = listing.error, listing.versions.isEmpty {
                SheetFailure(message: error) { retry }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                list(listing).id(model.platform)
            }
        } else {
            ProgressView(L10n.string("ui.game.versions_loading"))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var retry: some View {
        GlassCapsuleButton(title: L10n.string("ui.common.retry"), identifier: "game-versions-retry",
                           action: model.reload)
    }

    private func list(_ listing: GameVersionsModel.Listing) -> some View {
        let choices = listing.choices
        let versions = listing.versions
        let branches = versions.filter { !$0.version.isCurrent && !$0.version.isPinned }
        let pastBuilds = versions.filter(\.version.isPinned)
        return ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                if let current = versions.first(where: { $0.version.isCurrent }) {
                    ObeliskCard { row(current, choices: choices) }
                }
                section(L10n.string("ui.game.versions_branches"), branches, choices: choices)
                section(L10n.string("ui.game.versions_past_builds"), pastBuilds, choices: choices)
                if let error = listing.error {
                    SheetNotice(kind: .failure, text: error)
                    retry
                } else if branches.isEmpty && pastBuilds.isEmpty && (!choices.offersBoth || versions.isEmpty) {
                    SheetNotice(kind: .warning, text: L10n.string("ui.game.versions_none"))
                }
                Text(L10n.string("ui.game.versions_note"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 24)
            .padding(.bottom, 24)
        }
    }

    @ViewBuilder
    private func section(_ title: String, _ versions: [OfferedVersion], choices: GameVersionChoices) -> some View {
        if !versions.isEmpty {
            SheetSection(title: title) {
                ObeliskCard {
                    ForEach(Array(versions.enumerated()), id: \.element.version) { index, version in
                        if index > 0 { ObeliskCardDivider() }
                        row(version, choices: choices)
                    }
                }
            }
        }
    }

    private func row(_ offered: OfferedVersion, choices: GameVersionChoices) -> some View {
        let version = offered.version
        return ObeliskRow(title: version.title) {
            SymbolTile(name: Self.symbol(of: version), colors: Self.colors(of: version))
        } detail: {
            VStack(alignment: .leading, spacing: 2) {
                if let description = offered.description, !description.isEmpty {
                    Text(description)
                }
                Text(Self.detail(of: offered))
            }
        } accessory: {
            if choices.local.contains(version) {
                GlassCapsuleButton(title: L10n.string("ui.game.version_show"), systemImage: "checkmark.circle.fill",
                                   accessibilityLabel: L10n.string("ui.game.version_show_named", version.title),
                                   identifier: "game-version-show") {
                    choices.show?(version)
                    dismiss()
                }
                .disabled(choices.show == nil)
            } else {
                AccentCapsuleButton(title: L10n.string("model.game.download"), systemImage: "arrow.down",
                                    accessibilityLabel: L10n.string("ui.game.version_download_named",
                                                                    version.title),
                                    identifier: "game-version-download") {
                    choices.install?(version)
                    dismiss()
                }
                .disabled(choices.install == nil)
            }
        }
    }

    /// What tells it apart beside what its publisher says of it: its build,
    /// when it was published, what it weighs and whether it updates. A line
    /// breaks between those, never inside one.
    static func detail(of offered: OfferedVersion) -> String {
        let version = offered.version
        var parts: [String] = []
        if version.isPinned {
            // Its name is its title; the branch it came from tells it apart.
            if let branch = version.branch { parts.append(branch) }
        } else {
            // GOG names a branch's build by the publisher's version, Steam
            // by its own number.
            if !offered.buildName.isEmpty { parts.append(offered.buildName) }
            if let build = offered.buildId { parts.append(L10n.string("ui.game.version_build", build)) }
        }
        if let updated = offered.updatedAt {
            parts.append(GameFormatting.lastPlayed(Date(timeIntervalSince1970: TimeInterval(updated))))
        }
        if let size = offered.sizeBytes { parts.append(GameFormatting.bytes(size)) }
        parts.append(L10n.string(version.isPinned ? "ui.game.version_frozen" : "ui.game.version_follows"))
        return parts.map { $0.replacingOccurrences(of: " ", with: "\u{00A0}") }.joined(separator: " · ")
    }

    static func symbol(of version: GameVersion) -> String {
        if version.isCurrent { return "checkmark.seal.fill" }
        return version.isPinned ? "clock.arrow.circlepath" : "arrow.triangle.branch"
    }

    static func colors(of version: GameVersion) -> [Color] {
        if version.isCurrent { return TileColors.green }
        return version.isPinned ? TileColors.graphite : TileColors.blue
    }
}

/// Only two installed covers exchange places. Loading, installing or removing
/// a version can also change the selection, without a card to animate.
struct GameVersionLayout: Equatable {
    let main: String?
    let slots: [String]

    /// The outgoing cover takes the tapped slot. Unchanged cards keep their
    /// order, and newly installed versions follow them in receipt order.
    func ordered<GameID>(_ cards: [InstallationReceipt<GameID>], selecting id: String?)
        -> [InstallationReceipt<GameID>] {
        var remaining = Dictionary(cards.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        let kept = slots.compactMap { slot in
            (slot == id ? main : slot).flatMap { remaining.removeValue(forKey: $0) }
        }
        return kept + cards.filter { remaining[$0.id] != nil }
    }

    func exchangesCover(with previous: Self?, reduceMotion: Bool) -> Bool {
        guard !reduceMotion, let previous, let old = previous.main, let main else { return false }
        return previous.slots.contains(main) && slots.contains(old)
    }
}

/// The game's cover and its other installations, read once per render.
@MainActor
struct ShownVersions<Store: InstallationStorefront> {
    let game: Store.GameID
    let shown: InstallationReceipt<Store.GameID>?
    let layout: GameVersionLayout
    let hasOffer: Bool
    let showsShelf: Bool
    let coverVersion: GameVersion?
    let others: [InstallationReceipt<Store.GameID>]

    init?(_ installations: GameInstallations<Store>, previous: GameVersionLayout? = nil) {
        guard let selection = installations.shownSelection(),
              Store.offersVersions || selection.choosesBuild else { return nil }
        let installed = installations.receipts.filter { $0.gameID == selection.game }
        // Mac and Windows can both have the same version, including the current one.
        let shown = InstallationReceipt.shown(among: installed, for: selection)
        let version = selection.version ?? GameVersion()
        game = selection.game
        self.shown = shown
        hasOffer = Store.offersVersions && selection.offer != nil
        showsShelf = !installed.isEmpty || !version.isCurrent
        coverVersion = !version.isCurrent || installed.count > 1 ? version : nil
        let cards = installed.filter { $0.id != shown?.id }
        others = previous?.ordered(cards, selecting: shown?.id) ?? cards
        layout = GameVersionLayout(main: shown?.id, slots: others.map(\.id))
    }
}

/// How tall a version's card stands on a game's page.
private let versionCardHeight: CGFloat = 126

/// Keep the library's cover transition separate from the page's selection.
/// The same installation moves between the main cover and its shelf slot.
struct VersionCoverMatch: ViewModifier {
    let installation: String?
    let namespace: Namespace.ID

    func body(content: Content) -> some View {
        if let installation {
            content
                .matchedGeometryEffect(id: installation, in: namespace)
                .transition(.asymmetric(insertion: .identity, removal: .opacity))
                .id(installation)
        } else {
            content
        }
    }
}

/// A card for each other installation of this game, followed by the Versions sheet.
struct GameVersionShelf<GameID: Hashable & Sendable, Cover: View>: View {
    let others: [InstallationReceipt<GameID>]
    let namespace: Namespace.ID
    let versionName: (InstallationReceipt<GameID>) -> String
    let cover: Cover
    /// A Transfer of the game holds the version shown on the page.
    let isLocked: Bool
    /// Shows an installed version on the page.
    let choose: (InstallationReceipt<GameID>) -> Void
    /// Opens the Versions sheet.
    let addVersion: () -> Void

    var body: some View {
        ViewThatFits(in: .horizontal) {
            cards
            ScrollView(.horizontal) { cards }
                .scrollIndicators(.hidden)
        }
        .frame(height: versionCardHeight, alignment: .bottom)
    }

    private var cards: some View {
        HStack(alignment: .bottom, spacing: 12) {
            ForEach(others) { receipt in
                GameVersionCard(receipt: receipt, namespace: namespace, versionName: versionName(receipt),
                                cover: cover, isLocked: isLocked) {
                    choose(receipt)
                }
                .transition(.asymmetric(insertion: .identity, removal: .opacity))
            }
            GameVersionAddCard(action: addVersion)
        }
    }
}

private struct VersionCardCaption<GameID: Hashable & Sendable>: View {
    let receipt: InstallationReceipt<GameID>
    let versionName: String

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            LinearGradient(colors: [.clear, .black.opacity(0.72), .black.opacity(0.9)],
                           startPoint: UnitPoint(x: 0.5, y: 0.35), endPoint: .bottom)
                .allowsHitTesting(false)

            VStack(alignment: .leading, spacing: 2) {
                if receipt.version.isPinned || receipt.updateAvailable {
                    Image(systemName: receipt.version.isPinned ? "pin.fill" : "arrow.down.circle.fill")
                        .font(.system(size: 10, weight: .bold))
                        .foregroundStyle(receipt.version.isPinned ? .white.opacity(0.8) : ObeliskStyle.accent)
                }
                Text(receipt.platform.name)
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(.white)
                Text(versionName)
                    .font(.system(size: 10, weight: .medium))
                    .foregroundStyle(.white.opacity(0.9))
                    .lineLimit(2)
                    .minimumScaleFactor(0.8)
                    .multilineTextAlignment(.leading)
            }
            .padding(8)
        }
    }
}

/// One installed version of a game, as its page's shelf shows it: its cover,
/// darkened at the bottom under the version's name.
private struct GameVersionCard<GameID: Hashable & Sendable, Cover: View>: View {
    let receipt: InstallationReceipt<GameID>
    let namespace: Namespace.ID
    let versionName: String
    let cover: Cover
    let isLocked: Bool
    let choose: () -> Void
    @State private var isHovered = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let label = L10n.string("ui.game.version_show_named", receipt.platform.label(detail: versionName))
        Button(action: choose) {
            Color.clear
                .aspectRatio(ObeliskStyle.coverAspectRatio, contentMode: .fit)
                .overlay { cover }
                .overlay { VersionCardCaption(receipt: receipt, versionName: versionName) }
                .clipShape(shape)
                .overlay {
                    shape.strokeBorder(.white.opacity(isHovered ? 0.55 : (colorScheme == .dark ? 0.14 : 0.3)),
                                       lineWidth: isHovered ? 1.5 : 1)
                        .allowsHitTesting(false)
                }
                .modifier(VersionCoverMatch(installation: receipt.id, namespace: namespace))
                .frame(height: versionCardHeight)
                .shadow(color: .black.opacity(0.35), radius: isHovered ? 14 : 8, y: isHovered ? 8 : 5)
                .scaleEffect(isHovered && !isLocked ? 1.04 : 1, anchor: .bottom)
                .animation(.snappy(duration: 0.18), value: isHovered)
                .contentShape(shape)
        }
        .obeliskButtonStyle(.plain)
        .disabled(isLocked)
        .onHover { isHovered = $0 }
        .help(label)
        .accessibilityLabel(label)
        .accessibilityIdentifier("game-version-card")
    }
}

/// The shelf's last card: a greyed slot that opens the Versions sheet.
private struct GameVersionAddCard: View {
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        Button(action: action) {
            Color.clear
                .aspectRatio(ObeliskStyle.coverAspectRatio, contentMode: .fit)
                .overlay {
                    Image(systemName: "plus")
                        .font(.system(size: 20, weight: .semibold))
                        .foregroundStyle(.white.opacity(isHovered ? 0.95 : 0.75))
                        .frame(width: 40, height: 40)
                        .modifier(StorefrontControlGlass(interactive: false))
                }
                .background(.black.opacity(isHovered ? 0.32 : 0.22), in: shape)
                .background(.ultraThinMaterial.opacity(0.6), in: shape)
                .overlay {
                    shape.strokeBorder(.white.opacity(isHovered ? 0.5 : 0.28),
                                       style: StrokeStyle(lineWidth: 1.5, dash: [5, 4]))
                        .allowsHitTesting(false)
                }
                .frame(height: versionCardHeight)
                .scaleEffect(isHovered ? 1.04 : 1, anchor: .bottom)
                .animation(.snappy(duration: 0.18), value: isHovered)
                .contentShape(shape)
        }
        .obeliskButtonStyle(.plain)
        .onHover { isHovered = $0 }
        .help(L10n.string("ui.game.versions_add"))
        .accessibilityLabel(L10n.string("ui.game.versions_add"))
        .accessibilityIdentifier("game-version-add")
    }
}

/// The version a game's cover shows, on the cover, once the game has several
/// installed or the one shown is not its current one.
struct GameVersionBadge: View {
    let version: GameVersion

    var body: some View {
        HStack(spacing: 5) {
            Image(systemName: GameVersionsSheet.symbol(of: version))
                .font(.system(size: 10, weight: .bold))
                .accessibilityHidden(true)
            Text(version.title)
                .font(.system(size: 11, weight: .semibold))
                .lineLimit(1)
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(.black.opacity(0.45), in: .capsule)
        .glassEffect(.regular, in: .capsule)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(version.isCurrent ? version.title : L10n.string("ui.game.version_shown", version.title))
    }
}
