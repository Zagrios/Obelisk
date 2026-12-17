import AppKit
import GameController
import SwiftUI

/// Visual button glyph style matching the currently active controller.
enum GamepadGlyphStyle: Equatable, Sendable {
    case xbox
    case playstation
    case nintendo

    var confirm: String {
        switch self {
        case .xbox: "A"
        case .playstation: "✕"
        case .nintendo: "A"
        }
    }

    var cancel: String {
        switch self {
        case .xbox: "B"
        case .playstation: "○"
        case .nintendo: "B"
        }
    }

    var secondary: String {
        switch self {
        case .xbox: "X"
        case .playstation: "□"
        case .nintendo: "Y"
        }
    }

    var tertiary: String {
        switch self {
        case .xbox: "Y"
        case .playstation: "△"
        case .nintendo: "X"
        }
    }

    var leftBumper: String {
        switch self {
        case .xbox: "LB"
        case .playstation: "L1"
        case .nintendo: "L"
        }
    }

    var rightBumper: String {
        switch self {
        case .xbox: "RB"
        case .playstation: "R1"
        case .nintendo: "R"
        }
    }

    static func detect(for controller: GCController) -> GamepadGlyphStyle {
        let name = "\(controller.vendorName ?? "") \(controller.productCategory)".lowercased()
        if name.contains("dualshock") || name.contains("dualsense") || name.contains("playstation") || name.contains("sony") {
            return .playstation
        }
        if name.contains("nintendo") || name.contains("switch") || name.contains("joy-con") || name.contains("pro controller") {
            return .nintendo
        }
        return .xbox
    }
}

/// Direction of a discrete navigation step from D-pad or left thumbstick.
enum GamepadDirection: Equatable, Sendable {
    case up, down, left, right
}

/// High-level UI navigation commands emitted by a connected game controller.
enum GamepadCommand: Equatable, Sendable {
    case move(GamepadDirection)
    case confirm
    case cancel
    case secondary
    case tertiary
    case previousTab
    case nextTab
}

/// One pill entry in the bottom controller hint bar.
struct GamepadHintItem: Identifiable, Equatable {
    let id: String
    let glyph: String
    let label: String
}

/// Describes which contextual hints to display in the bottom controller bar.
enum GamepadHintContext: Equatable {
    case scrolling
    case library
    case gameDetail(hasLaunchSettings: Bool)
    case sheet(canSelect: Bool)
}

/// Pure geometry math for adaptive LazyVGrid controller navigation.
enum GamepadGridMath {
    /// Computes how many columns an adaptive `LazyVGrid` with minimum width `minWidth`
    /// and horizontal `spacing` renders inside `containerWidth`.
    static func columns(containerWidth: CGFloat, minWidth: CGFloat = 160, spacing: CGFloat = 16) -> Int {
        guard containerWidth > 0 else { return 1 }
        return max(1, Int(floor((containerWidth + spacing) / (minWidth + spacing))))
    }

    /// Computes the next focused index in a `count`-item grid with `columns` per row.
    static func nextIndex(current: Int?, count: Int, columns: Int, direction: GamepadDirection) -> Int? {
        guard count > 0 else { return nil }
        let cols = max(1, columns)
        guard let idx = current, idx >= 0, idx < count else {
            return 0
        }
        switch direction {
        case .left:
            return idx > 0 ? idx - 1 : idx
        case .right:
            return idx + 1 < count ? idx + 1 : idx
        case .up:
            return idx >= cols ? idx - cols : idx
        case .down:
            let next = idx + cols
            if next < count { return next }
            // If we're on the second-to-last row and the last row is shorter, snap to the last item.
            let currentRow = idx / cols
            let lastRow = (count - 1) / cols
            return currentRow < lastRow ? count - 1 : idx
        }
    }
}

/// Obelisk FX's native GameController navigation coordinator.
///
/// Observes connected Apple `GCController` devices, translates D-pad, thumbstick,
/// face button, and shoulder inputs into menu navigation commands while Obelisk FX
/// is the active macOS application, and immediately yields all input whenever a
/// game or another application takes focus.
@MainActor @Observable
final class GamepadNavigator {
    /// Whether at least one extended gamepad is currently connected.
    private(set) var isConnected = false
    /// Whether the user is currently navigating with a controller (auto-hides on mouse use).
    private(set) var isActive = false
    /// Button glyph family matching the active controller.
    private(set) var glyphStyle: GamepadGlyphStyle = .xbox
    /// The card or hero currently highlighted by controller focus.
    var focusedID: AnyHashable?

