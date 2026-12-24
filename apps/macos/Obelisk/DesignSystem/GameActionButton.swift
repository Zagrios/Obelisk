import SwiftUI

/// A game's Game action as its page and its library's hero show it. It reads
/// the game's progress in its own body, so a progress tick redraws the button
/// alone.
struct GameActionButton: View {
    let action: GameAction
    /// Names the game a Force Quit asks about.
    let gameName: String
    /// The game page names the download and offers the other build, if any.
    var subtitle: String?
    var buildMenu: GameBuildMenu?
    /// The Force Quit its player is asked to confirm.
    @State private var asking: GameAction?
    @State private var isHovered = false

    nonisolated static let buttonHeight: CGFloat = 44
    private nonisolated static let primaryWidth: CGFloat = 186

    /// A step outranks a byte-counted transfer: it has no per-file title to show.
    /// A closing game shows as a step, and so does a wait in the library, as
    /// its cards show one busy.
    private enum Mode { case idle, transferring, step }
    private var mode: Mode {
        switch action.kind {
        case .step, .running(.closing): .step
        case .waiting where action.place == .library: .step
        case .transferring: .transferring
        default: .idle
        }
    }

    /// Set while the game runs: the button then ends it.
    private var quitStage: GameQuitStage? {
        if case let .running(stage) = action.kind { stage } else { nil }
    }

    private var colors: [Color] {
        switch quitStage {
        case .quit, .closing: ObeliskStyle.quitGradient
        case .forceQuit: ObeliskStyle.forceQuitGradient
        case nil: action.launches ? ObeliskStyle.launchGradient : ObeliskStyle.installGradient
        }
    }

    private var symbol: String {
        if quitStage != nil { return "stop.fill" }
        return action.launches ? "play.fill" : "arrow.down.to.line"
    }

    private func showsProgress(_ transfer: GameTransfer?) -> Bool {
        switch mode {
        case .step: true
        case .transferring: transfer?.isInProgress ?? true
        case .idle: false
        }
    }
    private func helpText(_ transfer: GameTransfer?) -> String {
        switch quitStage {
        case .closing: return L10n.string("ui.game.closing_help")
        case .forceQuit: return L10n.string("ui.game.force_quit_help")
        case .quit, nil:
            if mode == .transferring { return accessibilityText(transfer) }
            if let subtitle { return "\(action.title)\n\(subtitle)" }
            return mode == .step ? action.title : transfer?.progressSummary ?? action.title
        }
    }
    private func accessibilityText(_ transfer: GameTransfer?) -> String {
        switch mode {
        case .step: action.title
        case .transferring:
            [transfer?.progressSummary ?? L10n.string("ui.transfer.preparing_accessibility"), subtitle]
                .compactMap { $0 }.joined(separator: "\n")
        case .idle: subtitle ?? ""
        }
    }

    var body: some View {
        let transfer = action.transfer()
        HStack(spacing: 8) {
            VStack(spacing: 4) {
                HStack(spacing: 0) {
                    primaryButton(transfer)
                    buildMenu
                }
                .modifier(GameActionCapsule(colors: colors, isBusy: mode != .idle,
                                            isAvailable: action.isAvailable || buildMenu != nil))

                if let subtitle {
                    Text(subtitle)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                        .frame(maxWidth: Self.primaryWidth)
                        .help(subtitle)
                        .accessibilityHidden(true)
                }
            }
            // Keep the cancel and management controls level with the capsule.
            .alignmentGuide(VerticalAlignment.center) { _ in Self.buttonHeight / 2 }

            if action.isCancellable {
                Button(action: action.cancel) {
                    StorefrontGlassIcon(systemName: "xmark", size: 12)
                }
                .obeliskButtonStyle(.plain)
                .foregroundStyle(.secondary)
                .accessibilityLabel(L10n.string("ui.transfer.cancel"))
                .help(L10n.string("ui.transfer.cancel"))
                .transition(.scale(scale: 0.5).combined(with: .opacity))
            }
        }
        .fixedSize()
        .alignmentGuide(VerticalAlignment.center) { _ in Self.buttonHeight / 2 }
        .forceQuitConfirmation(gameName, for: action, asking: $asking)
    }

