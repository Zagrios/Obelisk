import SwiftUI
import UniformTypeIdentifiers

/// The sidebar's Other section: the games and applications the player added
/// by hand, from no storefront, under the libraries' floating glass bar, and
/// the page of the one opened.
struct OtherView: View {
    @Bindable var model: AddedProgramsModel
    @Namespace private var namespace
    @State private var bar = StorefrontBarState()
    @State private var source: GameOpeningSource?
    @State private var picksProgram = false
    @State private var picked: PickedFile?
    @State private var libraryScroll = LibraryScrollMemory()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var title: String { LibrarySection.other.title }

    var body: some View {
        ZStack {
            if let program = model.selectedProgram {
                AddedProgramPage(model: model, program: program)
                    .id(program.id)
                    .zIndex(1)
                    .transition(.asymmetric(insertion: .identity, removal: .opacity))
            } else {
                AddedLibraryPage(model: model, scrollMemory: libraryScroll, open: open, add: add)
                    .transition(.asymmetric(insertion: .identity,
                                            removal: .opacity.combined(with: .scale(scale: reduceMotion ? 1 : 0.94))))
            }
        }
        .overlay(alignment: .top) {
            LibraryGlassBar(
                searchText: $model.searchText,
                searchLabel: L10n.string("ui.search.store_library", title),
                showsBackdrop: bar.showsBackdrop,
                game: model.selectedProgram.map { program in
                    LibraryGlassBar.GameBar(title: program.title, libraryTitle: title,
                                            showsTitle: bar.showsGameTitle, back: back)
                }
            ) {
                if model.selectedProgram == nil {
                    StorefrontGlassButton(systemName: "plus", label: L10n.string("ui.added.add"),
                                          identifier: "added-add", action: add)
                        .disabled(model.isUnreadable)
                }
            }
        }
        .environment(\.storefrontBar, bar)
        .environment(\.gameTransition, GameTransition(namespace: namespace, source: source))
        .ignoresSafeArea(.container, edges: .top)
        .fileImporter(isPresented: $picksProgram, allowedContentTypes: AddProgramSheet.programTypes) { result in
            if case let .success(url) = result { picked = PickedFile(url: url) }
        }
        .sheet(item: $picked) { file in
            AddProgramSheet(fileName: file.url.lastPathComponent, read: { try await model.pick(file.url) },
                            add: { title, role in
                                // Its page shows what comes next, an installer's run above all.
                                if let program = await model.add(file.url, title: title, role: role) {
                                    open(program, from: nil)
                                }
                            }) { picked = nil }
        }
        .errorAlert(title, message: $model.errorMessage)
    }

    private func add() { picksProgram = true }

    private func open(_ program: AddedProgram, from source: GameOpeningSource?) {
        self.source = source
        withAnimation(ObeliskStyle.pageAnimation(reduceMotion: reduceMotion)) { model.open(program) }
    }

    private func back() {
        withAnimation(ObeliskStyle.pageAnimation(reduceMotion: reduceMotion)) { model.closeProgram() }
    }
}

/// A file the player picked to add.
private struct PickedFile: Identifiable {
    let url: URL
    var id: URL { url }
}

/// The Added programs as every library shows its games: the featured one as
/// the hero, then those the search and the filter keep, in the order the
/// player picks, and an invitation to add one while there is none.
private struct AddedLibraryPage: View {
    @Bindable var model: AddedProgramsModel
    let scrollMemory: LibraryScrollMemory
    let open: (AddedProgram, GameOpeningSource) -> Void
    let add: () -> Void
    @State private var position: ScrollPosition
    @Environment(\.storefrontBar) private var bar

    private static var columns: [GridItem] {
        [GridItem(.adaptive(minimum: 160, maximum: 220), spacing: 16, alignment: .top)]
    }

    init(model: AddedProgramsModel, scrollMemory: LibraryScrollMemory,
         open: @escaping (AddedProgram, GameOpeningSource) -> Void, add: @escaping () -> Void) {
        self.model = model
        self.scrollMemory = scrollMemory
        self.open = open
        self.add = add
        let offset = scrollMemory.offset
        _position = State(initialValue: offset > 0 ? ScrollPosition(y: offset) : ScrollPosition())
    }

