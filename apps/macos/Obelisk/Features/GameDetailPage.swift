import SwiftUI

/// A storefront's game page: the game's wide artwork reaching under the
/// browser's glass bar, its cover overlapping the artwork's lower edge, its
/// launch row and metrics beside the cover, then what only the storefront shows.
/// Opened from the library, the page reveals itself around the cover flying
/// in: the artwork settles, then the header and the content rise.
struct GameDetailPage<Model: LibraryStorefront, HeroArtwork: View, Cover: View, Status: View, Workshop: View, Content: View>: View {
    @Bindable var model: Model
    let game: Model.Game
    let size: String?
    /// Whether a game never played says so, rather than showing no last
    /// played date and no playtime.
    let showsUnplayed: Bool
    /// Whether the Workshop tab is shown beside the primary section.
    let showsWorkshop: Bool
    /// Title & SF Symbol for the primary section when the Workshop switcher is shown.
    let primaryTabTitle: String
    let primaryTabSymbol: String
    private let context: GamePageContext<HeroArtwork, Cover>
    private let status: Status
    private let workshop: Workshop
    private let content: Content
    @State private var appeared = false
    /// The launch settings sheet of the installed Windows build, while open.
    @State private var launchSettings: LaunchSettingsModel?
    /// The Versions sheet of the build the page shows, while open.
    @State private var versions: GameVersionsModel?
    @State private var isCompact = false
    @State private var detailTab: GameDetailTab = .storefront
    @Environment(\.gameTransition) private var transition
    @Environment(\.storefrontBar) private var bar
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme
    @Environment(CompatibilityRatings.self) private var ratings: CompatibilityRatings?

    /// The artwork's height below the bar it reaches under, as a library hero's.
    private static var heroHeight: CGFloat { ObeliskStyle.libraryHeroHeight }
    /// How much of the cover rises over the artwork.
    private static var coverOverlap: CGFloat { 150 }

    init(
        model: Model,
        game: Model.Game,
        context: GamePageContext<HeroArtwork, Cover>,
        size: String?,
        showsUnplayed: Bool = false,
        showsWorkshop: Bool = false,
        primaryTabTitle: String = L10n.string("ui.game.about"),
        primaryTabSymbol: String = "info.circle",
        @ViewBuilder status: () -> Status,
        @ViewBuilder workshop: () -> Workshop,
        @ViewBuilder content: () -> Content
    ) {
        self.model = model
        self.game = game
        self.context = context
        self.size = size
        self.showsUnplayed = showsUnplayed
        self.showsWorkshop = showsWorkshop
        self.primaryTabTitle = primaryTabTitle
        self.primaryTabSymbol = primaryTabSymbol
        self.status = status()
        self.workshop = workshop()
        self.content = content()
    }

    init(
        model: Model,
        game: Model.Game,
        context: GamePageContext<HeroArtwork, Cover>,
        size: String?,
        showsUnplayed: Bool = false,
        @ViewBuilder content: () -> Content
    ) where Status == EmptyView, Workshop == EmptyView {
        self.init(
            model: model,
            game: game,
            context: context,
            size: size,
            showsUnplayed: showsUnplayed,
            showsWorkshop: false,
            status: { EmptyView() },
            workshop: { EmptyView() },
            content: content
        )
    }
    private var installations: GameInstallations<Model.Store> { model.installations }
    private var name: String { game.title }

    /// Whether the page shows whole: at once, unless it opened with motion.
    private var isRevealed: Bool { appeared || transition?.source == nil }

    /// One step of the page's reveal, `delay` seconds after the cover leaves.
    private func reveal(_ delay: Double) -> Animation? {
        guard transition?.source != nil else { return nil }
        return reduceMotion ? .easeOut(duration: 0.2) : ObeliskStyle.pageAnimation(reduceMotion: false).delay(delay)
    }

