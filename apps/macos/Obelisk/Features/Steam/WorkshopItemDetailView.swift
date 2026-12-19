import SwiftUI

/// One Workshop item's details and local content state. Subscribing asks Steam
/// to confirm; downloading stages a new exact revision and never replaces a
/// ready version until its job succeeds.
struct WorkshopItemDetailView: View {
    @Bindable var workshop: WorkshopModel
    let appId: UInt32
    let gameName: String
    let fileId: UInt64
    let fallback: WorkshopItemRecord?
    @Environment(\.dismiss) private var dismiss

    private var item: WorkshopItemRecord? {
        workshop.detail(appId: appId, fileId: fileId) ?? fallback
    }

    private var currentContent: WorkshopContentState {
        workshop.contentState(appId: appId, fileId: fileId)
    }

    private var busy: Bool {
        workshop.isBusy(appId: appId, fileId: fileId)
    }

    private var title: String {
        guard let item else { return String(fileId) }
        return item.title.isEmpty ? String(fileId) : item.title
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SheetHeader(title: title, subtitle: gameName, symbol: "puzzlepiece.extension.fill",
                        colors: TileColors.blue, close: { dismiss() },
                        closeIdentifier: "workshop-detail-close")
                .padding(.horizontal, 24)
                .padding(.top, 24)
                .padding(.bottom, 16)
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    detailContent
                }
                .padding(.horizontal, 24)
                .padding(.bottom, 24)
            }
        }
        .frame(width: 620, height: 640)
        .tint(ObeliskStyle.accent)
        .task(id: fileId) {
            workshop.prepare(appId: appId)
            await workshop.loadItem(appId: appId, fileId: fileId)
        }
    }

    @ViewBuilder private var detailContent: some View {
        let state = currentContent
        if let item {
            WorkshopPreview(url: item.previewUrl, maxPixelSize: 900)
                .aspectRatio(16.0 / 9.0, contentMode: .fit)
                .frame(maxWidth: .infinity)
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            HStack(spacing: 10) {
                WorkshopStatusBadge(state: state)
                if item.size > 0 {
                    Text(GameFormatting.bytes(item.size))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                }
                if workshop.isLoadingDetail(appId: appId, fileId: fileId) {
                    ProgressView().controlSize(.mini)
                }
                Spacer(minLength: 0)
                StorefrontGlassButton(systemName: "arrow.clockwise", size: 12,
                                      label: L10n.string("ui.workshop.refresh"),
                                      help: L10n.string("ui.workshop.refresh_help"),
                                      identifier: "workshop-detail-refresh") {
                    Task { await workshop.loadItem(appId: appId, fileId: fileId) }
                }
            }
            actions(state: state)
            if let error = workshop.detailError(appId: appId, fileId: fileId) {
                SheetNotice(kind: .failure, text: error)
            }
            if let error = workshop.actionError(appId: appId, fileId: fileId) {
                SheetNotice(kind: .failure, text: error)
            }
            if let error = workshop.storageError(appId: appId) {
                SheetNotice(kind: .failure, text: error)
            }
            if let failure = state.failure {
                SheetNotice(kind: .failure, text: failure.message)
            }
            revisions(state: state, item: item)
            if !item.description.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    Text(L10n.string("ui.workshop.description"))
                        .font(.system(size: 15, weight: .bold))
                        .accessibilityAddTraits(.isHeader)
                    Text(item.description)
                        .font(.system(size: 13))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
                .modifier(GamePageCard(padding: 16))
            }
            Text(L10n.string("ui.workshop.disclaimer"))
                .font(.system(size: 11))
                .foregroundStyle(.tertiary)
                .fixedSize(horizontal: false, vertical: true)
        } else if workshop.isLoadingDetail(appId: appId, fileId: fileId) {
            ProgressView(L10n.string("ui.workshop.loading_detail"))
                .frame(maxWidth: .infinity, minHeight: 220)
        } else if let error = workshop.detailError(appId: appId, fileId: fileId) {
            SheetFailure(message: error) {
                GlassCapsuleButton(title: L10n.string("ui.common.retry"), systemImage: "arrow.clockwise",
                                   identifier: "workshop-detail-retry") {
                    Task { await workshop.loadItem(appId: appId, fileId: fileId) }
                }
            }
            .frame(minHeight: 220)
        } else {
            Text(L10n.string("ui.workshop.no_description"))
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private func actions(state: WorkshopContentState) -> some View {
        HStack(spacing: 10) {
            if state.subscribed {
                WorkshopContentActions(workshop: workshop, appId: appId, fileId: fileId,
                                       content: state, busy: busy, identifierPrefix: "workshop-detail")
                if state.isDownloading {
                    ProgressView().controlSize(.small)
                }
                GlassCapsuleButton(title: L10n.string("ui.workshop.unsubscribe"),
                                   systemImage: "minus.circle",
                                   identifier: "workshop-detail-unsubscribe-\(fileId)") {
                    Task { try? await workshop.unsubscribe(appId: appId, fileId: fileId) }
                }
                .disabled(busy)
            } else {
                GlassCapsuleButton(title: L10n.string("ui.workshop.subscribe"),
                                   systemImage: "plus.circle",
                                   identifier: "workshop-detail-subscribe-\(fileId)") {
                    Task { try? await workshop.subscribe(appId: appId, fileId: fileId) }
                }
                .disabled(busy)
            }
            if busy { ProgressView().controlSize(.small) }
            Spacer(minLength: 0)
        }
    }

    @ViewBuilder private func revisions(state: WorkshopContentState, item: WorkshopItemRecord) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            row(L10n.string("ui.workshop.status"), WorkshopModel.statusLabel(state))
            if let wanted = state.wantedRevision {
                row(L10n.string("ui.workshop.target_version"), wanted)
            } else if let wanted = Self.nonEmpty(item.revision) {
                row(L10n.string("ui.workshop.target_version"), wanted)
            }
            if let ready = state.readyRevision {
                row(L10n.string("ui.workshop.local_version"), ready)
            }
            if let failure = state.failure {
                row(L10n.string("ui.workshop.failed_revision"), failure.revision)
            }
        }
        .modifier(GamePageCard(padding: 16))
    }

    private func row(_ label: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(label)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
                .frame(width: 130, alignment: .leading)
            Text(value)
                .font(.system(size: 12, design: .monospaced))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }

    private static func nonEmpty(_ value: String) -> String? {
        value.isEmpty ? nil : value
    }
}
