import SwiftUI

struct CompatibilitySheet: View {
    let ratings: CompatibilityRatings
    @Bindable var draft: RatingDraft
    var makeReport: @MainActor (BugReportSubject) -> BugReportModel = { BugReportModel(subject: $0, sources: .live) }
    @State private var report: BugReportModel?
    @State private var hovered: Int?
    @FocusState private var editing: Bool

    private var sending: Bool { draft.phase == .sending }

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            SheetHeader(title: draft.run.name, subtitle: L10n.string("ui.rating.question"),
                        symbol: "star.fill", colors: TileColors.gold)
            VStack(spacing: 8) {
                HStack(spacing: 4) {
                    ForEach(1...5, id: \.self) { star in
                        let label = "\(star)/5, \(ratingDescription(star))"
                        Button { draft.rating = star } label: {
                            Image(systemName: star <= (hovered ?? draft.rating) ? "star.fill" : "star")
                                .font(.system(size: 28, weight: .medium))
                                .foregroundStyle(star <= (hovered ?? draft.rating) ? Color.orange : Color.secondary)
                                .frame(width: 44, height: 40)
                                .contentShape(.rect)
                        }
                        .obeliskButtonStyle(.plain)
                        .onHover { inside in
                            if inside { hovered = star }
                            else if hovered == star { hovered = nil }
                        }
                        .accessibilityLabel(label)
                        .accessibilityAddTraits(draft.rating == star ? .isSelected : [])
                        .accessibilityIdentifier("rating-star-\(star)")
                    }
                }
                Text(ratingDescription(hovered ?? draft.rating))
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity)
            .disabled(sending)
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    SheetFieldLabel(text: L10n.string("ui.rating.comment"))
                    Spacer()
                    let count = draft.comment.count
                    let counter = "\(count)/\(RatingDraft.commentLimit)"
                    Text(counter)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(count > RatingDraft.commentLimit ? Color.red : Color.secondary)
                }
                TextEditor(text: $draft.comment)
                    .onChange(of: draft.comment) { _, value in
                        if value.count > RatingDraft.commentLimit {
                            draft.comment = String(value.prefix(RatingDraft.commentLimit))
                        }
                    }
                    .font(.system(size: 13))
                    .scrollContentBackground(.hidden)
                    .focused($editing)
                    .padding(9)
                    .frame(height: 84)
                    .modifier(SignInWell(isFocused: editing))
                    .accessibilityLabel(L10n.string("ui.rating.comment"))
                    .accessibilityIdentifier("rating-comment")
                    .disabled(sending)
            }
            if let subject = draft.reportSubject {
                ObeliskCard {
                    ObeliskRow(title: L10n.string("ui.game.report")) {
                        SymbolTile(name: "ladybug.fill", colors: TileColors.red)
                    } detail: {
                        Text(L10n.string("ui.rating.sos"))
                    } accessory: {
                        GameReportButton(subject: subject, gameName: draft.run.name)
                            .environment(\.reportBug) { subject in
                                let model = makeReport(subject)
                                model.description = draft.trimmed
                                report = model
                            }
                            .disabled(sending)
                    }
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                if let arguments = draft.run.options?.customArguments {
                    Text(L10n.string("ui.rating.custom_arguments"))
                        .font(.caption).foregroundStyle(.secondary)
                    RatingArguments(values: arguments)
                        .padding(.bottom, 4)
                }
                RatingConfigurationButton(details: draft.run.configuration)
                Text(L10n.string("ui.rating.privacy"))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .fixedSize(horizontal: false, vertical: true)
            if case let .failed(tooMany) = draft.phase {
                SheetNotice(kind: .failure, text: L10n.string(tooMany ? "ui.report.too_many" : "ui.report.failed"))
            }
            HStack(spacing: 10) {
                if let score = ratings.scores[draft.run.game] {
                    Link(destination: score.page) {
                        Label(score.value, systemImage: "arrow.up.right.square")
                    }
                    .help(L10n.string("ui.rating.count", score.count))
                }
                Spacer(minLength: 0)
                GlassCapsuleButton(title: L10n.string("ui.common.cancel"), size: .large,
                                   identifier: "rating-cancel") { ratings.draft = nil }
                    .keyboardShortcut(.cancelAction)
                    .disabled(sending)
                AccentCapsuleButton(title: L10n.string("ui.report.send"), systemImage: "paperplane.fill",
                                    size: .large, isBusy: sending, identifier: "rating-send") {
                    Task { await ratings.send(draft) }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!draft.canSend)
            }
        }
        .padding(24)
        .frame(width: 500)
        .tint(ObeliskStyle.accent)
        .interactiveDismissDisabled(sending)
        .accessibilityIdentifier("compatibility-sheet")
        .sheet(item: $report) { model in
            BugReportSheet(model: model) { report = nil }
        }
    }
}