    var body: some View {
        @Bindable var achievements = model.achievements
        return StorefrontScrollView {
            VStack(alignment: .leading, spacing: 0) {
                hero
                header
                details
                    .opacity(isRevealed ? 1 : 0)
                    .offset(y: isRevealed || reduceMotion ? 0 : 36)
                    .animation(reveal(0.1), value: isRevealed)
            }
        }
        // The bar's backdrop shows once the artwork scrolled under it, and the
        // game's title once its own scrolled past the bar.
        .onScrollGeometryChange(for: Bool.self, of: { $0.contentOffset.y + $0.contentInsets.top > Self.heroHeight }) { _, under in
            bar?.showsBackdrop = under
        }
        .onScrollGeometryChange(
            for: Bool.self,
            of: { $0.contentOffset.y + $0.contentInsets.top > Self.heroHeight - 40 }
        ) { _, scrolled in
            bar?.showsGameTitle = scrolled
        }
        .onGeometryChange(for: Bool.self, of: { $0.size.width < 760 }) { isCompact = $0 }
        // Hides the library beneath while the page is revealed, and leaving.
        .background {
            ObeliskPalette(colorScheme: colorScheme).background
                .opacity(isRevealed ? 1 : 0)
                .animation(reveal(0), value: isRevealed)
                .ignoresSafeArea()
        }
        .ignoresSafeArea(.container, edges: .top)
        .onAppear {
            appeared = true
            ratings?.refresh()
        }
        .onChange(of: game.id) { _, _ in
            detailTab = .storefront
        }
        .sheet(isPresented: $achievements.isPresented) {
            GameAchievementsView(model: achievements, gameName: name, retry: model.reloadAchievements)
        }
        .sheet(item: $launchSettings) { LaunchSettingsSheet(model: $0, gameName: name) }
        .sheet(item: $versions) { GameVersionsSheet(model: $0, gameName: name) }
    }

    /// Opens the Versions sheet of the build the page shows: what its
    /// storefront offers of it, the installed versions marked.
    private func showVersions() {
        guard let selection = installations.shownSelection() else { return }
        let (model, game, installations) = (model, game, installations)
        let platform = selection.platform
        versions = GameVersionsModel(
            platform: platform,
            load: { try await model.versions(of: game, platform: platform) },
            describe: { Model.Store.describe($0) },
            installed: { installations.receipts(of: game.id, platform: platform).map(\.version) },
            canInstall: { installations.canModify(game.id) },
            install: { installations.installVersion($0) },
            show: { version in withAnimation(.snappy(duration: 0.32)) { installations.chooseVersion(version) } }
        )
    }

    /// Opens the Versions sheet, where the storefront offers other versions.
    private var versionsAction: (() -> Void)? {
        guard Model.Store.offersVersions else { return nil }
        return { showVersions() }
    }

    /// The build the page shows and its installed versions, read once per
    /// render; none where the storefront offers no other version.
    private var shownVersions: ShownVersions<Model.Store>? {
        guard Model.Store.offersVersions, let selection = installations.shownSelection() else { return nil }
        return ShownVersions(version: selection.version ?? GameVersion(), game: selection.game,
                             hasOffer: selection.offer != nil,
                             installed: installations.receipts(of: selection.game, platform: selection.platform))
    }

    /// The build's other installed versions over the artwork, beside the
    /// cover: once one is installed, or another than the current one is shown.
    @ViewBuilder
    private func versionShelf(_ versions: ShownVersions<Model.Store>?) -> some View {
        if let versions, !versions.installed.isEmpty || !versions.version.isCurrent {
            GameVersionShelf(others: versions.installed.filter { $0.version != versions.version },
                             cover: context.cover, isLocked: installations.activeTransferGame == versions.game,
                             choose: { installations.chooseVersion($0) }, addVersion: { showVersions() })
                .padding(.bottom, 14)
                .opacity(isRevealed ? 1 : 0)
                .animation(reveal(0.1), value: isRevealed)
        }
    }

    private var hero: some View {
        HeroBackdrop {
            context.heroArtwork
                // The artwork settles from a little closer as it sharpens.
                .scaleEffect(isRevealed || reduceMotion ? 1 : 1.08)
                .blur(radius: isRevealed || reduceMotion ? 0 : 16)
                .opacity(isRevealed ? 1 : 0)
                .animation(reveal(0), value: isRevealed)
        }
        .heroFrame()
    }