    private func primaryButton(_ transfer: GameTransfer?) -> some View {
        Button { action.run(asking: $asking) } label: {
            Group {
                switch mode {
                case .step:
                    Text(action.title)
                case .transferring:
                    Text(transfer?.buttonTitle ?? L10n.string("ui.transfer.preparing_short"))
                case .idle:
                    Label(action.title, systemImage: symbol)
                }
            }
            .font(.system(size: 14, weight: .bold))
            .textCase(.uppercase)
            .tracking(0.5)
            .lineLimit(1)
            .minimumScaleFactor(0.8)
            .foregroundStyle(.white.opacity(!action.isAvailable && mode == .idle ? 0.6 : 1))
            .shadow(color: .black.opacity(0.2), radius: 1.5, y: 0.5)
            .padding(.horizontal, 18)
            .frame(width: Self.primaryWidth, height: Self.buttonHeight)
            .contentShape(.rect)
        }
        .buttonStyle(GameActionButtonStyle(isHovered: isHovered))
        .onHover { isHovered = $0 }
        .overlay(alignment: .bottom) {
            if showsProgress(transfer) {
                GameButtonProgress(fraction: mode == .step ? action.stepFraction() : transfer?.progressFraction)
                    .frame(height: 3)
                    .padding(.horizontal, 24)
                    .padding(.bottom, 6)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }
        }
        .disabled(!action.isAvailable || mode != .idle)
        .help(helpText(transfer))
        .accessibilityIdentifier("game-primary-action")
        .accessibilityValue(accessibilityText(transfer))
    }
}

/// One gradient and glass surface for the action and its optional build menu.
private struct GameActionCapsule: ViewModifier {
    let colors: [Color]
    let isBusy: Bool
    let isAvailable: Bool
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    func body(content: Content) -> some View {
        let enabled = isEnabled && isAvailable && !isBusy
        let dimmed = !enabled && !isBusy
        let capsule = content
            .background {
                LinearGradient(colors: colors, startPoint: .leading, endPoint: .trailing)
                    .saturation(dimmed ? 0.35 : 1)
                    .opacity(dimmed ? 0.5 : reduceTransparency ? 1 : 0.85)
            }
            .clipShape(.capsule)
            .contentShape(.capsule)
        if reduceTransparency {
            capsule
        } else {
            capsule.glassEffect(.regular.interactive(enabled), in: .capsule)
        }
    }
}

private struct GameActionButtonStyle: ButtonStyle {
    let isHovered: Bool
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(configuration.isPressed ? Color.black.opacity(0.12)
                        : Color.white.opacity(isHovered && isEnabled ? 0.09 : 0))
            .pointerCursor()
    }
}

private struct GameButtonProgress: View {
    let fraction: Double?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        GeometryReader { geometry in
            let width = geometry.size.width
            ZStack(alignment: .leading) {
                Capsule().fill(.white.opacity(0.25))
                if let fraction {
                    Capsule().fill(.white)
                        .frame(width: width * fraction)
                } else {
                    // Keyframes move the offset alone. A repeating animation
                    // started on appear also repeated the page's layout changes
                    // of that moment, and the bar swung outside the button.
                    Capsule().fill(.white)
                        .frame(width: width * 0.3)
                        .keyframeAnimator(initialValue: 0.0, repeating: !reduceMotion) { bar, travel in
                            bar.offset(x: width * 0.7 * travel)
                        } keyframes: { _ in
                            LinearKeyframe(1, duration: 0.9, timingCurve: .easeInOut)
                            LinearKeyframe(0, duration: 0.9, timingCurve: .easeInOut)
                        }
                }
            }
        }
    }
}

extension GameAction {
    /// Runs the action, or hands it to `asking` when its player confirms it first.
    func run(asking: Binding<GameAction?>) {
        if needsConfirmation { asking.wrappedValue = self } else { perform() }
    }
}

extension View {
    /// Asks before forcing `gameName` to quit, as macOS's own Force Quit does:
    /// what the game did not save is lost. The confirmation runs the action
    /// `asking` holds. The question goes away once `action` no longer needs
    /// it, as when the game exits by itself first.
    func forceQuitConfirmation(_ gameName: String, for action: GameAction,
                               asking: Binding<GameAction?>) -> some View {
        // Read now: the alert may clear `asking` before its button runs.
        let asked = asking.wrappedValue
        return onChange(of: action.needsConfirmation) { _, needs in
            if !needs { asking.wrappedValue = nil }
        }
        .alert(L10n.string("ui.game.force_quit_title", gameName), isPresented: Binding(
            get: { asking.wrappedValue != nil },
            set: { if !$0 { asking.wrappedValue = nil } }
        )) {
            Button(L10n.string("ui.common.cancel"), role: .cancel) {}
            Button(L10n.string("model.game.forceQuit"), role: .destructive) { asked?.perform() }
        } message: {
            Text(L10n.string("ui.game.force_quit_message"))
        }
    }
}