    /// Global fallback handler installed by `RootView` (tab switching & sheet/page back).
    @ObservationIgnored var fallbackHandler: (@MainActor (GamepadCommand) -> Bool)?

    private struct Registration {
        let id: UUID
        let priority: Int
        let hints: GamepadHintContext
        let handler: @MainActor (GamepadCommand) -> Bool
    }

    @ObservationIgnored private var registrations: [Registration] = []
    private(set) var activeHints: GamepadHintContext = .scrolling

    @ObservationIgnored private var connectObserver: NSObjectProtocol?
    @ObservationIgnored private var disconnectObserver: NSObjectProtocol?
    @ObservationIgnored private var resignObserver: NSObjectProtocol?
    @ObservationIgnored private var mouseMonitor: Any?
    @ObservationIgnored private var lastMousePoint: NSPoint?
    @ObservationIgnored private var attachedControllers: Set<ObjectIdentifier> = []

    // Continuous polling / key-repeat state
    @ObservationIgnored private var heldDirection: GamepadDirection?
    @ObservationIgnored private var repeatTimer: Timer?
    @ObservationIgnored private var repeatIsInitial = true
    @ObservationIgnored private var scrollTimer: Timer?
    @ObservationIgnored private var rightStickY: Float = 0
    @ObservationIgnored private var leftStickY: Float = 0
    @ObservationIgnored private var leftStickX: Float = 0

    init() {
        guard !AppIdentity.isTestHost else { return }
        startObserving()
    }

    isolated deinit {
        stopObserving()
    }

    /// True when `matchID` is currently highlighted by controller focus.
    func isFocused(_ id: AnyHashable) -> Bool {
        isActive && focusedID == id
    }

    /// Registers a contextual handler (higher priority wins, e.g. modal sheets > pages).
    func register(id: UUID, priority: Int = 0, hints: GamepadHintContext,
                  handler: @escaping @MainActor (GamepadCommand) -> Bool) {
        if let existing = registrations.firstIndex(where: { $0.id == id }) {
            registrations[existing] = Registration(id: id, priority: priority, hints: hints, handler: handler)
        } else {
            registrations.append(Registration(id: id, priority: priority, hints: hints, handler: handler))
        }
        refreshActiveHints()
    }

    func unregister(id: UUID) {
        registrations.removeAll { $0.id == id }
        refreshActiveHints()
    }

    private func refreshActiveHints() {
        let top = topRegistration()
        let next = top?.hints ?? .scrolling
        if activeHints != next {
            activeHints = next
        }
    }

    private func topRegistration() -> Registration? {
        registrations.max { lhs, rhs in
            if lhs.priority != rhs.priority { return lhs.priority < rhs.priority }
            return false
        }
    }

    /// Hints formatted for the currently active controller and screen.
    var hintItems: [GamepadHintItem] {
        let g = glyphStyle
        var items: [GamepadHintItem] = []
        switch activeHints {
        case .library:
            items.append(.init(id: "tabs", glyph: "\(g.leftBumper)/\(g.rightBumper)",
                               label: L10n.string("ui.gamepad.switch_tab")))
            items.append(.init(id: "open", glyph: g.confirm, label: L10n.string("ui.gamepad.open")))
            items.append(.init(id: "launch", glyph: g.secondary, label: L10n.string("ui.gamepad.launch")))
            items.append(.init(id: "back", glyph: g.cancel, label: L10n.string("ui.gamepad.back")))
        case .gameDetail(let hasLaunchSettings):
            items.append(.init(id: "play", glyph: g.confirm, label: L10n.string("ui.gamepad.play")))
            if hasLaunchSettings {
                items.append(.init(id: "settings", glyph: g.secondary, label: L10n.string("ui.gamepad.settings")))
            }
            items.append(.init(id: "back", glyph: g.cancel, label: L10n.string("ui.gamepad.back")))
        case .sheet(let canSelect):
            if canSelect {
                items.append(.init(id: "confirm", glyph: g.confirm, label: L10n.string("ui.gamepad.confirm")))
            }
            items.append(.init(id: "close", glyph: g.cancel, label: L10n.string("ui.gamepad.close")))
        case .scrolling:
            items.append(.init(id: "tabs", glyph: "\(g.leftBumper)/\(g.rightBumper)",
                               label: L10n.string("ui.gamepad.switch_tab")))
            items.append(.init(id: "scroll", glyph: "↕", label: L10n.string("ui.gamepad.scroll")))
        }
        return items
    }

