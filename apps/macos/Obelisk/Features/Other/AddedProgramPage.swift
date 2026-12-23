import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// One Added program's page: its artwork, its launch button and what the
/// player manages of it, then what an installer installed and what Obelisk
/// knows of it.
struct AddedProgramPage: View {
    let model: AddedProgramsModel
    let program: AddedProgram
    @State private var appeared = false
    @State private var launchSettings: LaunchSettingsModel?
    @State private var profilePrompt: LaunchProfilePrompt?
    /// What the file picker picks for, kept once it closes for its answer.
    @State private var importing = Importing.cover
    @State private var isImporting = false
    @State private var renaming = false
    @State private var newTitle = ""
    @State private var confirmsRemoval = false
    @State private var isCompact = false
    @Environment(\.gameTransition) private var transition
    @Environment(\.storefrontBar) private var bar
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var colorScheme

    private var failedSession: String? {
        guard launchSettings == nil, !isImporting, !renaming, !confirmsRemoval else { return nil }
        return model.failedSession(for: program)
    }

    /// What the file picker picks for.
    private enum Importing {
        case cover, hero, program

        var types: [UTType] {
            switch self {
            case .cover, .hero: [.image]
            case .program: [UTType(filenameExtension: "exe") ?? .item]
            }
        }
    }

    private static var heroHeight: CGFloat { ObeliskStyle.libraryHeroHeight }
    private static var coverOverlap: CGFloat { 150 }
    /// Added programs earn no achievements: the button stays hidden.
    @MainActor private static let achievements = GameAchievementsModel(storeID: LibrarySection.other.rawValue,
                                                                        describe: { _ in "" })

    private var isRevealed: Bool { appeared || transition?.source == nil }

    private func reveal(_ delay: Double) -> Animation? {
        guard transition?.source != nil else { return nil }
        return reduceMotion ? .easeOut(duration: 0.2) : ObeliskStyle.pageAnimation(reduceMotion: false).delay(delay)
    }

    var body: some View {
        StorefrontScrollView {
            VStack(alignment: .leading, spacing: 0) {
                HeroBackdrop {
                    AddedHeroArtwork(program: program)
                        .opacity(isRevealed ? 1 : 0)
                        .animation(reveal(0), value: isRevealed)
                }
                .heroFrame()
                header
                details
                    .opacity(isRevealed ? 1 : 0)
                    .offset(y: isRevealed || reduceMotion ? 0 : 36)
                    .animation(reveal(0.1), value: isRevealed)
            }
        }
        .onScrollGeometryChange(for: Bool.self, of: { $0.contentOffset.y + $0.contentInsets.top > Self.heroHeight }) { _, under in
            bar?.showsBackdrop = under
        }
        .onScrollGeometryChange(for: Bool.self, of: { $0.contentOffset.y + $0.contentInsets.top > Self.heroHeight - 40 }) { _, scrolled in
            bar?.showsGameTitle = scrolled
        }
        .onGeometryChange(for: Bool.self, of: { $0.size.width < 760 }) { isCompact = $0 }
        .background {
            ObeliskPalette(colorScheme: colorScheme).background
                .opacity(isRevealed ? 1 : 0)
                .animation(reveal(0), value: isRevealed)
                .ignoresSafeArea()
        }
        .ignoresSafeArea(.container, edges: .top)
        .onAppear { appeared = true }
        .sheet(item: $launchSettings) { LaunchSettingsSheet(model: $0, gameName: program.title) }
        .sheet(item: $profilePrompt) { LaunchProfileSheet(prompt: $0, gameName: program.title) }
        .task(id: failedSession) {
            guard let session = failedSession else {
                profilePrompt = nil
                return
            }
            let prompt = await model.recommendation(for: program, session: session)
            if !Task.isCancelled, session == failedSession { profilePrompt = prompt }
        }
        .fileImporter(isPresented: $isImporting, allowedContentTypes: importing.types) { result in
            guard case let .success(url) = result else { return }
            let importing = importing
            Task { await imported(url, for: importing) }
        }
        .fileDialogDefaultDirectory(importing == .program ? model.programsFolder(of: program) : nil)
        .alert(L10n.string("ui.added.rename"), isPresented: $renaming) {
            TextField(L10n.string("ui.added.name"), text: $newTitle)
            Button(L10n.string("ui.common.cancel"), role: .cancel) {}
            Button(L10n.string("ui.added.rename_save")) {
                Task { await model.rename(program, to: newTitle) }
            }
        }
        .alert(L10n.string("ui.added.remove_title", program.title), isPresented: $confirmsRemoval) {
            Button(L10n.string("ui.common.cancel"), role: .cancel) {}
            Button(L10n.string("ui.added.remove"), role: .destructive) {
                Task { await model.remove(program) }
            }
        } message: {
            Text(removalMessage)
        }
    }

