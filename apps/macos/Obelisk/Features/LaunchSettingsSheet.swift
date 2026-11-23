import SwiftUI

extension LaunchRecommendation {
    struct Row: Identifiable, Equatable {
        let id: String
        let symbol: String
        let before: String
        let after: String
        var changed: Bool { before != after }
    }

    @MainActor
    var rows: [Row] {
        let before = current.key
        let after = proposed.key
        var rows = [
            Row(id: "ui.launch_settings.engine", symbol: "gearshape",
                before: LaunchSettingsSheet.name(of: current.engine), after: LaunchSettingsSheet.name(of: proposed.engine)),
            Row(id: "ui.launch_settings.translator", symbol: "cpu",
                before: LaunchSettingsSheet.name(of: current.translator), after: LaunchSettingsSheet.name(of: proposed.translator)),
            Row(id: "ui.launch_settings.backend", symbol: "display",
                before: LaunchSettingsSheet.name(of: current.renderer),
                after: LaunchSettingsSheet.name(of: proposed.renderer)),
        ]
        // Changing engines can also affect settings the player did not explicitly reset.
        func toggle(_ key: String, _ symbol: String, _ before: Bool, _ after: Bool) {
            guard before != after else { return }
            rows.append(Row(id: key, symbol: symbol,
                            before: L10n.string(before ? "ui.rating.enabled" : "ui.rating.disabled"),
                            after: L10n.string(after ? "ui.rating.enabled" : "ui.rating.disabled")))
        }
        if before.renderPercent != after.renderPercent {
            rows.append(Row(id: "ui.launch_settings.render_percent", symbol: "aspectratio",
                            before: RenderPercent.name(of: before.renderPercent), after: RenderPercent.name(of: after.renderPercent)))
        }
        if current.frameCap != proposed.frameCap {
            rows.append(Row(id: "ui.launch_settings.frame_cap", symbol: "speedometer",
                            before: FrameCap.name(of: current.frameCap), after: FrameCap.name(of: proposed.frameCap)))
        }
        toggle("ui.launch_settings.ray_tracing", "rays", before.rayTracing, after.rayTracing)
        toggle("ui.launch_settings.metalfx_spatial", "sparkles", before.metalfxSpatial, after.metalfxSpatial)
        toggle("ui.launch_settings.low_latency", "bolt", before.lowLatency, after.lowLatency)
        toggle("ui.launch_settings.emulate_modes", "rectangle.on.rectangle", before.emulateModes, after.emulateModes)
        toggle("ui.launch_settings.game_mode", "gamecontroller", before.gameMode, after.gameMode)
        return rows
    }
}