    var body: some View {
        let hero = model.hero
        let shown = model.shown
        let backdropOffset = hero == nil ? 0 : ObeliskStyle.libraryHeroHeight
        return StorefrontScrollView {
            VStack(alignment: .leading, spacing: 0) {
                if let hero {
                    LibraryHero(
                        title: hero.title,
                        details: [
                            hero.lastPlayedDate.map { .init(symbol: "calendar", text: GameFormatting.lastPlayed($0)) },
                            hero.playtimeDuration.map { .init(symbol: "clock", text: GameFormatting.playtime($0)) },
                        ].compactMap { $0 },
                        action: model.action(for: hero, in: .library),
                        open: { open(hero, .hero) }
                    ) {
                        AddedHeroArtwork(program: hero)
                    } logo: {
                        AddedHeroLogo(program: hero)
                    }
                }
                VStack(alignment: .leading, spacing: 22) {
                    header(count: shown.count)
                    content(shown)
                }
                .padding(.horizontal, ObeliskStyle.contentPadding)
                .padding(.top, hero == nil ? 12 : 30)
                .padding(.bottom, 36)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .scrollPosition($position)
        .onScrollGeometryChange(for: CGFloat.self, of: { $0.contentOffset.y + $0.contentInsets.top }) { _, offset in
            scrollMemory.offset = offset
        }
        .onScrollGeometryChange(for: Bool.self, of: { $0.contentOffset.y + $0.contentInsets.top > backdropOffset }) { _, under in
            bar?.showsBackdrop = under
            bar?.showsGameTitle = false
        }
        .ignoresSafeArea(.container, edges: .top)
    }

    private var storeTitle: String { LibrarySection.other.title }

    /// Its title and how many programs show, then its filters and its order,
    /// beside them while they fit.
    private func header(count: Int) -> some View {
        let title = VStack(alignment: .leading, spacing: 3) {
            Text(storeTitle)
                .font(.system(size: 22, weight: .bold))
                .accessibilityAddTraits(.isHeader)
            if !model.programs.isEmpty {
                Text(LibrarySection.other.gameCount(count))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            }
        }
        .fixedSize()
        let filters = LibraryFilterPicker(storeTitle: storeTitle, filters: StorefrontLibraryFilter.allCases,
                                          selection: $model.filter)
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 14) {
                title
                Spacer(minLength: 16)
                filters
                sortButton
            }
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 14) {
                    title
                    Spacer(minLength: 16)
                    sortButton
                }
                filters
            }
        }
    }

    private var sortButton: some View {
        LibrarySortButton(
            storeTitle: storeTitle,
            sortTitle: model.sort.title,
            options: AddedProgramsModel.sorts.map { sort in
                StorefrontSortOption(id: sort.id, title: sort.menuTitle, isSelected: model.sort == sort) {
                    model.sort = sort
                }
            }
        )
    }

    @ViewBuilder private func content(_ shown: [AddedProgram]) -> some View {
        if model.isUnreadable {
            SheetNotice(kind: .failure, text: L10n.string("ui.added.unreadable"))
        } else if model.programs.isEmpty {
            AddedEmptyLibrary(add: add)
        } else if shown.isEmpty {
            StorefrontEmptyLibrary(searchText: $model.searchText, filter: $model.filter, stores: [], refresh: {})
        } else {
            LazyVGrid(columns: Self.columns, alignment: .leading, spacing: 18) {
                ForEach(shown) { program in
                    LibraryCoverCard(
                        title: program.title,
                        accessibilityLabel: L10n.string("ui.library.game_accessibility", program.title,
                                                        GameFormatting.lastPlayed(program.lastPlayedDate)),
                        help: [program.title, program.playtimeDuration.map(GameFormatting.playtime)]
                            .compactMap { $0 }.joined(separator: " · "),
                        action: model.action(for: program, in: .library),
                        matchID: program.id,
                        open: { open(program, .cover) }
                    ) {
                        AddedCover(program: program)
                    }
                }
            }
        }
    }
}

/// What the Other section offers before the player added anything.
private struct AddedEmptyLibrary: View {
    let add: () -> Void

    var body: some View {
        VStack(spacing: 14) {
            SymbolTile(name: "square.grid.2x2", colors: TileColors.blue, size: 56)
            Text(L10n.string("ui.added.empty_title"))
                .font(.system(size: 17, weight: .bold))
            Text(L10n.string("ui.added.empty_message"))
                .font(.system(size: 13))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 440)
                .fixedSize(horizontal: false, vertical: true)
            AccentCapsuleButton(title: L10n.string("ui.added.add"), systemImage: "plus", size: .large,
                                identifier: "added-add-first", action: add)
                .padding(.top, 4)
        }
        .frame(maxWidth: .infinity, minHeight: 320)
    }
}