    private func startObserving() {
        GCController.shouldMonitorBackgroundEvents = false

        let center = NotificationCenter.default
        connectObserver = center.addObserver(forName: .GCControllerDidConnect, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.attachAllConnected()
                self.updateConnectionState()
            }
        }
        disconnectObserver = center.addObserver(forName: .GCControllerDidDisconnect, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                let liveIDs = Set(GCController.controllers().map(ObjectIdentifier.init))
                self.attachedControllers.formIntersection(liveIDs)
                self.updateConnectionState()
            }
        }
        resignObserver = center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.clearHeldInputs()
            }
        }

        // Hide controller focus smoothly when the player switches back to mouse/trackpad.
        mouseMonitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .mouseMoved]) { [weak self] event in
            MainActor.assumeIsolated {
                guard let self, self.isActive else { return }
                if event.type == .leftMouseDown || event.type == .rightMouseDown {
                    self.deactivateForMouse()
                } else if event.type == .mouseMoved {
                    let point = NSEvent.mouseLocation
                    if let last = self.lastMousePoint {
                        let dx = point.x - last.x
                        let dy = point.y - last.y
                        if dx * dx + dy * dy > 144 { // >12pt deliberate pointer move
                            self.deactivateForMouse()
                        }
                    } else {
                        self.lastMousePoint = point
                    }
                }
            }
            return event
        }

        attachAllConnected()
        updateConnectionState()
        GCController.startWirelessControllerDiscovery(completionHandler: nil)
    }

    private func attachAllConnected() {
        for controller in GCController.controllers() {
            let oid = ObjectIdentifier(controller)
            if attachedControllers.insert(oid).inserted {
                attach(controller)
            }
        }
    }

    private func stopObserving() {
        let center = NotificationCenter.default
        if let connectObserver { center.removeObserver(connectObserver) }
        if let disconnectObserver { center.removeObserver(disconnectObserver) }
        if let resignObserver { center.removeObserver(resignObserver) }
        if let mouseMonitor { NSEvent.removeMonitor(mouseMonitor) }
        clearHeldInputs()
    }

    private func deactivateForMouse() {
        isActive = false
        lastMousePoint = nil
        clearHeldInputs()
    }

    private func activateFromController(style: GamepadGlyphStyle) {
        if glyphStyle != style { glyphStyle = style }
        if !isActive {
            isActive = true
            lastMousePoint = NSEvent.mouseLocation
        }
    }

    private func updateConnectionState() {
        let connected = GCController.controllers().contains { $0.extendedGamepad != nil }
        isConnected = connected
        if let first = GCController.controllers().first(where: { $0.extendedGamepad != nil }) {
            glyphStyle = GamepadGlyphStyle.detect(for: first)
        }
        if !connected {
            isActive = false
            focusedID = nil
            clearHeldInputs()
        }
    }

    private var canAcceptInput: Bool {
        NSApp.isActive
    }

    private func attach(_ controller: GCController) {
        guard let pad = controller.extendedGamepad else { return }
        let style = GamepadGlyphStyle.detect(for: controller)
        controller.handlerQueue = .main

        // Face buttons
        pad.buttonA.pressedChangedHandler = { [weak self] _, _, pressed in
            guard pressed else { return }
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else { return }
                self.activateFromController(style: style)
                self.dispatch(.confirm)
            }
        }
        pad.buttonB.pressedChangedHandler = { [weak self] _, _, pressed in
            guard pressed else { return }
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else { return }
                self.activateFromController(style: style)
                self.dispatch(.cancel)
            }
        }
        pad.buttonX.pressedChangedHandler = { [weak self] _, _, pressed in
            guard pressed else { return }
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else { return }
                self.activateFromController(style: style)
                self.dispatch(.secondary)
            }
        }
        pad.buttonY.pressedChangedHandler = { [weak self] _, _, pressed in
            guard pressed else { return }
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else { return }
                self.activateFromController(style: style)
                self.dispatch(.tertiary)
            }
        }

        // Shoulder bumpers: switch sidebar tabs
        pad.leftShoulder.pressedChangedHandler = { [weak self] _, _, pressed in
            guard pressed else { return }
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else { return }
                self.activateFromController(style: style)
                self.dispatch(.previousTab)
            }
        }
        pad.rightShoulder.pressedChangedHandler = { [weak self] _, _, pressed in
            guard pressed else { return }
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else { return }
                self.activateFromController(style: style)
                self.dispatch(.nextTab)
            }
        }

        // D-pad discrete navigation with repeat
        pad.dpad.valueChangedHandler = { [weak self] _, x, y in
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else {
                    self?.setHeldDirection(nil)
                    return
                }
                let dir = Self.direction(x: x, y: y, threshold: 0.5)
                if dir != nil { self.activateFromController(style: style) }
                self.setHeldDirection(dir)
            }
        }

        // Left thumbstick: discrete navigation (with deadzone) + smooth scroll on non-grid pages
        pad.leftThumbstick.valueChangedHandler = { [weak self] _, x, y in
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else {
                    self?.leftStickX = 0
                    self?.leftStickY = 0
                    self?.setHeldDirection(nil)
                    return
                }
                self.leftStickX = x
                self.leftStickY = y
                let dir = Self.direction(x: x, y: y, threshold: 0.58)
                if dir != nil { self.activateFromController(style: style) }
                if case .scrolling = self.activeHints {
                    self.setHeldDirection(nil)
                    self.updateScrollLoop()
                } else {
                    self.setHeldDirection(dir)
                }
            }
        }

        // Right thumbstick: smooth vertical scrolling on any page
        pad.rightThumbstick.valueChangedHandler = { [weak self] _, _, y in
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else {
                    self?.rightStickY = 0
                    self?.updateScrollLoop()
                    return
                }
                if abs(y) > 0.2 { self.activateFromController(style: style) }
                self.rightStickY = abs(y) > 0.18 ? y : 0
                self.updateScrollLoop()
            }
        }
    }

    private static func direction(x: Float, y: Float, threshold: Float) -> GamepadDirection? {
        guard max(abs(x), abs(y)) >= threshold else { return nil }
        if abs(x) >= abs(y) {
            return x > 0 ? .right : .left
        } else {
            return y > 0 ? .up : .down
        }
    }

    private func setHeldDirection(_ next: GamepadDirection?) {
        guard next != heldDirection else { return }
        heldDirection = next
        repeatTimer?.invalidate()
        repeatTimer = nil
        guard let dir = next else { return }
        dispatch(.move(dir))
        repeatIsInitial = true
        repeatTimer = Timer.scheduledTimer(withTimeInterval: 0.36, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let activeDir = self.heldDirection, self.canAcceptInput else { return }
                self.repeatIsInitial = false
                self.dispatch(.move(activeDir))
                self.repeatTimer = Timer.scheduledTimer(withTimeInterval: 0.125, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated {
                        guard let self, let dir = self.heldDirection, self.canAcceptInput else {
                            self?.clearHeldInputs()
                            return
                        }
                        self.dispatch(.move(dir))
                    }
                }
            }
        }
    }

    private func updateScrollLoop() {
        let stickY: Float = {
            if abs(rightStickY) > 0.18 { return rightStickY }
            if case .scrolling = activeHints, abs(leftStickY) > 0.22 { return leftStickY }
            return 0
        }()
        if stickY == 0 {
            scrollTimer?.invalidate()
            scrollTimer = nil
            return
        }
        guard scrollTimer == nil else { return }
        scrollTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.canAcceptInput else {
                    self?.clearHeldInputs()
                    return
                }
                let y: Float = {
                    if abs(self.rightStickY) > 0.18 { return self.rightStickY }
                    if case .scrolling = self.activeHints, abs(self.leftStickY) > 0.22 { return self.leftStickY }
                    return 0
                }()
                guard y != 0 else {
                    self.scrollTimer?.invalidate()
                    self.scrollTimer = nil
                    return
                }
                // Positive Y on GCController is stick-up -> scroll up (negative content offset delta).
                let speed = CGFloat(y * abs(y)) * 18.0
                self.scrollActiveWindow(deltaY: -speed)
            }
        }
    }

    private func clearHeldInputs() {
        heldDirection = nil
        rightStickY = 0
        leftStickX = 0
        leftStickY = 0
        repeatTimer?.invalidate()
        repeatTimer = nil
        scrollTimer?.invalidate()
        scrollTimer = nil
    }

    /// Dispatches a command to the highest-priority registered handler, then fallback.
    func dispatch(_ command: GamepadCommand) {
        // Order handlers highest priority first, most recently registered first on ties.
        let ordered = registrations.enumerated().sorted { lhs, rhs in
            if lhs.element.priority != rhs.element.priority {
                return lhs.element.priority > rhs.element.priority
            }
            return lhs.offset > rhs.offset
        }
        for (_, reg) in ordered {
            if reg.handler(command) {
                return
            }
        }

        // Default scroll for D-pad Up/Down when no grid handler claimed it.
        if case .move(.up) = command {
            scrollActiveWindow(deltaY: -180)
            return
        }
        if case .move(.down) = command {
            scrollActiveWindow(deltaY: 180)
            return
        }

        if let fallbackHandler, fallbackHandler(command) {
            return
        }

        // Last-resort cancel: dismiss an open macOS sheet if one is attached.
        if case .cancel = command, let keyWindow = NSApp.keyWindow, let sheet = keyWindow.attachedSheet {
            keyWindow.endSheet(sheet, returnCode: .cancel)
        }
    }

    /// Smoothly scrolls the largest vertically scrollable `NSScrollView` in the active window.
    func scrollActiveWindow(deltaY: CGFloat) {
        guard let window = NSApp.keyWindow?.attachedSheet ?? NSApp.keyWindow,
              let contentView = window.contentView,
              let scrollView = Self.primaryScrollView(in: contentView),
              let docView = scrollView.documentView else { return }

        let clip = scrollView.contentView
        let visible = clip.bounds
        let maxY = max(0, docView.bounds.height - visible.height + scrollView.contentInsets.top + scrollView.contentInsets.bottom)
        let minY = -scrollView.contentInsets.top
        let targetY = min(maxY, max(minY, visible.origin.y + deltaY))
        guard abs(targetY - visible.origin.y) > 0.1 else { return }
        clip.scroll(to: NSPoint(x: visible.origin.x, y: targetY))
        scrollView.reflectScrolledClipView(clip)
    }

    private static func primaryScrollView(in root: NSView) -> NSScrollView? {
        var best: (NSScrollView, CGFloat)?
        func visit(_ view: NSView) {
            if let sv = view as? NSScrollView, !sv.isHidden, sv.alphaValue > 0.01,
               let doc = sv.documentView, doc.bounds.height > sv.contentView.bounds.height + 8 {
                let area = sv.bounds.width * sv.bounds.height
                // Prefer the main content scroll view over the narrower sidebar list.
                let score = sv.bounds.width > 320 ? area * 4 : area
                if best == nil || score > best!.1 {
                    best = (sv, score)
                }
            }
            for child in view.subviews {
                visit(child)
            }
        }
        visit(root)
        return best?.0
    }
}

