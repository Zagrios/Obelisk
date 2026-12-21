import AppKit
import SwiftUI

struct SidebarView: View {
    @Bindable var model: AppModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        List(selection: selection(where: { $0 != .settings })) {
            row(.home, title: LibrarySection.home.title)

            Section {
                ForEach(model.accounts, id: \.slot) { row($0.tab, title: model.title(of: $0)) }
                row(.other, title: LibrarySection.other.title)
            } header: {
                Text(L10n.string("ui.library.title"))
                    .font(.system(size: 13, weight: .semibold))
            }
        }
        .listStyle(.sidebar)
        .environment(\.sidebarRowSize, .large)
        .toolbar(removing: .sidebarToggle)
        .background { SidebarCollapseLock() }
        // The download queue, then Settings, stay at the bottom of the
        // sidebar, whatever its height.
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                if model.downloads.isVisible {
                    DownloadsSidebarButton(downloads: model.downloads, game: model.downloadGame,
                                           open: model.openDownload)
                        .padding(.horizontal, 10)
                        .padding(.top, 6)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
                List(selection: selection(where: { $0 == .settings })) {
                    row(.settings, title: LibrarySection.settings.title)
                }
                .listStyle(.sidebar)
                .environment(\.sidebarRowSize, .large)
                .scrollDisabled(true)
                .frame(height: 52)
            }
            .animation(.spring(response: 0.35, dampingFraction: 0.85), value: model.downloads.isVisible)
        }
    }

    /// One list's share of the app's single selection.
    private func selection(where owns: @escaping (LibraryTab) -> Bool) -> Binding<LibraryTab?> {
        Binding(
            get: { owns(model.selection) ? model.selection : nil },
            set: { if let tab = $0 { show(tab) } }
        )
    }

    /// Shows the tab at its first page. Picking the tab already shown
    /// leaves its game page with the page's own motion.
    private func show(_ tab: LibraryTab) {
        let animation = tab == model.selection ? ObeliskStyle.pageAnimation(reduceMotion: reduceMotion) : nil
        withAnimation(animation) { model.show(tab) }
    }

    private func row(_ tab: LibraryTab, title: String) -> some View {
        Label {
            Text(title)
                .lineLimit(1)
                .help(title)
        } icon: {
            sidebarIcon(tab.section)
        }
        .listItemTint(tab == .settings ? .monochrome : .fixed(ObeliskStyle.accent))
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        // The list does not tell a click on the row already selected. A click
        // on another row comes through both.
        .simultaneousGesture(TapGesture().onEnded { show(tab) })
        .pointerCursor()
        .tag(tab)
    }

    @ViewBuilder
    private func sidebarIcon(_ section: LibrarySection) -> some View {
        if let logoAssetName = section.logoAssetName {
            Image(logoAssetName)
                .renderingMode(.template)
                .resizable()
                .scaledToFit()
                .frame(width: 20, height: 20)
                .accessibilityHidden(true)
        } else {
            Image(systemName: section.symbol)
        }
    }
}

/// Keeps the sidebar shown: dragging its divider does not collapse it, nor
/// does a narrower window. At its fixed width, AppKit then shows the cursor
/// of a divider that cannot go left, as Music's does. SwiftUI has no setting
/// for this, so the lock reaches the split view item behind the
/// NavigationSplitView.
private struct SidebarCollapseLock: NSViewRepresentable {
    func makeNSView(context: Context) -> LockView { LockView() }

    func updateNSView(_ nsView: LockView, context: Context) { nsView.lock() }

    final class LockView: NSView {
        /// SwiftUI makes the sidebar collapsible again each time it updates
        /// the split view, after this view's own update: the lock answers
        /// each of those changes.
        private var collapsible: NSKeyValueObservation?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            lock()
        }

        func lock() {
            guard collapsible == nil else { return }
            var view = superview
            while let current = view, !(current is NSSplitView) { view = current.superview }
            guard let controller = (view as? NSSplitView)?.delegate as? NSSplitViewController,
                  let sidebar = controller.splitViewItems.first(where: { $0.behavior == .sidebar })
            else { return }
            if sidebar.isCollapsed { sidebar.isCollapsed = false }
            collapsible = sidebar.observe(\.canCollapse, options: .initial) { item, _ in
                if item.canCollapse { item.canCollapse = false }
            }
        }
    }
}
