import AppKit
import SwiftUI
import WebKit
import notify

/// Puts the overlay on screen and gives the game its focus back.
@MainActor
protocol OverlayPresenter: AnyObject {
    /// Covers the screen of `game`'s window, or the main screen.
    func show(_ overlay: GameOverlayController, over game: OverlayApplication?)
    /// Brings `application` back in front, when it still runs.
    func hide(returningTo application: OverlayApplication?)
}

/// What tells Voile's window drivers the overlay from another application:
/// the state of a Darwin notification, which names Obelisk's process and the
/// game's application the overlay covers (docs/CONTRACT.md, "The game
/// overlay"). Obelisk writes it before the overlay takes the keyboard, and a
/// driver reads it as its game loses the keyboard. A covered game is not told
/// it left the foreground: it stays in view under the overlay, where a game in
/// exclusive fullscreen minimizes itself behind another application.
final class OverlayCover {
    private let name: String
    private var token: Int32 = NOTIFY_TOKEN_INVALID

    init(name: String = "com.zagrios.obelisk.overlay") {
        self.name = name
        notify_register_check(name, &token)
        cover(nil)
    }

    /// The overlay is over `application`, or over none.
    func cover(_ application: pid_t?) {
        let obelisk = UInt64(UInt32(bitPattern: ProcessInfo.processInfo.processIdentifier))
        notify_set_state(token, obelisk << 32 | UInt64(UInt32(bitPattern: application ?? 0)))
    }

    /// The overlay closed and its game stays behind another application:
    /// posted, its driver puts the game in the background as for any other.
    func leaveBehind() {
        cover(nil)
        notify_post(name)
    }

    deinit {
        notify_set_state(token, 0)
        notify_cancel(token)
    }
}

/// The overlay's panel, above a game's fullscreen window and in every Space.
/// It takes the keyboard without Obelisk being the active application, which
/// macOS refuses over a game that captured the displays. Obelisk activates
/// all the same wherever it can, as Command-Tab would: a Mac game then gives
/// up the pointer it confines. A Windows game's driver gives it up either
/// way, as `OverlayCover` tells it.
@MainActor
final class GameOverlayPanelPresenter: OverlayPresenter {
    private var panel: GameOverlayPanel?
    private let cover = OverlayCover()

    func show(_ overlay: GameOverlayController, over game: OverlayApplication?) {
        let panel = self.panel ?? GameOverlayPanel(overlay: overlay)
        self.panel = panel
        if let screen = Self.screen(showing: game?.pid) ?? NSScreen.main {
            panel.setFrame(screen.frame, display: true)
        }
        cover.cover(game?.pid)
        // Key before activation, so the activation keeps it key. A game's own
        // request comes with no input to Obelisk, and macOS refuses the
        // cooperative activation then: a Mac game would keep the pointer confined.
        panel.orderFrontRegardless()
        panel.makeKey()
        NSApp.activate(ignoringOtherApps: true)
    }

    func hide(returningTo application: OverlayApplication?) {
        panel?.orderOut(nil)
        guard let application, let running = NSRunningApplication(processIdentifier: application.pid),
              !running.isTerminated else {
            cover.leaveBehind()
            return
        }
        cover.cover(nil)
        NSApp.yieldActivation(to: running)
        running.activate(from: .current, options: [])
    }

    /// The screen holding the largest window of `pid`. Quartz tells every
    /// window's owner and bounds without the Screen Recording permission.
    static func screen(showing pid: pid_t?) -> NSScreen? {
        guard let pid,
              let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                       kCGNullWindowID) as? [[String: Any]] else { return nil }
        let bounds = windows
            .filter { ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid }
            .compactMap { ($0[kCGWindowBounds as String] as? NSDictionary).flatMap { CGRect(dictionaryRepresentation: $0) } }
            .max { $0.width * $0.height < $1.width * $1.height }
        guard let bounds, let primary = NSScreen.screens.first else { return nil }
        // Quartz measures from the primary screen's top edge, AppKit from its bottom.
        let center = CGPoint(x: bounds.midX, y: primary.frame.maxY - bounds.midY)
        return NSScreen.screens.first { $0.frame.contains(center) }
    }
}

@MainActor
final class GameOverlayPanel: NSPanel {
    private var keyMonitor: Any?

    init(overlay: GameOverlayController) {
        super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        level = .gameOverlay
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        hidesOnDeactivate = false
        isReleasedWhenClosed = false
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        isMovable = false
        animationBehavior = .none
        identifier = NSUserInterfaceItemIdentifier("game-overlay")
        setAccessibilityLabel(L10n.string("ui.overlay.title"))
        contentView = NSHostingView(rootView: GameOverlayView(overlay: overlay)
            .environment(\.locale, L10n.locale)
            .environment(\.colorScheme, .dark)
            .tint(ObeliskStyle.accent))
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self, weak overlay] event in
            let consumed = MainActor.assumeIsolated {
                guard let self, let overlay, event.window === self else { return false }
                return Self.handle(event, overlay: overlay)
            }
            return consumed ? nil : event
        }
    }

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    /// Escape leaves a conversation, then a page, then the overlay. A web
    /// page keeps its own Tab and Return. The shortcut closes the overlay
    /// from here too, for a press its hot key did not take.
    private static func handle(_ event: NSEvent, overlay: GameOverlayController) -> Bool {
        if overlay.shortcut.isPressed(by: event) {
            if !event.isARepeat { overlay.toggle() }
            return true
        }
        let responder = event.window?.firstResponder as? NSView
        if event.keyCode != 53, responder?.enclosing(WKWebView.self) != nil { return false }
        return overlay.focus.handle(event) {
            if !overlay.back() { overlay.hide() }
        }
    }

    isolated deinit {
        if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
    }
}

extension NSWindow.Level {
    /// Above everything a game shows: the highest level a window takes. In
    /// exclusive fullscreen, Wine captures the displays: a shield covers
    /// every other window, and the game's own window sits one level above
    /// it, or two when it is topmost, as Direct3D makes a fullscreen window.
    static var gameOverlay: NSWindow.Level { NSWindow.Level(rawValue: Int(CGWindowLevelForKey(.maximumWindow))) }
}

private extension NSView {
    func enclosing<View: NSView>(_ type: View.Type) -> View? {
        var view: NSView? = self
        while let current = view {
            if let match = current as? View { return match }
            view = current.superview
        }
        return nil
    }
}
