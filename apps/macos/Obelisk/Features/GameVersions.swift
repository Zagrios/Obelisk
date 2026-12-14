import SwiftUI

/// The versions of one build of a game its storefront offers, as its page's
/// Versions sheet lists them: loaded as the sheet opens, each installed
/// beside the others.
@MainActor @Observable
final class GameVersionsModel: Identifiable {
    let id = UUID()
    /// The build whose versions it lists: the one the page shows.
    let platform: GamePlatform
    private(set) var versions: [OfferedVersion] = []
    private(set) var isLoading = true
    private(set) var error: String?
    /// The versions of the build installed now, read as the sheet draws.
    @ObservationIgnored let installed: @MainActor () -> [GameVersion]
    /// Whether a Transfer of the game may join the download queue now.
    @ObservationIgnored let canInstall: @MainActor () -> Bool
    /// Installs a version beside the others, and shows it on the page.
    @ObservationIgnored let install: @MainActor (GameVersion) -> Void
    /// Shows an installed version on the page.
    @ObservationIgnored let show: @MainActor (GameVersion) -> Void
    @ObservationIgnored private let load: () async throws -> [OfferedVersion]
    @ObservationIgnored private let describe: @MainActor (Error) -> String

    init(platform: GamePlatform, load: @escaping () async throws -> [OfferedVersion],
         describe: @escaping @MainActor (Error) -> String, installed: @escaping @MainActor () -> [GameVersion],
         canInstall: @escaping @MainActor () -> Bool, install: @escaping @MainActor (GameVersion) -> Void,
         show: @escaping @MainActor (GameVersion) -> Void) {
        self.platform = platform
        self.load = load
        self.describe = describe
        self.installed = installed
        self.canInstall = canInstall
        self.install = install
        self.show = show
    }

    func appear() async {
        isLoading = true
        error = nil
        do {
            versions = try await load()
        } catch {
            self.error = describe(error)
        }
        isLoading = false
    }

