import SwiftUI

/// A storefront's game page: the game's wide artwork reaching under the
/// browser's glass bar, its cover overlapping the artwork's lower edge, its
/// launch row and metrics beside the cover, then what only the storefront shows.
/// Opened from the library, the page reveals itself around the cover flying
/// in: the artwork settles, then the header and the content rise.
struct GameDetailPage<Model: LibraryStorefront, HeroArtwork: View, Cover: View, Content: View>: View {
    @Bindable var model: Model
    let game: Model.Game
    let size: String?
    /// Whether a game never played says so, rather than showing no last
    /// played date and no playtime.
    let showsUnplayed: Bool
    private let context: GamePageContext<HeroArtwork, Cover>
    private let content: Content
    @State private var appeared = false
    /// The launch settings sheet of the installed Windows build, while open.
    @State private var launchSettings: LaunchSettingsModel?
    @State private var profilePrompt: LaunchProfilePrompt?
    @State private var offerReport = false
    @Environment(\.reportBug) private var reportBug
    /// Browsing the Versions sheet leaves the page's selection in place.
    @State private var versions: GameVersionsModel?
    @State private var versionLayout: GameVersionLayout?
    @Namespace private var versionCovers
    /// What the installed Windows build's last run went wrong on.
    @State private var runFinding: RunFinding?
    /// DLSS on MetalFX went off by itself after the installed Windows build's
    /// last run.
    @State private var dlssOnMetalfxStopped = false
    @State private var fsr4Stopped = false
    @State private var isCompact = false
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
        @ViewBuilder content: () -> Content
    ) {
        self.model = model
        self.game = game
        self.context = context
        self.size = size
        self.showsUnplayed = showsUnplayed
        self.content = content()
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
        .sheet(isPresented: $achievements.isPresented) {
            GameAchievementsView(model: achievements, gameName: name, retry: model.reloadAchievements)
        }
        .sheet(item: $launchSettings) { LaunchSettingsSheet(model: $0, gameName: name) }
        .sheet(item: $versions) { GameVersionsSheet(model: $0, gameName: name) }
        .sheet(item: $profilePrompt) { LaunchProfileSheet(prompt: $0, gameName: name) }
        .alert(L10n.string("ui.launch_settings.no_alternative"), isPresented: $offerReport) {
            if let id = Model.Store.storeGameID(game.id) {
                Button(L10n.string("ui.game.report", name)) {
                    reportBug?(.game(store: Model.Store.storefront, id: id, name: name))
                }
            }
            Button(L10n.string("ui.common.cancel"), role: .cancel) {}
        }
        .task(id: failedSession) {
            guard let session = failedSession, let ratings else {
                profilePrompt = nil
                offerReport = false
                return
            }
            let recovery = await installations.recommendation(for: game.id, session: session, ratings: ratings)
            guard !Task.isCancelled, session == failedSession else { return }
            switch recovery {
            case .profile(let prompt): profilePrompt = prompt
            case .report: offerReport = reportBug != nil
            case nil: break
            }
        }
        // Read again as a Game session ends or the launch settings close; a
        // launch clears the last finding, and so does a change of its settings.
        .task(id: findingSource) {
            // Another installation's finding and note never show meanwhile.
            runFinding = nil
            dlssOnMetalfxStopped = false
            fsr4Stopped = false
            guard findingSource != nil, let receipt = installations.selectedReceipt else { return }
            let found = await installations.runFinding(receipt)
            let settings = try? await installations.launchSettings(receipt)
            guard !Task.isCancelled else { return }
            runFinding = found
            dlssOnMetalfxStopped = settings.map { $0.dlssOnMetalfxStopped && !$0.dlssOnMetalfx } ?? false
            fsr4Stopped = settings?.fsr4Stopped ?? false
        }
    }

    /// The rating sheet can itself report the failure. Wait until it has closed.
    private var failedSession: String? {
        guard ratings?.draft == nil, ratings?.browsing == nil, launchSettings == nil, versions == nil,
              !model.achievements.isPresented else { return nil }
        return installations.failedLaunch(for: game.id, ratings: ratings)?.id
    }

    private func showVersions() {
        versions = GameVersionsModel(store: model, game: game)
    }

    /// The game's other installations on either platform, beside the cover.
    @ViewBuilder
    private func versionShelf(_ versions: ShownVersions<Model.Store>?) -> some View {
        if let versions, versions.showsShelf {
            GameVersionShelf(others: versions.others, namespace: versionCovers,
                             versionName: model.versionName,
                             cover: context.cover, isLocked: installations.activeTransferGame == versions.game,
                             choose: { installations.chooseVersion($0.version, platform: $0.platform) },
                             addVersion: { showVersions() })
                .padding(.bottom, 14)
                .opacity(isRevealed ? 1 : 0)
                .animation(reveal(0.1), value: isRevealed)
        }
    }

    /// The installed Windows build whose finding and launch settings the page
    /// notes, none while a game of the storefront runs, or its launch settings
    /// or a suggested profile are open.
    private var findingSource: String? {
        guard !installations.sessions.isBusy, launchSettings == nil, profilePrompt == nil,
              let receipt = installations.selectedReceipt, receipt.platform == .windows else { return nil }
        return receipt.id
    }

    private var finding: GameRunFinding? {
        guard let runFinding, let receipt = installations.selectedReceipt else { return nil }
        return GameRunFinding(finding: runFinding, installation: receipt.id) { [installations] in
            let fixed = try await installations.fixRun(receipt)
            // Without a fix left to apply, the finding is gone too.
            if !fixed { self.runFinding = nil }
            return fixed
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
        let versions = ShownVersions(installations, previous: versionLayout)
        let switchesCover = versions?.layout.exchangesCover(with: versionLayout, reduceMotion: reduceMotion) == true
        let versionsAction: (() -> Void)? = versions.map { _ in { showVersions() } }
        return HStack(alignment: .top, spacing: isCompact ? 20 : 28) {
            coverView(version: versions?.coverVersion, installation: versions?.layout.main)
                .zIndex(1)
            VStack(alignment: .leading, spacing: 0) {
                // Leave room for the game's other installations over the artwork.
                Color.clear.frame(height: Self.coverOverlap)
                    .overlay(alignment: .bottomLeading) { versionShelf(versions) }
                GameLaunchRow(metrics: metrics, note: note, finding: finding,
                              wasStrained: !installations.sessions.isBusy
                                  && installations.sessions.strainedGame == game.id) {
                    GamePageAction(model: model, game: game)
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
                .animation(nil, value: versions?.layout.main)
                .opacity(isRevealed ? 1 : 0)
                .offset(y: isRevealed || reduceMotion ? 0 : 24)
                .animation(reveal(0.07), value: isRevealed)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .animation(switchesCover ? ObeliskStyle.selectionAnimation : nil, value: versions?.layout.main)
        .onChange(of: versions?.layout, initial: true) { _, layout in versionLayout = layout }
        .padding(.horizontal, ObeliskStyle.contentPadding)
        .padding(.top, -Self.coverOverlap)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The cover, naming `version` when the page shows several.
    private func coverView(version coverVersion: GameVersion?, installation: String?) -> some View {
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
                }
            }
            .modifier(VersionCoverMatch(installation: installation, namespace: versionCovers))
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
        let notes = [
            gameNote(storefront: Model.Store.storefront, id: Model.Store.name(game.id), language: L10n.languageCode),
            dlssOnMetalfxStopped ? L10n.string("ui.game.dlss_on_metalfx_stopped") : nil,
            fsr4Stopped ? L10n.string("ui.game.fsr4_stopped") : nil,
        ].compactMap { $0 }
        return notes.isEmpty ? nil : notes.joined(separator: "\n\n")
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
            content
        }
        .padding(.horizontal, ObeliskStyle.contentPadding)
        .padding(.top, 34)
        .padding(.bottom, 40)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The game's Game action. It reads the action in its own body, and its button
/// the progress, so neither redraws the page.
struct GamePageAction<Model: LibraryStorefront>: View {
    let model: Model
    let game: Model.Game

    private var installations: GameInstallations<Model.Store> { model.installations }

    var body: some View {
        if let action = installations.selectedAction {
            GameActionButton(action: action, gameName: game.title, subtitle: subtitle(for: action),
                             buildMenu: buildMenu(for: action))
        }
    }

    /// An installation on another platform or branch leaves Download's menu available.
    func buildMenu(for action: GameAction) -> GameBuildMenu? {
        guard action.build != nil, let choice = installations.downloadBuildChoice else { return nil }
        return GameBuildMenu(choice: choice, choose: installations.chooseBuild, versionName: versionName)
    }

    private func versionName(for platform: GamePlatform) -> String? {
        let version = installations.shownVersion(of: game.id, platform: platform)
        return model.versionName(for: version, platform: platform)
    }

    func subtitle(for action: GameAction) -> String? {
        action.build.map { $0.label(detail: versionName(for: $0)) }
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

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(title)
                .font(.system(size: 22, weight: .bold))
                .accessibilityAddTraits(.isHeader)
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
