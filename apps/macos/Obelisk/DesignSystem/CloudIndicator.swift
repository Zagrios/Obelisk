import SwiftUI

/// What a game's Cloud indicator shows. Rust derives the persisted state;
/// this adds the live states: a sync in progress and a running game.
struct CloudIndicatorPresentation: Equatable {
    enum Tone: Equatable { case normal, warning, muted }

    /// `nil` shows progress instead of a symbol.
    let symbol: String?
    let value: String
    let tone: Tone
    private(set) var details: [String] = []

    /// `nil` hides the indicator. An uninstalled game shows it only while an
    /// upload is pending, and a game its storefront keeps no Cloud saves for
    /// never shows it. A missing record means the game never synced.
    static func make(saved: CloudIndicator?, isSyncing: Bool, isPlaying: Bool, isInstalled: Bool,
                     now: Date = Date()) -> CloudIndicatorPresentation? {
        let saved = saved ?? CloudIndicator(state: .neverSynced, gameSession: false, syncedAt: nil,
                                            uploadedAt: nil, failureKey: nil,
                                            pendingUpload: false, installationRemoved: false)
        guard isInstalled || saved.pendingUpload else { return nil }
        // Not even its launch check shows: only a guard its game left behind
        // still asks for the next launch or maintenance.
        if saved.state == .noCloud, !saved.gameSession || isPlaying { return nil }
        if isSyncing {
            return CloudIndicatorPresentation(symbol: nil, value: L10n.string("ui.cloud.indicator.syncing"), tone: .normal)
        }
        guard var status = status(saved, isPlaying: isPlaying, now: now) else { return nil }
        if status.tone == .warning, let key = saved.failureKey {
            status.details.append(L10n.message(key))
        }
        if let uploaded = saved.uploadedAt {
            let date = CloudSyncDate.text(Date(timeIntervalSince1970: TimeInterval(uploaded)), now: now)
            status.details.append(L10n.string("ui.cloud.indicator.uploaded_at", date))
        }
        return status
    }

    private static func status(_ saved: CloudIndicator, isPlaying: Bool, now: Date) -> Self? {
        let lastSync = saved.syncedAt.map { CloudSyncDate.text(Date(timeIntervalSince1970: TimeInterval($0)), now: now) }
        let pending = L10n.string("ui.cloud.indicator.pending")
        if saved.gameSession {
            if isPlaying {
                return CloudIndicatorPresentation(symbol: "cloud", value: lastSync ?? L10n.string("ui.cloud.indicator.never"),
                                                  tone: .normal)
            }
            // The next launch or maintenance recovers a guard nobody holds.
            return .warning(pending)
        }
        switch saved.state {
        case .recoveryNeeded:
            return .warning(pending)
        case .uploadUncertain:
            return .warning(L10n.string("ui.cloud.indicator.unconfirmed"))
        case .localChanges:
            return .warning(L10n.string("ui.cloud.indicator.local"))
        case .conflict:
            return .warning(L10n.string("ui.cloud.indicator.conflict"))
        case .pending:
            return .warning(lastSync.map { L10n.string("ui.cloud.indicator.pending_since", $0) }
                            ?? L10n.string("ui.cloud.indicator.local"))
        case .unavailable:
            return CloudIndicatorPresentation(symbol: "icloud.slash", value: L10n.string("ui.cloud.indicator.unavailable"),
                                              tone: .normal)
        case .noCloud:
            return nil
        case .lastFailed:
            return .warning(L10n.string("ui.cloud.indicator.failed"))
        case .synced:
            let value = lastSync.map { L10n.string("ui.cloud.indicator.synced_at", $0) } ?? L10n.string("ui.cloud.indicator.synced")
            return CloudIndicatorPresentation(symbol: "icloud", value: value, tone: .normal)
        case .neverSynced:
            return CloudIndicatorPresentation(symbol: "icloud", value: L10n.string("ui.cloud.indicator.never"), tone: .muted)
        }
    }

    private static func warning(_ value: String) -> CloudIndicatorPresentation {
        CloudIndicatorPresentation(symbol: "exclamationmark.icloud", value: value, tone: .warning)
    }
}

/// A Last Cloud sync reads relative for a week, then as a day and month. The
/// year appears only when it is not the current one.
enum CloudSyncDate {
    static func text(_ date: Date, now: Date = Date(), locale: Locale = L10n.locale,
                     calendar: Calendar = .current) -> String {
        let elapsed = now.timeIntervalSince(date)
        if elapsed < 60 { return L10n.string("ui.cloud.date.just_now") }
        if elapsed < 7 * 86_400 {
            let formatter = RelativeDateTimeFormatter()
            formatter.locale = locale
            formatter.calendar = calendar
            formatter.unitsStyle = .short
            return formatter.localizedString(for: date, relativeTo: now)
        }
        let style = Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone).day().month(.abbreviated)
        let sameYear = calendar.component(.year, from: date) == calendar.component(.year, from: now)
        return date.formatted(sameYear ? style : style.year())
    }
}

/// A game page's Cloud metric. Its menu starts Cloud maintenance of the
/// game, which is also how the player retries a failed one.
struct CloudIndicatorButton: View {
    let presentation: CloudIndicatorPresentation
    let canSync: Bool
    let sync: () -> Void
    @State private var isHovered = false

    var body: some View {
        Menu {
            if !presentation.details.isEmpty {
                ForEach(presentation.details, id: \.self) { Text($0) }
                Divider()
            }
            Button(L10n.string("ui.cloud.sync_now"), systemImage: "arrow.triangle.2.circlepath", action: sync)
                .disabled(!canSync)
        } label: {
            GameMetricLabel(caption: L10n.string("ui.cloud.indicator.caption"), isHighlighted: isHovered && canSync) {
                icon
            } value: {
                if presentation.tone == .muted {
                    Text(presentation.value).foregroundStyle(.tertiary)
                } else {
                    Text(presentation.value)
                }
            }
        }
        .menuStyle(.button)
        .obeliskButtonStyle(.plain)
        .menuIndicator(.hidden)
        // Horizontally flexible so a narrow metrics row truncates the value.
        .fixedSize(horizontal: false, vertical: true)
        .disabled(!canSync && presentation.details.isEmpty)
        .onHover { isHovered = $0 }
        .accessibilityLabel(L10n.string("ui.cloud.indicator.caption"))
        .accessibilityValue(([presentation.value] + presentation.details).joined(separator: ". "))
        .accessibilityIdentifier("game-cloud-indicator")
        .help(presentation.details.isEmpty ? L10n.string("ui.cloud.indicator.help")
                                           : presentation.details.joined(separator: "\n"))
    }

    @ViewBuilder private var icon: some View {
        if let symbol = presentation.symbol {
            GameMetricSymbol(name: symbol, isWarning: presentation.tone == .warning)
        } else {
            ProgressView().controlSize(.small).frame(width: 26, height: 26)
        }
    }
}