struct LaunchProfileSheet: View {
    let prompt: LaunchProfilePrompt
    let gameName: String
    @Environment(\.dismiss) private var dismiss
    @State private var saving = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            SheetHeader(title: L10n.string("ui.launch_settings.recommendation"), subtitle: gameName,
                        symbol: "slider.horizontal.3", colors: TileColors.violet)
            if let community = prompt.recommendation.community {
                HStack(spacing: 6) {
                    Label(L10n.string("ui.launch_settings.community_profile"), systemImage: "person.2.fill")
                        .foregroundStyle(ObeliskStyle.accent)
                    Spacer()
                    Image(systemName: "star.fill").foregroundStyle(.orange)
                    Text(verbatim: community.rating.formatted(.number.locale(L10n.locale).precision(.fractionLength(1))) + "/5")
                    Text(verbatim: "·").foregroundStyle(.secondary)
                    Text(L10n.string(community.count == 1 ? "ui.launch_settings.one_review" : "ui.launch_settings.reviews",
                                     community.count))
                        .foregroundStyle(.secondary)
                }
                .font(.callout.weight(.semibold))
                .accessibilityElement(children: .combine)
            }
            ViewThatFits(in: .vertical) {
                comparison
                ScrollView { comparison }.frame(height: 300)
            }
            .frame(maxHeight: 320)
            .fixedSize(horizontal: false, vertical: true)
            if let error {
                SheetNotice(kind: .failure, text: error)
            } else {
                Text(L10n.string("ui.rating.profile_detail"))
                    .font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 10) {
                Spacer()
                GlassCapsuleButton(title: L10n.string("ui.common.cancel"), size: .large,
                                   identifier: "launch-profile-cancel") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                AccentCapsuleButton(title: L10n.string("ui.rating.apply_profile"), systemImage: "checkmark",
                                    size: .large, isBusy: saving, identifier: "launch-apply-recommendation") {
                    apply()
                }
            }
            .disabled(saving)
        }
        .padding(24)
        .frame(width: 580)
        .tint(ObeliskStyle.accent)
        .interactiveDismissDisabled(saving)
        .accessibilityIdentifier("launch-profile-sheet")
    }

    private func apply() {
        guard !saving else { return }
        saving = true
        Task {
            defer { saving = false }
            do {
                if try await prompt.apply() {
                    dismiss()
                } else {
                    error = L10n.string("ui.rating.profile_unavailable")
                }
            } catch { self.error = error.localizedDescription }
        }
    }

    private var comparison: some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        return VStack(spacing: 0) {
            HStack(spacing: 0) {
                Text(L10n.string("ui.launch_settings.setting"))
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(L10n.string("ui.launch_settings.current_profile")).frame(width: 134)
                Color.clear.frame(width: 28, height: 1)
                Text(L10n.string("ui.launch_settings.proposed_profile")).frame(width: 158)
            }
            .font(.system(size: 12, weight: .semibold))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .background(.primary.opacity(0.035))
            ForEach(prompt.recommendation.rows) { row in
                Divider()
                HStack(spacing: 0) {
                    HStack(spacing: 9) {
                        Image(systemName: row.symbol).frame(width: 18).foregroundStyle(.secondary)
                            .accessibilityHidden(true)
                        Text(L10n.string(row.id)).fontWeight(.medium)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Text(row.before).foregroundStyle(.secondary).frame(width: 134)
                    Image(systemName: row.changed ? "arrow.right" : "equal")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(row.changed ? ObeliskStyle.accent : Color.secondary)
                        .frame(width: 28)
                    Text(row.after)
                        .fontWeight(row.changed ? .semibold : .regular)
                        .foregroundStyle(row.changed ? Color.primary : Color.secondary)
                        .frame(width: 158)
                }
                .font(.system(size: 13))
                .padding(.horizontal, 16)
                .padding(.vertical, 14)
                .accessibilityElement(children: .combine)
                .accessibilityLabel(L10n.string(row.id))
                .accessibilityValue(Text(verbatim: L10n.string("ui.launch_settings.current_profile") + " " + row.before
                    + ", " + L10n.string("ui.launch_settings.proposed_profile") + " " + row.after))
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .background(alignment: .trailing) { ObeliskStyle.accent.opacity(0.09).frame(width: 174) }
        .background(.primary.opacity(0.035))
        .clipShape(shape)
        .overlay { shape.strokeBorder(.primary.opacity(0.1), lineWidth: 0.75) }
    }
}

/// The launch settings of one installed Windows game, as its sheet shows
/// them: read from Rust, and kept there at each change, one change at a time
/// and each over the ones before it.
@MainActor @Observable
final class LaunchSettingsModel: Identifiable {
    private(set) var settings: LaunchSettings?
    private(set) var isLoading = true
    private(set) var error: String?
    /// The choices as the player last made them, which Rust may not have kept yet.
    private var chosen = LaunchChoices()
    /// The choices still to keep. Only the latest wait: a change made while
    /// Rust keeps an earlier one replaces those waiting.
    private var waiting: LaunchChoices?
    private var isKeeping = false
    /// The arguments as the player types them, until the field is done.
    private var typedArguments: String?
    /// The variables and the DLL overrides as the player types them, one per
    /// line, until their field is done.
    private var typedVariables: String?
    private var typedOverrides: String?
    /// The variables and the DLL overrides the player last asked for, which
    /// Rust refuses when Obelisk sets them itself.
    private var askedVariables: [String: String] = [:]
    private var askedOverrides: [String: String] = [:]
    /// The lines of each field that were no entry at all.
    private var malformedVariables: [String] = []
    private var malformedOverrides: [String] = []
    /// Where the player holds the render resolution's thumb, until they let go.
    private var heldRenderPercent: UInt32?
    private(set) var holdsRenderPercent = false
    @ObservationIgnored private let load: () async throws -> LaunchSettings?
    @ObservationIgnored private let save: (LaunchChoices) async throws -> LaunchSettings?

    init(load: @escaping () async throws -> LaunchSettings?,
         save: @escaping (LaunchChoices) async throws -> LaunchSettings?) {
        self.load = load
        self.save = save
    }

    func appear() async {
        isLoading = true
        do {
            settings = try await load()
            if !isKeeping, let settings { chosen = settings.choices }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
        isLoading = false
    }

    /// Changes one of the player's choices and keeps them: Rust drops those
    /// the game already has by default. A change made before Rust kept the
    /// last one adds to it.
    func choose(_ change: (inout LaunchChoices) -> Void) {
        guard settings != nil else { return }
        let before = chosen
        change(&chosen)
        if chosen != before { keep() }
    }

    /// Forgets every choice: the game runs as Obelisk knows it best.
    func reset() {
        chosen = LaunchChoices()
        typedVariables = nil
        typedOverrides = nil
        askedVariables = [:]
        askedOverrides = [:]
        malformedVariables = []
        malformedOverrides = []
        keep()
    }

    /// The game's launch arguments as the field shows them: what the player
    /// types, else the ones last chosen.
    var arguments: String {
        get { typedArguments ?? chosen.arguments ?? "" }
        set { typedArguments = newValue }
    }

    /// Keeps what the player typed as the game's launch arguments, when it
    /// changed, once the field is done. Spaces alone are no arguments.
    func keepArguments() {
        guard let typed = typedArguments else { return }
        typedArguments = nil
        let arguments = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        choose { $0.arguments = arguments.isEmpty ? nil : arguments }
    }

    /// The game's environment variables as their field shows them, one
    /// `NAME=value` per line: what the player types, else the ones last chosen.
    var variables: String {
        get { typedVariables ?? Self.lines(chosen.variables) }
        set { typedVariables = newValue }
    }

    /// The game's DLL overrides as their field shows them, one `name=mode` per
    /// line: what the player types, else the ones last chosen.
    var dllOverrides: String {
        get { typedOverrides ?? Self.lines(chosen.dllOverrides) }
        set { typedOverrides = newValue }
    }

    /// Keeps what the player typed as the game's variables and DLL
    /// overrides, once their field is done.
    func keepEntries() {
        if let typed = typedVariables {
            typedVariables = nil
            (askedVariables, malformedVariables) = Self.entries(typed)
            choose { $0.variables = askedVariables }
        }
        if let typed = typedOverrides {
            typedOverrides = nil
            (askedOverrides, malformedOverrides) = Self.entries(typed)
            choose { $0.dllOverrides = askedOverrides }
        }
    }

    /// The variables and DLL overrides the player asked for that the game
    /// does not get: those Obelisk sets itself, and malformed ones.
    var refusedEntries: [String] {
        guard let settings, !isKeeping, error == nil else { return [] }
        let variables = askedVariables.filter { settings.variables[$0.key] != $0.value }.keys
        // Rust keeps a DLL by the name a profile gives it.
        let overrides = askedOverrides.filter { settings.dllOverrides[Self.dllName($0.key)] != $0.value }.keys
        return variables.sorted() + malformedVariables + overrides.sorted() + malformedOverrides
    }

    /// `text`'s lines as names and values, each split at its first `=`, and
    /// the lines that are no entry: without `=`, or without a name.
    nonisolated static func entries(_ text: String) -> (entries: [String: String], malformed: [String]) {
        var entries: [String: String] = [:]
        var malformed: [String] = []
        for line in text.split(whereSeparator: \.isNewline) {
            let line = line.trimmingCharacters(in: .whitespaces)
            guard !line.isEmpty else { continue }
            let parts = line.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
            let name = parts[0].trimmingCharacters(in: .whitespaces)
            guard parts.count == 2, !name.isEmpty else {
                malformed.append(line)
                continue
            }
            entries[name] = parts[1].trimmingCharacters(in: .whitespaces)
        }
        return (entries, malformed)
    }

    /// The name Rust keeps a DLL by: in lower case, without `.dll`.
    nonisolated static func dllName(_ name: String) -> String {
        let lowered = name.lowercased()
        return lowered.hasSuffix(".dll") ? String(lowered.dropLast(4)) : lowered
    }

    /// `entries` one per line, by name.
    nonisolated static func lines(_ entries: [String: String]) -> String {
        entries.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: "\n")
    }

    /// The render resolution as the slider shows it: where the thumb is held,
    /// else the share last chosen, before Rust kept it too.
    var renderPercent: UInt32? {
        if let heldRenderPercent { return heldRenderPercent }
        if isKeeping, let percent = chosen.renderPercent { return percent }
        return settings?.renderPercent
    }

    /// The player took the render resolution's thumb.
    func holdRenderPercent() {
        holdsRenderPercent = true
    }

    /// Moves the render resolution to `percent`, snapped to the stops. A held
    /// thumb only shows it; a keyboard or VoiceOver step keeps it at once.
    func moveRenderPercent(to percent: UInt32) {
        let snapped = RenderPercent.snapped(percent)
        if holdsRenderPercent {
            heldRenderPercent = snapped
        } else {
            choose { $0.renderPercent = snapped }
        }
    }

    /// The player let the thumb go: the share it was held at is kept.
    func letGoOfRenderPercent() {
        holdsRenderPercent = false
        guard let held = heldRenderPercent else { return }
        heldRenderPercent = nil
        choose { $0.renderPercent = held }
    }

    /// Keeps the choices in Rust, one save at a time, so that an earlier save
    /// never comes back over a later one.
    private func keep() {
        waiting = chosen
        guard !isKeeping else { return }
        isKeeping = true
        Task {
            while let choices = waiting {
                waiting = nil
                do {
                    if let saved = try await save(choices) { settings = saved }
                    error = nil
                } catch {
                    self.error = error.localizedDescription
                    // The fields keep what Rust could not keep, to try again.
                    if waiting == nil, typedArguments == nil, choices.arguments != settings?.choices.arguments {
                        typedArguments = choices.arguments ?? ""
                    }
                    if waiting == nil, typedVariables == nil, choices.variables != settings?.choices.variables {
                        typedVariables = Self.lines(choices.variables)
                    }
                    if waiting == nil, typedOverrides == nil, choices.dllOverrides != settings?.choices.dllOverrides {
                        typedOverrides = Self.lines(choices.dllOverrides)
                    }
                }
                // Nothing newer waits: the choices are the ones Rust has.
                if waiting == nil, let settings { chosen = settings.choices }
            }
            isKeeping = false
        }
    }

    var isCustomized: Bool { settings.map { $0.choices != LaunchChoices() } ?? false }

    /// What the chosen engine offers.
    var engineOffer: LaunchEngineOffer? {
        settings.flatMap { settings in settings.engines.first { $0.engine == settings.engine } }
    }

    /// What the chosen backend offers on the chosen engine; nothing in
    /// compatibility mode, where Wine's own Direct3D renders.
    var graphicsOffer: LaunchGraphicsOffer? {
        guard let settings, !settings.compatibility else { return nil }
        return engineOffer?.graphics.first { $0.graphics == settings.graphics }
    }

    /// Picks what renders the game: a backend, which ends compatibility
    /// mode, or compatibility mode, which keeps the backend for later.
    func choose(_ renderer: GraphicsRenderer) {
        choose { choices in
            switch renderer {
            case .backend(let graphics):
                choices.graphics = graphics
                choices.compatibility = false
            case .compatibility:
                choices.compatibility = true
            }
        }
    }
}

/// The sheet behind a Windows game's Launch Settings: the arguments added to
/// its command line, its engine, then the CPU translator that engine has,
/// then the graphics backend and its options, each as the chosen engine
/// allows, the render resolution where the engine offers one, Metal's
/// Performance HUD, every one said in a sentence, and, behind Advanced, the
/// environment variables and DLL overrides its Wine gets.
struct LaunchSettingsSheet: View {
    @Bindable var model: LaunchSettingsModel
    let gameName: String
    @FocusState private var editsArguments: Bool
    @FocusState private var editsVariables: Bool
    @FocusState private var editsOverrides: Bool
    @State private var showsAdvanced = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SheetHeader(title: L10n.string("ui.launch_settings.title"), subtitle: gameName,
                        symbol: "slider.horizontal.3", colors: TileColors.violet, close: { dismiss() },
                        closeIdentifier: "launch-settings-close")
                .padding(.horizontal, 24)
                .padding(.top, 24)
                .padding(.bottom, 18)
            content
        }
        .frame(width: 560, height: 680)
        .tint(ObeliskStyle.accent)
        .task { await model.appear() }
        .onChange(of: editsArguments) { _, editing in
            if !editing { model.keepArguments() }
        }
        .onChange(of: editsVariables) { _, editing in
            if !editing { model.keepEntries() }
        }
        .onChange(of: editsOverrides) { _, editing in
            if !editing { model.keepEntries() }
        }
        .onDisappear {
            model.keepArguments()
            model.keepEntries()
        }
        .accessibilityIdentifier("launch-settings-sheet")
    }

    @ViewBuilder
    private var content: some View {
        if model.isLoading {
            ProgressView(L10n.string("ui.launch_settings.loading"))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let settings = model.settings {
            form(settings)
        } else if let error = model.error {
            SheetFailure(message: error)
        }
    }

    private func form(_ settings: LaunchSettings) -> some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    ObeliskCard { argumentsRow }
                    ObeliskCard {
                        engineRow(settings)
                        if model.engineOffer?.gameMode == true {
                            ObeliskCardDivider()
                            gameModeRow(settings)
                        }
                    }
                    if settings.engine != .arm64 {
                        ObeliskCard { scrollPercentRow(settings) }
                    }
                    SheetSection(title: L10n.string("ui.launch_settings.cpu")) {
                        ObeliskCard { translatorRow }
                    }
                    SheetSection(title: L10n.string("ui.launch_settings.graphics")) {
                        ObeliskCard {
                            graphicsRow(settings)
                            if model.graphicsOffer?.options.contains(.rayTracing) == true {
                                ObeliskCardDivider()
                                rayTracingRow(settings)
                            }
                            if model.graphicsOffer?.options.contains(.dlssOnMetalFx) == true {
                                ObeliskCardDivider()
                                dlssOnMetalfxRow(settings)
                            }
                            if model.graphicsOffer?.options.contains(.metalFxSpatial) == true {
                                ObeliskCardDivider()
                                metalfxSpatialRow(settings)
                            }
                            if model.graphicsOffer?.options.contains(.lowLatency) == true {
                                ObeliskCardDivider()
                                lowLatencyRow(settings)
                            }
                            if let lowest = model.engineOffer?.lowestRenderPercent {
                                ObeliskCardDivider()
                                renderPercentRow(settings, lowest: lowest)
                            }
                            if model.engineOffer?.emulateModes == true {
                                ObeliskCardDivider()
                                emulateModesRow(settings)
                            }
                            if model.graphicsOffer?.options.contains(.frameCap) == true {
                                ObeliskCardDivider()
                                frameCapRow(settings)
                            }
                            ObeliskCardDivider()
                            performanceHudRow(settings)
                        }
                    }
                    advanced(settings)
                }
                .padding(.horizontal, 24)
                .padding(.bottom, 22)
            }
            .scrollBounceBehavior(.basedOnSize)
            Divider()
            footer
        }
    }

    /// A row whose switch turns one of the player's choices on or off.
    private func toggleRow(title: String, detail: String, symbol: String, colors: [Color],
                           identifier: String, isOn: Bool,
                           choose: @escaping (inout LaunchChoices, Bool) -> Void) -> some View {
        ObeliskRow(title: title) {
            SymbolTile(name: symbol, colors: colors)
        } detail: {
            Text(detail)
        } accessory: {
            Toggle(title, isOn: Binding(get: { isOn }, set: { on in model.choose { choose(&$0, on) } }))
                .toggleStyle(.switch)
                .labelsHidden()
                .pointerCursor()
                .accessibilityIdentifier(identifier)
        }
    }

    /// A row whose control spans the card, under it.
    private func wideRow<Icon: View, Detail: View, Control: View>(
        title: String,
        @ViewBuilder icon: () -> Icon,
        @ViewBuilder detail: () -> Detail,
        @ViewBuilder control: () -> Control
    ) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ObeliskRow(title: title, icon: icon, detail: detail) { EmptyView() }
            control()
                .padding(.leading, 64)
                .padding(.trailing, 18)
                .padding(.bottom, 16)
        }
    }

    /// A whole command line.
    private var argumentsRow: some View {
        wideRow(title: L10n.string("ui.launch_settings.arguments")) {
            SymbolTile(name: "terminal.fill", colors: TileColors.graphite)
        } detail: {
            Text(L10n.string("ui.launch_settings.arguments_detail"))
        } control: {
            TextField(L10n.string("ui.launch_settings.arguments"), text: $model.arguments,
                      prompt: Text(L10n.string("ui.launch_settings.arguments_placeholder")))
                .textFieldStyle(.plain)
                .font(.system(size: 13, design: .monospaced))
                .labelsHidden()
                .focused($editsArguments)
                .onSubmit { model.keepArguments() }
                .padding(.horizontal, 12)
                .frame(height: 36)
                .modifier(SignInWell(isFocused: editsArguments))
                .accessibilityIdentifier("launch-settings-arguments")
        }
    }

    /// The environment variables and DLL overrides, folded away unless the
    /// player set some.
    private func advanced(_ settings: LaunchSettings) -> some View {
        DisclosureGroup(isExpanded: $showsAdvanced) {
            VStack(alignment: .leading, spacing: 12) {
                ObeliskCard {
                    entriesRow(title: L10n.string("ui.launch_settings.variables"),
                               detail: L10n.string("ui.launch_settings.variables_detail"),
                               symbol: "list.bullet.rectangle", text: $model.variables,
                               placeholder: "DXMT_LOG_LEVEL=info", focus: $editsVariables,
                               identifier: "launch-settings-variables")
                    ObeliskCardDivider()
                    entriesRow(title: L10n.string("ui.launch_settings.dll_overrides"),
                               detail: L10n.string("ui.launch_settings.dll_overrides_detail"),
                               symbol: "shippingbox.fill", text: $model.dllOverrides,
                               placeholder: "d3dcompiler_47=n,b", focus: $editsOverrides,
                               identifier: "launch-settings-dll-overrides")
                }
                let refused = model.refusedEntries
                if !refused.isEmpty {
                    SheetNotice(kind: .warning, text: L10n.string("ui.launch_settings.refused",
                                                                  refused.formatted(.list(type: .and))))
                }
            }
            .padding(.top, 10)
        } label: {
            Text(L10n.string("ui.launch_settings.advanced"))
                .font(.system(size: 15, weight: .bold))
                .accessibilityAddTraits(.isHeader)
        }
        .onAppear {
            showsAdvanced = !settings.choices.variables.isEmpty || !settings.choices.dllOverrides.isEmpty
        }
        .accessibilityIdentifier("launch-settings-advanced")
    }

    /// Names and values, one per line.
    private func entriesRow(title: String, detail: String, symbol: String, text: Binding<String>,
                            placeholder: String, focus: FocusState<Bool>.Binding,
                            identifier: String) -> some View {
        wideRow(title: title) {
            SymbolTile(name: symbol, colors: TileColors.graphite)
        } detail: {
            Text(detail)
        } control: {
            TextEditor(text: text)
                .font(.system(size: 13, design: .monospaced))
                .scrollContentBackground(.hidden)
                .autocorrectionDisabled()
                .focused(focus)
                .overlay(alignment: .topLeading) {
                    if text.wrappedValue.isEmpty {
                        Text(placeholder)
                            .font(.system(size: 13, design: .monospaced))
                            .foregroundStyle(.tertiary)
                            .padding(.leading, 5)
                            .allowsHitTesting(false)
                    }
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 8)
                .frame(height: 76)
                .modifier(SignInWell(isFocused: focus.wrappedValue))
                .accessibilityLabel(title)
                .accessibilityIdentifier(identifier)
        }
    }

    private func engineRow(_ settings: LaunchSettings) -> some View {
        ObeliskRow(title: L10n.string("ui.launch_settings.engine")) {
            SymbolTile(name: "gearshape.2.fill", colors: TileColors.violet)
        } detail: {
            Text(Self.detail(of: settings.engine))
        } accessory: {
            GlassMenuPicker(title: L10n.string("ui.launch_settings.engine"),
                            value: marked(Self.name(of: settings.engine),
                                          isDefault: settings.engine == settings.defaultEngine),
                            selection: Binding(get: { settings.engine },
                                               set: { engine in model.choose { $0.engine = engine } }),
                            identifier: "launch-settings-engine") {
                ForEach(settings.engines, id: \.engine) { offer in
                    Text(marked(Self.name(of: offer.engine), isDefault: offer.engine == settings.defaultEngine))
                        .tag(offer.engine)
                }
            }
        }
    }

    private func gameModeRow(_ settings: LaunchSettings) -> some View {
        toggleRow(title: L10n.string("ui.launch_settings.game_mode"),
                  detail: L10n.string("ui.launch_settings.game_mode_detail"),
                  symbol: "gamecontroller.fill", colors: TileColors.green,
                  identifier: "launch-settings-game-mode", isOn: settings.gameMode) { $0.gameMode = $1 }
    }

    @ViewBuilder
    private var translatorRow: some View {
        if let offer = model.engineOffer {
            ObeliskRow(title: L10n.string("ui.launch_settings.translator")) {
                SymbolTile(name: "cpu", colors: TileColors.blue)
            } accessory: {
                Text(Self.name(of: offer.translator))
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder
    private func graphicsRow(_ settings: LaunchSettings) -> some View {
        if let engine = model.engineOffer {
            let renderer = GraphicsRenderer(settings)
            ObeliskRow(title: L10n.string("ui.launch_settings.backend")) {
                SymbolTile(name: "square.3.layers.3d", colors: TileColors.green)
            } detail: {
                Text(Self.detail(of: renderer))
            } accessory: {
                GlassMenuPicker(title: L10n.string("ui.launch_settings.backend"),
                                value: marked(Self.name(of: renderer),
                                              isDefault: renderer == .backend(engine.defaultGraphics)),
                                selection: Binding(get: { renderer }, set: { model.choose($0) }),
                                identifier: "launch-settings-graphics") {
                    ForEach(engine.graphics, id: \.graphics) { offer in
                        Text(marked(Self.name(of: offer.graphics), isDefault: offer.graphics == engine.defaultGraphics))
                            .tag(GraphicsRenderer.backend(offer.graphics))
                    }
                    if engine.compatibility {
                        Text(Self.name(of: GraphicsRenderer.compatibility))
                            .tag(GraphicsRenderer.compatibility)
                    }
                }
            }
        }
    }

    private func rayTracingRow(_ settings: LaunchSettings) -> some View {
        toggleRow(title: L10n.string("ui.launch_settings.ray_tracing"),
                  detail: L10n.string("ui.launch_settings.ray_tracing_detail"),
                  symbol: "sparkles", colors: TileColors.gold,
                  identifier: "launch-settings-ray-tracing", isOn: settings.rayTracing) { $0.rayTracing = $1 }
    }

    private func dlssOnMetalfxRow(_ settings: LaunchSettings) -> some View {
        toggleRow(title: L10n.string("ui.launch_settings.dlss_on_metalfx"),
                  detail: L10n.string(settings.dlssOnMetalfxStopped && !settings.dlssOnMetalfx
                      ? "ui.launch_settings.dlss_on_metalfx_stopped" : "ui.launch_settings.dlss_on_metalfx_detail"),
                  symbol: "wand.and.stars", colors: TileColors.blue,
                  identifier: "launch-settings-dlss-on-metalfx", isOn: settings.dlssOnMetalfx) { $0.dlssOnMetalfx = $1 }
    }

    private func metalfxSpatialRow(_ settings: LaunchSettings) -> some View {
        toggleRow(title: L10n.string("ui.launch_settings.metalfx_spatial"),
                  detail: L10n.string("ui.launch_settings.metalfx_spatial_detail"),
                  symbol: "arrow.up.left.and.arrow.down.right", colors: TileColors.blue,
                  identifier: "launch-settings-metalfx-spatial", isOn: settings.metalfxSpatial) { $0.metalfxSpatial = $1 }
    }

    private func scrollPercentRow(_ settings: LaunchSettings) -> some View {
        ObeliskRow(title: L10n.string("ui.launch_settings.scroll_percent")) {
            SymbolTile(name: "computermouse", colors: TileColors.grey)
        } detail: {
            Text(L10n.string("ui.launch_settings.scroll_percent_detail"))
        } accessory: {
            GlassMenuPicker(title: L10n.string("ui.launch_settings.scroll_percent"),
                            value: ScrollPercent.name(of: settings.scrollPercent),
                            selection: Binding(get: { settings.scrollPercent },
                                               set: { percent in model.choose { $0.scrollPercent = percent } }),
                            identifier: "launch-settings-scroll-percent") {
                ForEach(ScrollPercent.steps, id: \.self) { percent in
                    Text(ScrollPercent.name(of: percent)).tag(percent)
                }
            }
        }
    }

    private func emulateModesRow(_ settings: LaunchSettings) -> some View {
        toggleRow(title: L10n.string("ui.launch_settings.emulate_modes"),
                  detail: L10n.string("ui.launch_settings.emulate_modes_detail"),
                  symbol: "rectangle.on.rectangle", colors: TileColors.violet,
                  identifier: "launch-settings-emulate-modes", isOn: settings.emulateModes) { $0.emulateModes = $1 }
    }

    private func lowLatencyRow(_ settings: LaunchSettings) -> some View {
        toggleRow(title: L10n.string("ui.launch_settings.low_latency"),
                  detail: L10n.string("ui.launch_settings.low_latency_detail"),
                  symbol: "hand.tap", colors: TileColors.green,
                  identifier: "launch-settings-low-latency", isOn: settings.lowLatency) { $0.lowLatency = $1 }
    }

    private func renderPercentRow(_ settings: LaunchSettings, lowest: UInt32) -> some View {
        wideRow(title: L10n.string("ui.launch_settings.render_percent")) {
            SymbolTile(name: "display", colors: TileColors.blue)
        } detail: {
            Text(L10n.string("ui.launch_settings.render_percent_detail"))
        } control: {
            RenderPercentSlider(model: model, percent: model.renderPercent ?? settings.renderPercent, lowest: lowest)
        }
    }

    private func frameCapRow(_ settings: LaunchSettings) -> some View {
        ObeliskRow(title: L10n.string("ui.launch_settings.frame_cap")) {
            SymbolTile(name: "speedometer", colors: TileColors.gold)
        } detail: {
            Text(Self.frameCapDetail(settings))
        } accessory: {
            GlassMenuPicker(title: L10n.string("ui.launch_settings.frame_cap"),
                            value: FrameCap.name(of: settings.choices.frameCap),
                            selection: Binding(get: { settings.choices.frameCap },
                                               set: { cap in model.choose { $0.frameCap = cap } }),
                            identifier: "launch-settings-frame-cap") {
                ForEach(FrameCap.choices, id: \.self) { cap in
                    Text(FrameCap.name(of: cap)).tag(cap)
                }
            }
        }
    }

    /// What the limit is for, and the rate it comes to on the main display,
    /// where a game starts, when that is not the one picked: 60 is 50 at 100 Hz.
    private static func frameCapDetail(_ settings: LaunchSettings) -> String {
        guard let fitted = settings.frameCap, fitted != settings.choices.frameCap else {
            return L10n.string("ui.launch_settings.frame_cap_detail")
        }
        return L10n.string("ui.launch_settings.frame_cap_detail_fitted", Int(fitted))
    }

    private func performanceHudRow(_ settings: LaunchSettings) -> some View {
        toggleRow(title: L10n.string("ui.launch_settings.performance_hud"),
                  detail: L10n.string("ui.launch_settings.performance_hud_detail"),
                  symbol: "gauge.with.needle.fill", colors: TileColors.violet,
                  identifier: "launch-settings-performance-hud", isOn: settings.performanceHud) { $0.performanceHud = $1 }
    }

    /// When the choices apply, how to forget them, and why the last could not
    /// be kept.
    private var footer: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let error = model.error {
                SheetNotice(kind: .warning, text: error)
            }
            HStack(spacing: 12) {
                Text(L10n.string("ui.launch_settings.next_launch"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                GlassCapsuleButton(title: L10n.string("ui.launch_settings.reset"), systemImage: "arrow.counterclockwise",
                                   identifier: "launch-settings-reset", action: model.reset)
                    .disabled(!model.isCustomized)
            }
        }
        .padding(.horizontal, 24)
        .padding(.vertical, 16)
    }

    private func marked(_ name: String, isDefault: Bool) -> String {
        isDefault ? L10n.string("ui.launch_settings.default", name) : name
    }

    static func name(of engine: LaunchEngine) -> String {
        switch engine {
        case .rosetta: L10n.string("ui.launch_settings.engine.rosetta")
        case .linux: L10n.string("ui.launch_settings.engine.linux")
        case .arm64: L10n.string("ui.launch_settings.engine.arm64")
        }
    }

    static func detail(of engine: LaunchEngine) -> String {
        switch engine {
        case .rosetta: L10n.string("ui.launch_settings.engine.rosetta_detail")
        case .linux: L10n.string("ui.launch_settings.engine.linux_detail")
        case .arm64: L10n.string("ui.launch_settings.engine.arm64_detail")
        }
    }

    static func name(of translator: LaunchTranslator) -> String {
        switch translator {
        case .rosetta: L10n.string("ui.launch_settings.translator.rosetta")
        case .fex: L10n.string("ui.launch_settings.translator.fex")
        }
    }

    static func name(of graphics: LaunchGraphics) -> String {
        switch graphics {
        case .d3dMetal: L10n.string("ui.launch_settings.graphics.d3dmetal")
        case .dxmt: L10n.string("ui.launch_settings.graphics.dxmt")
        }
    }

    static func detail(of graphics: LaunchGraphics) -> String {
        switch graphics {
        case .d3dMetal: L10n.string("ui.launch_settings.graphics.d3dmetal_detail")
        case .dxmt: L10n.string("ui.launch_settings.graphics.dxmt_detail")
        }
    }

    static func name(of renderer: GraphicsRenderer) -> String {
        switch renderer {
        case .backend(let graphics): name(of: graphics)
        case .compatibility: L10n.string("ui.launch_settings.graphics.compatibility")
        }
    }

    static func detail(of renderer: GraphicsRenderer) -> String {
        switch renderer {
        case .backend(let graphics): detail(of: graphics)
        case .compatibility: L10n.string("ui.launch_settings.graphics.compatibility_detail")
        }
    }
}

/// The frame caps the player picks from, in frames a second: none, two
/// fixed ones and the screen's refresh rate. Rust holds the game to the
/// refresh rate over the fewest whole refreshes a frame that stay at or
/// below the one picked.
enum FrameCap {
    /// The screen's refresh rate, as Rust spells it.
    static let display: UInt32 = 0
    static let choices: [UInt32?] = [nil, 30, 60, display]

    static func name(of cap: UInt32?) -> String {
        switch cap {
        case nil: L10n.string("ui.launch_settings.frame_cap.off")
        case display: L10n.string("ui.launch_settings.frame_cap.display")
        case let cap?: L10n.string("ui.launch_settings.frame_cap.fps", Int(cap))
        }
    }
}

/// How far a mouse wheel's notch scrolls, in whole percent of Wine's own.
enum ScrollPercent {
    static let normal: UInt16 = 100
    static let steps: [UInt16] = [50, 75, normal, 150, 200, 300]

    static func name(of percent: UInt16) -> String {
        percent == normal ? L10n.string("ui.launch_settings.scroll_percent.normal")
            : DownloadFormatting.percent(Double(percent) / 100)
    }
}

/// The render resolution's shares, in whole percent of the screen's pixels.
enum RenderPercent {
    /// All of the pixels.
    static let native: UInt32 = 100
    /// The shares the slider snaps to: three round ones and Native.
    static let stops: [UInt32] = [25, 50, 75, native]

    /// `percent`, or the stop within two points of it.
    static func snapped(_ percent: UInt32) -> UInt32 {
        stops.first { abs($0.distance(to: percent)) <= 2 } ?? percent
    }

    static func name(of percent: UInt32) -> String {
        percent >= native ? L10n.string("ui.launch_settings.render_percent.native")
                          : DownloadFormatting.percent(Double(percent) / 100)
    }
}

/// A slider from the lowest share to Native, with the share beside it. Its
/// model snaps it to the stops and keeps the share when the thumb is let go,
/// or at once for a keyboard or VoiceOver step.
private struct RenderPercentSlider: View {
    let model: LaunchSettingsModel
    /// The share to show.
    let percent: UInt32
    let lowest: UInt32

    /// The stops, as the slider's own type has them.
    private static let ticks = RenderPercent.stops.map { Double($0) }

    var body: some View {
        let title = L10n.string("ui.launch_settings.render_percent")
        let value = RenderPercent.name(of: percent)
        let position = Binding<Double>(get: { Double(percent) }, set: { move(to: UInt32($0.rounded())) })
        let range = Double(lowest)...Double(RenderPercent.native)
        HStack(spacing: 12) {
            Slider(value: position,
                   in: range,
                   label: { Text(title) },
                   ticks: {
                       SliderTickContentForEach(Self.ticks, id: \.self) { stop in SliderTick(stop) }
                   },
                   onEditingChanged: { editing in
                       if editing { model.holdRenderPercent() } else { model.letGoOfRenderPercent() }
                   })
                .labelsHidden()
                .accessibilityLabel(title)
                .accessibilityValue(value)
                .accessibilityIdentifier("launch-settings-render-percent")
            Text(value)
                .font(.system(size: 13, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(.secondary)
                .frame(width: 56, alignment: .trailing)
                .accessibilityHidden(true)
        }
    }

    /// Moves the thumb, with a tap under the finger as a held thumb reaches a stop.
    private func move(to position: UInt32) {
        let before = model.renderPercent
        model.moveRenderPercent(to: position)
        if model.holdsRenderPercent, let now = model.renderPercent, now != before,
           RenderPercent.stops.contains(now) {
            NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .now)
        }
    }
}