    /// The cover overlapping the artwork, then its launch row and metrics
    /// beside it, below the artwork.
    private var header: some View {
        let versions = shownVersions
        return HStack(alignment: .top, spacing: isCompact ? 20 : 28) {
            coverView(version: versions?.coverVersion)
            VStack(alignment: .leading, spacing: 0) {
                // The part of the cover over the artwork, where the build's
                // other installed versions stand.
                Color.clear.frame(height: Self.coverOverlap)
                    .overlay(alignment: .bottomLeading) { versionShelf(versions) }
                GameLaunchRow(metrics: metrics, note: note) {
                    GamePageAction(installations: installations, gameName: name)
                    if let choice = installations.selectedBuildChoice {
                        GameBuildSwitch(choice: choice, choose: installations.chooseBuild)
                    }
                    if let id = Model.Store.storeGameID(game.id) {
                        GameReportButton(subject: .game(store: Model.Store.storefront, id: id, name: name),
                                         gameName: name)
                    }
                    if let receipt = installations.selectedReceipt {
                        GameManagementButton(
                            gameName: name,
                            canVerify: installations.canVerifySelectedGame,
                            canRemove: installations.canUninstallSelectedGame,
                            verify: { installations.verify(receipt) },
                            remove: { installations.uninstall(receipt) },
                            directory: receipt.directory,
                            versions: versionsAction,
                            launchSettings: receipt.platform == .mac ? nil : {
                                launchSettings = LaunchSettingsModel(
                                    load: { [installations] in try await installations.launchSettings(receipt) },
                                    save: { [installations] in
                                        try await installations.setLaunchSettings(receipt, choices: $0)
                                    }
                                )
                            }
                        )
                        .id(receipt.id + receipt.directory)
                    } else if let incomplete = installations.selectedIncompleteReceipt {
                        GameManagementButton(
                            gameName: name,
                            canVerify: false,
                            canRemove: installations.canDiscardSelectedGame,
                            verify: nil,
                            remove: { installations.discard(incomplete) },
                            directory: incomplete.directory,
                            removal: .download
                        )
                        .id(incomplete.id + incomplete.directory)
                    } else if versions?.hasOffer == true {
                        StorefrontGlassButton(systemName: "gearshape.fill", size: 15,
                                              label: L10n.string("ui.game.download_settings_named", name),
                                              help: L10n.string("ui.game.download_settings"),
                                              identifier: "game-download-settings") { showVersions() }
                    }
                }
                .padding(.top, 18)
                .opacity(isRevealed ? 1 : 0)
                .offset(y: isRevealed || reduceMotion ? 0 : 24)
                .animation(reveal(0.07), value: isRevealed)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, ObeliskStyle.contentPadding)
        .padding(.top, -Self.coverOverlap)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The cover, naming `version` when the page shows several.
    private func coverView(version coverVersion: GameVersion?) -> some View {
        let shape = RoundedRectangle(cornerRadius: ObeliskStyle.coverCornerRadius, style: .continuous)
        // A cover flown from the library shows whole all along; one opened
        // from the hero rises into place with the header.
        let flies = transition?.source == .cover && !reduceMotion
        let shown = isRevealed || flies
        return Color.clear
            .aspectRatio(ObeliskStyle.coverAspectRatio, contentMode: .fit)
            .overlay { context.cover }
            .clipShape(shape)
            .overlay {
                shape.strokeBorder(.white.opacity(colorScheme == .dark ? 0.12 : 0.3), lineWidth: 1)
                    .allowsHitTesting(false)
            }
            .overlay(alignment: .bottom) {
                if let coverVersion {
                    GameVersionBadge(version: coverVersion)
                        .padding(10)
                        .transition(.opacity.combined(with: .scale(scale: 0.9)))
                        .id(coverVersion)
                }
            }
            .animation(reduceMotion ? nil : .snappy(duration: 0.32), value: coverVersion)
            .modifier(GameCoverMatch(game: AnyHashable(game.id), isPage: true))
            .frame(width: isCompact ? 150 : 190)
            .shadow(color: .black.opacity(colorScheme == .dark ? 0.5 : 0.3), radius: 24, y: 14)
            .opacity(shown ? 1 : 0)
            .scaleEffect(shown || reduceMotion ? 1 : 0.9, anchor: .bottom)
            .offset(y: shown || reduceMotion ? 0 : 30)
            .animation(flies ? nil : reveal(0.03), value: shown)
            // The page's heading: the artwork shows no name.
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(name)
            .accessibilityAddTraits(.isHeader)
    }

    private var lastPlayed: String? {
        let date = model.library.lastPlayed(of: game)
        return showsUnplayed ? GameFormatting.lastPlayed(date) : date.map(GameFormatting.lastPlayed)
    }

    private var playtime: String? {
        let playtime = model.library.playtime(of: game)
        return showsUnplayed ? GameFormatting.playtime(playtime ?? .zero) : playtime.map(GameFormatting.playtime)
    }

    /// Obelisk's note on the game, in Obelisk's language.
    private var note: String? {
        gameNote(storefront: Model.Store.storefront, id: Model.Store.name(game.id), language: L10n.languageCode)
    }

    private var compatibility: GameCompatibilityButton? {
        guard let ratings, let id = Model.Store.storeGameID(game.id),
              let selection = installations.shownSelection() else { return nil }
        let ratedGame = RatedGame(store: Model.Store.storefront, id: id, platform: selection.platform)
        return GameCompatibilityButton(game: ratedGame, name: name, ratings: ratings,
                                       installation: installations.ratingInstallation(for: game.id))
    }

    private var metrics: GameMetrics {
        GameMetrics(
            isInstalled: installations.selectedReceipt != nil,
            size: size,
            lastPlayed: lastPlayed,
            playtime: playtime,
            cloud: installations.cloudIndicator.map {
                CloudIndicatorButton(presentation: $0, canSync: installations.canSyncCloud, sync: model.syncCloud)
            },
            achievements: model.achievements,
            compatibility: compatibility
        )
    }

    /// Notices, then what only the storefront shows of the game.
    private var details: some View {
        VStack(alignment: .leading, spacing: 26) {
            StorefrontWarningBanner(message: $model.storageWarning)
            if let message = model.gameSessionMessage {
                Text(message).font(.system(size: 12)).foregroundStyle(.secondary)
            }
            status
            if showsWorkshop {
                VStack(alignment: .leading, spacing: 20) {
                    GameDetailSectionSwitch(
                        selection: $detailTab,
                        primaryTitle: primaryTabTitle,
                        primarySymbol: primaryTabSymbol
                    )
                    switch detailTab {
                    case .storefront:
                        content
                            .environment(\.hidesDetailSectionTitle, true)
                    case .workshop:
                        workshop
                    }
                }
            } else {
                content
            }
        }
        .padding(.horizontal, ObeliskStyle.contentPadding)
        .padding(.top, 34)
        .padding(.bottom, 40)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The game's Game action. It reads the action in its own body, and its button
/// the progress, so neither redraws the page.
private struct GamePageAction<Store: InstallationStorefront>: View {
    let installations: GameInstallations<Store>
    let gameName: String

    var body: some View {
        if let action = installations.selectedAction {
            GameActionButton(action: action, gameName: gameName)
        }
    }
}

/// Reports a game's failed or cancelled Transfer, or another game's operation
/// holding the storefront.
struct GameOperationStatus<Store: InstallationStorefront>: View {
    let installations: GameInstallations<Store>
    let game: Store.GameID

    var body: some View {
        if let message {
            Text(message).font(.system(size: 12)).foregroundStyle(.secondary)
        }
    }

    private var message: String? {
        if let transfer = installations.transfer(for: game), transfer.state == .failed || transfer.state == .cancelled {
            return transfer.message.isEmpty ? transfer.activityTitle : L10n.message(transfer.message)
        }
        // Another game's operation matters only when it keeps this one waiting.
        if let activeGame = installations.activeTransferGame ?? installations.launchGame, activeGame != game,
           installations.selectedAction?.isAvailable != true {
            return L10n.string(Store.otherGameOperation)
        }
        return nil
    }
}

/// A titled section of a game's page.
struct GamePageSection<Content: View>: View {
    let title: String
    @ViewBuilder let content: Content
    @Environment(\.hidesDetailSectionTitle) private var hidesTitle

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if !hidesTitle {
                Text(title)
                    .font(.system(size: 22, weight: .bold))
                    .accessibilityAddTraits(.isHeader)
            }
            content
        }
    }
}

/// A game page's card: a rounded surface, concentric with the covers.
struct GamePageCard: ViewModifier {
    let padding: CGFloat
    @Environment(\.colorScheme) private var colorScheme

    init(padding: CGFloat = 18) {
        self.padding = padding
    }

    func body(content: Content) -> some View {
        let palette = ObeliskPalette(colorScheme: colorScheme)
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(palette.surface, in: shape)
            .overlay { shape.strokeBorder(palette.border, lineWidth: 1).allowsHitTesting(false) }
    }
}

/// The versions of the build a game's page shows, read once per render.
private struct ShownVersions<Store: InstallationStorefront> {
    /// The one the page shows.
    let version: GameVersion
    let game: Store.GameID
    /// Whether the storefront has a build of the game to install.
    let hasOffer: Bool
    /// The build's installed versions, the one shown among them.
    let installed: [InstallationReceipt<Store.GameID>]

    /// The version the cover names: once several are installed, or the one
    /// shown is not the current one.
    var coverVersion: GameVersion? {
        !version.isCurrent || installed.count > 1 ? version : nil
    }
}