private func ratingDescription(_ rating: Int) -> String {
    switch rating {
    case 1: L10n.string("ui.rating.broken")
    case 2: L10n.string("ui.rating.poor")
    case 3: L10n.string("ui.rating.playable")
    case 4: L10n.string("ui.rating.good")
    case 5: L10n.string("ui.rating.perfect")
    default: L10n.string("ui.rating.choose")
    }
}

private struct RatingArguments: View {
    let values: [String]

    var body: some View {
        let arguments = values.map { value in
            value.isEmpty || value.contains(" ") ? "\"" + value + "\"" : value
        }
        ScrollView(.horizontal) {
            Text(verbatim: arguments.joined(separator: " "))
                .font(.caption.monospaced())
                .textSelection(.enabled)
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}

private struct RatingConfigurationButton: View {
    let details: RatingConfiguration
    @State private var showsOptions = false

    var body: some View {
        Button { showsOptions = true } label: {
            HStack(spacing: 6) {
                Label(configuration, systemImage: "slider.horizontal.3")
                Image(systemName: "info.circle").foregroundStyle(ObeliskStyle.accent)
            }
            .font(.system(size: 12, weight: .medium))
        }
        .obeliskButtonStyle(.plain)
        .help(L10n.string("ui.launch_settings.title"))
        .accessibilityIdentifier("rating-options")
        .popover(isPresented: $showsOptions) { launchOptions }
    }

    private var configuration: String {
        let chip = details.chip
        guard let options = details.launchOptions else { return [chip, GamePlatform.mac.name].joined(separator: " · ") }
        let engine = options.launchEngine.map { LaunchSettingsSheet.name(of: $0) } ?? options.engine
        let graphics = options.compatibility ? L10n.string("ui.launch_settings.graphics.compatibility")
            : LaunchSettingsSheet.name(of: options.graphics == "dxmt" ? LaunchGraphics.dxmt : .d3dMetal)
        return [chip, GamePlatform.windows.name, engine, graphics].joined(separator: " · ")
    }

    private var launchOptions: some View {
        VStack(alignment: .leading, spacing: 9) {
            Text(configuration).font(.headline)
            if let options = details.launchOptions {
                Divider()
                LabeledContent(L10n.string("ui.launch_settings.render_percent"),
                               value: RenderPercent.name(of: options.renderPercent))
                LabeledContent(L10n.string("ui.launch_settings.frame_cap"), value: FrameCap.name(of: options.frameCap))
                LabeledContent(L10n.string("ui.launch_settings.scroll_percent"),
                               value: ScrollPercent.name(of: options.scrollPercent))
                Divider()
                option("ui.launch_settings.ray_tracing", options.rayTracing)
                option("ui.launch_settings.metalfx_spatial", options.metalfxSpatial)
                option("ui.launch_settings.low_latency", options.lowLatency)
                option("ui.launch_settings.emulate_modes", options.emulateModes)
                option("ui.launch_settings.performance_hud", options.performanceHud)
                option("ui.launch_settings.game_mode", options.gameMode)
                if let profile = options.profileArguments {
                    arguments("ui.rating.profile_arguments", profile)
                }
                if let custom = options.customArguments {
                    arguments("ui.rating.custom_arguments", custom)
                }
            }
            Divider()
            let versions = ["macOS " + details.macosVersion, AppIdentity.name + " " + details.obeliskVersion,
                            details.voileVersion.map { "Voile " + $0 }].compactMap { $0 }
            Text(versions.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
        }
        .padding(16)
        .frame(width: 350)
    }

    @ViewBuilder private func arguments(_ title: String, _ values: [String]) -> some View {
        Divider()
        Text(L10n.string(title)).font(.caption).foregroundStyle(.secondary)
        RatingArguments(values: values)
    }

    private func option(_ title: String, _ enabled: Bool) -> some View {
        LabeledContent(L10n.string(title)) {
            Image(systemName: enabled ? "checkmark.circle.fill" : "minus.circle")
                .foregroundStyle(enabled ? Color.green : Color.secondary)
        }
    }
}

struct RatingListSheet: View {
    let ratings: CompatibilityRatings
    let list: RatingList

    private var score: CompatibilityScore? { ratings.scores[list.game] }
    private var platform: String { list.game.platform == "macos" ? GamePlatform.mac.name : GamePlatform.windows.name }

    var body: some View {
        GameListSheet(title: L10n.string("ui.rating.list"), subtitle: "\(list.name) · \(platform)", symbol: "star.fill",
                      closeIdentifier: "ratings-close", close: { ratings.browsing = nil }) {
            if score != nil || ratings.lastRun(list.game) != nil {
                HStack(spacing: 10) {
                    if let score {
                        Text(score.value)
                            .font(.system(size: 22, weight: .bold)).monospacedDigit()
                        Text(L10n.string("ui.rating.count", score.count))
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 0)
                    if let run = ratings.lastRun(list.game) {
                        AccentCapsuleButton(title: L10n.string(run.rating == 0 ? "ui.rating.rate" : "ui.rating.edit"),
                                            systemImage: "square.and.pencil", identifier: "ratings-rate") {
                            ratings.present(list.game)
                        }
                    }
                }
            }
        } content: {
            if list.reviews.isEmpty {
                if list.failed || (score == nil && ratings.tableState == .failed) {
                    SheetFailure(message: L10n.string("ui.rating.unavailable")) { retry }
                } else if list.fetchedAt == nil && (score != nil || ratings.tableState != .available) {
                    ProgressView()
                } else {
                    ContentUnavailableView(L10n.string("ui.rating.empty"), systemImage: "star",
                                           description: Text(L10n.string("ui.rating.first")))
                        .accessibilityIdentifier("ratings-empty")
                }
            } else {
                ScrollView {
                    LazyVStack(spacing: 12) {
                        ForEach(list.reviews.indices, id: \.self) { index in
                            row(list.reviews[index])
                        }
                        if list.loading {
                            ProgressView().controlSize(.small)
                        } else if list.failed {
                            SheetNotice(kind: .failure, text: L10n.string("ui.rating.unavailable"))
                            retry
                        } else if list.next != nil {
                            GlassCapsuleButton(title: L10n.string("ui.rating.more"), identifier: "ratings-more") {
                                Task { await list.fetchNext() }
                            }
                        }
                    }
                    .padding(.horizontal, 24)
                    .padding(.bottom, 24)
                }
            }
        }
        .frame(width: 560, height: 520)
        .accessibilityIdentifier("ratings-list")
        .task(id: score != nil) {
            // The score table already tells us which games have no reviews.
            if score != nil && list.fetchedAt == nil { await list.fetchNext() }
        }
    }

    private var retry: some View {
        GlassCapsuleButton(title: L10n.string("ui.common.retry"), systemImage: "arrow.clockwise",
                           identifier: "ratings-retry") {
            if score == nil { ratings.retryRefresh() }
            else { Task { await list.fetchNext() } }
        }
    }

    private func row(_ review: PlayerRating) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                let value = "\(review.rating)/5"
                HStack(spacing: 3) {
                    ForEach(1...5, id: \.self) { star in
                        Image(systemName: star <= review.rating ? "star.fill" : "star")
                            .foregroundStyle(star <= review.rating ? Color.orange : Color.secondary)
                    }
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(value)
                Text(ratingDescription(review.rating)).fontWeight(.semibold)
                Spacer(minLength: 0)
                Text(Date(timeIntervalSince1970: review.receivedAt), format: .dateTime.day().month().year().locale(L10n.locale))
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let comment = review.comment {
                Text(verbatim: comment)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            RatingConfigurationButton(details: review.configuration)
        }
        .modifier(GamePageCard(padding: 16))
    }
}