    /// What removing it deletes besides what Obelisk knows of it: a Windows
    /// program's Wine prefix, with what an installer installed there.
    private var removalMessage: String {
        if program.pinsEngine { return L10n.string("ui.added.remove_installed_message") }
        if program.isWindows { return L10n.string("ui.added.remove_windows_message") }
        return L10n.string("ui.added.remove_message")
    }

    private func pick(for importing: Importing) {
        self.importing = importing
        isImporting = true
    }

    private func imported(_ url: URL, for importing: Importing) async {
        switch importing {
        case .cover: await model.setArtwork(.cover, of: program, to: url)
        case .hero: await model.setArtwork(.hero, of: program, to: url)
        case .program: await model.choose(url, for: program)
        }
    }

    private var header: some View {
        HStack(alignment: .top, spacing: isCompact ? 20 : 28) {
            cover
            VStack(alignment: .leading, spacing: 0) {
                Color.clear.frame(height: Self.coverOverlap)
                GameLaunchRow(metrics: metrics) {
                    GameActionButton(action: model.action(for: program, in: .page), gameName: program.title)
                    menu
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

    private var cover: some View {
        let shape = RoundedRectangle(cornerRadius: ObeliskStyle.coverCornerRadius, style: .continuous)
        let flies = transition?.source == .cover && !reduceMotion
        let shown = isRevealed || flies
        return Color.clear
            .aspectRatio(ObeliskStyle.coverAspectRatio, contentMode: .fit)
            .overlay { AddedCover(program: program) }
            .clipShape(shape)
            .overlay {
                shape.strokeBorder(.white.opacity(colorScheme == .dark ? 0.12 : 0.3), lineWidth: 1)
                    .allowsHitTesting(false)
            }
            .modifier(GameCoverMatch(game: AnyHashable(program.id), isPage: true))
            .frame(width: isCompact ? 150 : 190)
            .shadow(color: .black.opacity(colorScheme == .dark ? 0.5 : 0.3), radius: 24, y: 14)
            .opacity(shown ? 1 : 0)
            .scaleEffect(shown || reduceMotion ? 1 : 0.9, anchor: .bottom)
            .offset(y: shown || reduceMotion ? 0 : 30)
            .animation(flies ? nil : reveal(0.03), value: shown)
            // The page's heading: it shows no title, as a storefront game's.
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(program.title)
            .accessibilityAddTraits(.isHeader)
    }

    private var metrics: GameMetrics {
        GameMetrics(isInstalled: true, size: nil,
                    lastPlayed: GameFormatting.lastPlayed(program.lastPlayedDate),
                    playtime: GameFormatting.playtime(program.playtimeDuration ?? .zero),
                    cloud: nil, achievements: Self.achievements, compatibility: nil)
    }

    /// What the player manages of the program: its Launch settings, its
    /// name, its artwork, its files, and its removal.
    private var menu: some View {
        let busy = model.launching == program.id || model.gameSessions.activeGame?.game == program.id
        return Menu {
            if program.isWindows {
                Button(L10n.string("ui.launch_settings.title"), systemImage: "slider.horizontal.3") {
                    launchSettings = model.launchSettings(program)
                }
                Divider()
            }
            Button(L10n.string("ui.added.rename"), systemImage: "pencil") {
                newTitle = program.title
                renaming = true
            }
            Menu(L10n.string("ui.added.artwork"), systemImage: "photo") {
                Button(L10n.string("ui.added.choose_cover")) { pick(for: .cover) }
                Button(L10n.string("ui.added.choose_hero")) { pick(for: .hero) }
                if program.cover != nil || program.hero != nil {
                    Divider()
                }
                if program.cover != nil {
                    Button(L10n.string("ui.added.reset_cover")) {
                        Task { await model.setArtwork(.cover, of: program, to: nil) }
                    }
                }
                if program.hero != nil {
                    Button(L10n.string("ui.added.reset_hero")) {
                        Task { await model.setArtwork(.hero, of: program, to: nil) }
                    }
                }
            }
            if program.isWindows {
                Button(L10n.string("ui.added.choose_program"), systemImage: "app.badge") { pick(for: .program) }
                    .disabled(busy)
            }
            Button(L10n.string("ui.game.show_files"), systemImage: "folder") {
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: program.path)])
            }
            Divider()
            Button(L10n.string("ui.added.remove"), systemImage: "trash", role: .destructive) {
                confirmsRemoval = true
            }
            .disabled(busy)
        } label: {
            StorefrontGlassIcon(systemName: "gearshape.fill", size: 15)
                .foregroundStyle(.primary)
        }
        .menuStyle(.button)
        .obeliskButtonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(L10n.string("ui.game.manage_named", program.title))
        .accessibilityIdentifier("added-management-menu")
        .help(L10n.string("ui.game.manage"))
    }

    private var details: some View {
        VStack(alignment: .leading, spacing: 26) {
            if let message = model.gameSessions.message(for: program.id, of: AddedGames.player,
                                                        otherGameRunning: L10n.string("ui.added.other_running")) {
                Text(message).font(.system(size: 12)).foregroundStyle(.secondary)
            }
            if program.isInstaller {
                AddedInstallerSection(model: model, program: program) { pick(for: .program) }
            }
            GameAboutSection(summary: "", facts: facts)
        }
        .padding(.horizontal, ObeliskStyle.contentPadding)
        .padding(.top, 34)
        .padding(.bottom, 40)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var facts: [GameAboutSection.Fact] {
        let kind = switch program.kind {
        case .mac: L10n.string("ui.added.kind_mac")
        case .windows: L10n.string("ui.added.kind_windows")
        case .installed: L10n.string("ui.added.kind_installed")
        case .installer: L10n.string("ui.added.kind_installer")
        }
        let added = Date(timeIntervalSince1970: TimeInterval(program.addedAt))
        return [
            .init(label: L10n.string("ui.added.kind"), value: kind),
            .init(label: L10n.string("ui.added.location"), value: program.path),
            .init(label: L10n.string("ui.added.added_on"),
                  value: added.formatted(.dateTime.day().month(.wide).year().locale(L10n.locale))),
        ]
    }
}

/// An installer's program: run it first, then pick the program it installed
/// among those its shortcuts start, or anywhere in its prefix.
private struct AddedInstallerSection: View {
    let model: AddedProgramsModel
    let program: AddedProgram
    let browse: () -> Void

    var body: some View {
        GamePageSection(title: L10n.string("ui.added.installer_title")) {
            VStack(alignment: .leading, spacing: 14) {
                Text(L10n.string(program.found.isEmpty ? "ui.added.installer_message" : "ui.added.installer_found"))
                    .font(.system(size: 13))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                if !program.found.isEmpty {
                    ObeliskCard {
                        ForEach(Array(program.found.enumerated()), id: \.offset) { index, shortcut in
                            if index > 0 { ObeliskCardDivider() }
                            ObeliskRow(title: shortcut.name) {
                                SymbolTile(name: "app", colors: TileColors.graphite, size: 28)
                            } accessory: {
                                GlassCapsuleButton(title: L10n.string("ui.added.choose"),
                                                   identifier: "added-choose-\(index)") {
                                    Task { await model.choose(shortcut, for: program) }
                                }
                            }
                        }
                    }
                }
                GlassCapsuleButton(title: L10n.string("ui.added.browse_drive"), systemImage: "folder",
                                   identifier: "added-browse-drive", action: browse)
            }
        }
    }
}