/// Holds the latest command closure without re-registering on every SwiftUI body pass.
@MainActor
private final class GamepadHandlerBox {
    var handler: @MainActor (GamepadCommand) -> Bool = { _ in false }
}

/// Registers a view's gamepad command handler for as long as the view is on screen.
private struct GamepadHandlerModifier: ViewModifier {
    let priority: Int
    let hints: GamepadHintContext
    let handler: @MainActor (GamepadCommand) -> Bool
    @Environment(GamepadNavigator.self) private var gamepad: GamepadNavigator?
    @State private var id = UUID()
    @State private var box = GamepadHandlerBox()

    func body(content: Content) -> some View {
        box.handler = handler
        return content
            .onAppear {
                let box = box
                gamepad?.register(id: id, priority: priority, hints: hints) { command in
                    box.handler(command)
                }
            }
            .onChange(of: hints) { _, newHints in
                let box = box
                gamepad?.register(id: id, priority: priority, hints: newHints) { command in
                    box.handler(command)
                }
            }
            .onDisappear {
                gamepad?.unregister(id: id)
            }
    }
}

extension View {
    func onGamepadCommand(priority: Int = 0, hints: GamepadHintContext,
                          perform handler: @escaping @MainActor (GamepadCommand) -> Bool) -> some View {
        modifier(GamepadHandlerModifier(priority: priority, hints: hints, handler: handler))
    }
}

/// Subtle floating glass pill at the bottom of the window showing active controller
/// button prompts whenever the user is navigating with a gamepad.
struct GamepadHintBar: View {
    let navigator: GamepadNavigator

    var body: some View {
        if navigator.isActive && navigator.isConnected && !navigator.hintItems.isEmpty {
            HStack(spacing: 16) {
                ForEach(navigator.hintItems) { item in
                    HStack(spacing: 6) {
                        Text(item.glyph)
                            .font(.system(size: 11, weight: .bold, design: .rounded))
                            .foregroundStyle(.primary)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2.5)
                            .background(.primary.opacity(0.14), in: Capsule())
                        Text(item.label)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            .glassEffect(.regular, in: .capsule)
            .shadow(color: .black.opacity(0.28), radius: 14, y: 6)
            .padding(.bottom, 16)
            .allowsHitTesting(false)
            .transition(.move(edge: .bottom).combined(with: .opacity))
        }
    }
}