    /// The storefront's current version, which every player gets.
    var current: OfferedVersion? { versions.first { $0.version.isCurrent } }
    /// The newest build of each other branch, which follows it.
    var branches: [OfferedVersion] { versions.filter { !$0.version.isCurrent && !$0.version.isPinned } }
    /// The past builds, which never update.
    var pastBuilds: [OfferedVersion] { versions.filter(\.version.isPinned) }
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
        VStack(alignment: .leading, spacing: 0) {
            SheetHeader(title: L10n.string("ui.game.versions_title"),
                        subtitle: "\(gameName) · \(model.platform.name)",
                        symbol: "square.stack.3d.up.fill", colors: TileColors.violet, close: { dismiss() },
                        closeIdentifier: "game-versions-close")
                .padding(.horizontal, 24)
                .padding(.top, 24)
                .padding(.bottom, 18)
            content
        }
        .frame(width: 540, height: 600)
        .tint(ObeliskStyle.accent)
        .task { await model.appear() }
        .accessibilityIdentifier("game-versions-sheet")
    }

    @ViewBuilder
    private var content: some View {
        if model.isLoading {
            ProgressView(L10n.string("ui.game.versions_loading"))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let error = model.error {
            SheetFailure(message: error) {
                GlassCapsuleButton(title: L10n.string("ui.common.retry"), identifier: "game-versions-retry") {
                    Task { await model.appear() }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            list
        }
    }

    private var list: some View {
        let installed = model.installed()
        return ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                if let current = model.current {
                    ObeliskCard { row(current, installed: installed) }
                }
                section(L10n.string("ui.game.versions_branches"), model.branches, installed: installed)
                section(L10n.string("ui.game.versions_past_builds"), model.pastBuilds, installed: installed)
                if model.branches.isEmpty && model.pastBuilds.isEmpty {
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
    private func section(_ title: String, _ versions: [OfferedVersion], installed: [GameVersion]) -> some View {
        if !versions.isEmpty {
            SheetSection(title: title) {
                ObeliskCard {
                    ForEach(Array(versions.enumerated()), id: \.element.version) { index, version in
                        if index > 0 { ObeliskCardDivider() }
                        row(version, installed: installed)
                    }
                }
            }
        }
    }

    private func row(_ offered: OfferedVersion, installed: [GameVersion]) -> some View {
        let version = offered.version
        let isInstalled = installed.contains(version)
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
            if isInstalled {
                GlassCapsuleButton(title: L10n.string("ui.game.version_show"), systemImage: "checkmark.circle.fill",
                                   accessibilityLabel: L10n.string("ui.game.version_show_named", version.title),
                                   identifier: "game-version-show") {
                    model.show(version)
                    dismiss()
                }
            } else {
                AccentCapsuleButton(title: L10n.string("model.game.download"), systemImage: "arrow.down",
                                    accessibilityLabel: L10n.string("ui.game.version_download_named",
                                                                    version.title),
                                    identifier: "game-version-download") {
                    model.install(version)
                    dismiss()
                }
                .disabled(!model.canInstall())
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

/// How tall a version's card stands on a game's page.
private let versionCardHeight: CGFloat = 126

/// The installed versions of the build a game's page shows, as cards of its
/// cover over its artwork: the one shown is the page's cover, each other
/// one a card that the page then shows, and a last card downloads another.
struct GameVersionShelf<GameID: Hashable & Sendable, Cover: View>: View {
    /// The build's installed versions but the one shown.
    let others: [InstallationReceipt<GameID>]
    let cover: Cover
    /// A Transfer of the game holds the version shown on the page.
    let isLocked: Bool
    /// Shows an installed version on the page.
    let choose: (GameVersion) -> Void
    /// Opens the Versions sheet.
    let addVersion: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(alignment: .bottom, spacing: 12) {
            ForEach(others) { receipt in
                GameVersionCard(receipt: receipt, cover: cover, isLocked: isLocked) {
                    withAnimation(reduceMotion ? nil : .snappy(duration: 0.32)) { choose(receipt.version) }
                }
                .transition(.scale(scale: 0.85).combined(with: .opacity))
            }
            GameVersionAddCard(action: addVersion)
        }
        .frame(height: versionCardHeight, alignment: .bottom)
        .animation(reduceMotion ? nil : .snappy(duration: 0.32), value: others.map(\.id))
    }
}

/// One installed version of a game, as its page's shelf shows it: its cover,
/// darkened at the bottom under the version's name.
private struct GameVersionCard<GameID: Hashable & Sendable, Cover: View>: View {
    let receipt: InstallationReceipt<GameID>
    let cover: Cover
    let isLocked: Bool
    let choose: () -> Void
    @State private var isHovered = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        Button(action: choose) {
            Color.clear
                .aspectRatio(ObeliskStyle.coverAspectRatio, contentMode: .fit)
                .overlay { cover }
                .overlay(alignment: .bottom) {
                    LinearGradient(colors: [.clear, .black.opacity(0.75)], startPoint: .center, endPoint: .bottom)
                        .allowsHitTesting(false)
                }
                .overlay(alignment: .bottomLeading) {
                    VStack(alignment: .leading, spacing: 2) {
                        if receipt.version.isPinned || receipt.updateAvailable {
                            Image(systemName: receipt.version.isPinned ? "pin.fill" : "arrow.down.circle.fill")
                                .font(.system(size: 10, weight: .bold))
                                .foregroundStyle(receipt.version.isPinned ? .white.opacity(0.8) : ObeliskStyle.accent)
                        }
                        Text(receipt.version.title)
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.white)
                            .lineLimit(2)
                            .minimumScaleFactor(0.8)
                            .multilineTextAlignment(.leading)
                    }
                    .padding(8)
                }
                .clipShape(shape)
                .overlay {
                    shape.strokeBorder(.white.opacity(isHovered ? 0.55 : (colorScheme == .dark ? 0.14 : 0.3)),
                                       lineWidth: isHovered ? 1.5 : 1)
                        .allowsHitTesting(false)
                }
                .frame(height: versionCardHeight)
                .shadow(color: .black.opacity(0.35), radius: isHovered ? 14 : 8, y: isHovered ? 8 : 5)
                .scaleEffect(isHovered && !isLocked ? 1.04 : 1, anchor: .bottom)
                .animation(.snappy(duration: 0.18), value: isHovered)
                .contentShape(shape)
        }
        .obeliskButtonStyle(.plain)
        .disabled(isLocked)
        .onHover { isHovered = $0 }
        .help(L10n.string("ui.game.version_show_named", receipt.version.title))
        .accessibilityLabel(L10n.string("ui.game.version_show_named", receipt.version.title))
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
        .accessibilityLabel(L10n.string("ui.game.version_shown", version.title))
    }
}
