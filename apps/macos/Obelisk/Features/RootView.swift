import SwiftUI

struct RootView: View {
    @Bindable var model: AppModel
    @Environment(\.colorScheme) private var colorScheme
    @State private var friendsAvatars = FriendsAvatarCache()
    @State private var shownFriends: FriendsPresentationState?
    @State private var windowSize = CGSize(width: 1120, height: 760)

    var body: some View {
        NavigationSplitView {
            SidebarView(model: model)
                .navigationSplitViewColumnWidth(ObeliskStyle.sidebarWidth)
        } detail: {
            Group {
                switch model.selection {
                case .home: HomeView(model: model)
                // A view of its own for each account: nothing one shows
                // carries over to another's.
                case .account(let slot): AccountLibraryView(model: model, slot: slot).id(slot)
                case .other: OtherView(model: model.added)
                case .settings: SettingsView(model: model)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ObeliskPalette(colorScheme: colorScheme).background)
        }
        .frame(minWidth: 860, minHeight: 600)
        .tint(ObeliskStyle.accent)
        .onGeometryChange(for: CGSize.self) { $0.size } action: { windowSize = $0 }
        .sheet(isPresented: Binding(get: { model.presentedFriends != nil }, set: { if !$0 { model.closeFriends() } })) {
            // The last friends shown, while the sheet goes away.
            if let friends = model.presentedFriends ?? shownFriends {
                FriendsModal(state: friends, avatars: friendsAvatars, chat: model.chat(of: friends.account),
                             dismiss: { model.closeFriends() },
                             retry: model.retryPresentedFriends, signIn: model.signInPresentedFriends)
                    .frame(width: 520, height: 550)
                    .id(friends.account)
            }
        }
        .sheet(item: $model.presentedStore) { store in
            // As large as the window leaves room for: a sheet does not keep
            // within it.
            StorefrontStoreModal(store: store) { model.presentedStore = nil }
                .frame(width: min(1100, max(640, windowSize.width - 120)),
                       height: max(460, windowSize.height - 50))
        }
        .environment(\.presentStore) { model.presentedStore = $0 }
        .sheet(item: $model.bugReport) { report in
            BugReportSheet(model: report) { model.bugReport = nil }
        }
        .environment(\.reportBug) { model.reportBug($0) }
        .sheet(isPresented: Bindable(model.support).isPresented) {
            SupportSheet(model: model.support) { model.support.isPresented = false }
        }
        .sheet(item: Bindable(model.ratings).browsing, onDismiss: model.ratings.presentNext) { list in
            RatingListSheet(ratings: model.ratings, list: list)
        }
        .sheet(item: Bindable(model.ratings).draft, onDismiss: model.ratings.presentNext) { draft in
            CompatibilitySheet(ratings: model.ratings, draft: draft)
        }
        .environment(model.ratings)
        .environment(model)
        .environment(model.gamepad)
        .overlay(alignment: .bottom) {
            GamepadHintBar(navigator: model.gamepad)
                .animation(.easeOut(duration: 0.18), value: model.gamepad.isActive)
        }
        .onAppear {
            model.gamepad.fallbackHandler = { [model] command in
                switch command {
                case .previousTab:
                    model.stepSidebarTab(by: -1)
                    return true
                case .nextTab:
                    model.stepSidebarTab(by: 1)
                    return true
                case .cancel:
                    if model.presentedFriends != nil {
                        model.closeFriends()
                        return true
                    }
                    if model.presentedStore != nil {
                        model.presentedStore = nil
                        return true
                    }
                    if model.bugReport != nil {
                        model.bugReport = nil
                        return true
                    }
                    if model.support.isPresented {
                        model.support.isPresented = false
                        return true
                    }
                    if model.homeGame != nil {
                        model.closeHomeGame()
                        return true
                    }
                    if model.selection != .home {
                        model.show(.home)
                        return true
                    }
                    return false
                default:
                    return false
                }
            }
        }
        // A store belongs to the library it opened from.
        .onChange(of: model.selection) {
            model.presentedStore = nil
            model.gamepad.focusedID = nil
        }
        .onChange(of: model.presentedFriends?.account, initial: true) { _, account in
            friendsAvatars.activate(account: account)
            if let friends = model.presentedFriends { shownFriends = friends }
        }
        .sheet(isPresented: Binding(get: { model.presentedPrompt != nil }, set: { _ in })) {
            if let prompt = model.presentedPrompt {
                // Each storefront's question is a view of its own, though two
                // storefronts may ask with the same sheet.
                model.promptSheet(for: prompt).id(prompt).interactiveDismissDisabled()
            }
        }
    }
}

/// The library of the account of `slot`, or its sign-in.
private struct AccountLibraryView: View {
    let model: AppModel
    let slot: AccountSlot

    var body: some View {
        switch slot.section {
        case .steam:
            if let account = model.steam[slot] { SteamView(model: account) }
        case .epic:
            if let account = model.epic[slot] { EpicView(model: account) }
        case .gog:
            if let account = model.gog[slot] { GogView(model: account) }
        case .xbox:
            if let account = model.xbox[slot] { XboxView(model: account) }
        case .home, .other, .settings:
            EmptyView()
        }
    }
}
