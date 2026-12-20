import SwiftUI

/// Asks the player to move their games to the folder they picked: how many
/// move and where, then what the disk can hold and run.
struct GamesFolderSheet: View {
    let proposal: GamesFolderProposal
    let cancel: () -> Void
    let confirm: () -> Void

    private var title: String {
        if proposal.chosen == nil { return L10n.string("ui.games_folder.title_mac") }
        return proposal.games > 0
            ? L10n.string("ui.games_folder.title_move", proposal.volume)
            : L10n.string("ui.games_folder.title_install", proposal.volume)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            SheetHeader(title: title, subtitle: proposal.path,
                        symbol: proposal.chosen == nil ? "laptopcomputer" : "externaldrive.fill",
                        colors: TileColors.blue)
            VStack(alignment: .leading, spacing: 8) {
                if proposal.games > 0 {
                    Text(L10n.string("ui.games_folder.moves", Int64(proposal.games)))
                    if proposal.copiedBytes > 0, let available = proposal.availableBytes {
                        Text(L10n.string("ui.games_folder.space", GameFormatting.bytes(proposal.copiedBytes),
                                         GameFormatting.bytes(available)))
                            .monospacedDigit()
                    }
                } else {
                    Text(L10n.string("ui.games_folder.installs", AppIdentity.name))
                }
                Text(L10n.string("ui.games_folder.stays", AppIdentity.name))
                    .foregroundStyle(.secondary)
            }
            .font(.system(size: 13))
            .fixedSize(horizontal: false, vertical: true)
            if proposal.isReadOnly {
                SheetNotice(kind: .failure, text: L10n.string("ui.games_folder.read_only", proposal.volume))
            } else if proposal.lacksSpace, let available = proposal.availableBytes {
                SheetNotice(kind: .failure, text: L10n.string("ui.games_folder.no_space", proposal.volume,
                                                              GameFormatting.bytes(proposal.copiedBytes),
                                                              GameFormatting.bytes(available)))
            }
            if let format = proposal.format, !proposal.isReadOnly {
                SheetNotice(kind: .warning, text: L10n.string("ui.games_folder.format", proposal.volume, format))
            }
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                GlassCapsuleButton(title: L10n.string("ui.common.cancel"), size: .large,
                                   identifier: "games-folder-cancel", action: cancel)
                    .keyboardShortcut(.cancelAction)
                AccentCapsuleButton(title: L10n.string(proposal.games > 0 ? "ui.games_folder.move"
                                                                           : "ui.games_folder.use"),
                                    size: .large, identifier: "games-folder-confirm", action: confirm)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!proposal.canChoose)
            }
        }
        .padding(24)
        .frame(width: 480)
        .tint(ObeliskStyle.accent)
        .accessibilityIdentifier("games-folder-sheet")
    }
}

/// Lets the player pick which local drive or library folder to install a game
/// into when multiple library folders or writable local drives are available.
struct InstallDestinationSheet: View {
    let gameName: String
    let gamesFolder: GamesFolderModel
    let cancel: () -> Void
    let confirm: (String) -> Void

    @State private var selectedPath: String = ""
    @State private var destinations: [InstallDestination] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            SheetHeader(
                title: L10n.string("ui.install_destination.title", gameName),
                subtitle: L10n.string("ui.install_destination.subtitle"),
                symbol: "externaldrive.fill",
                colors: TileColors.blue
            )

            ObeliskCard {
                ForEach(Array(destinations.enumerated()), id: \.element.id) { index, target in
                    if index > 0 { ObeliskCardDivider() }
                    destinationRow(target)
                }
            }

            if let selected = destinations.first(where: { $0.path == selectedPath }),
               let format = selected.formatWarning {
                SheetNotice(kind: .warning, text: L10n.string("ui.games_folder.format", selected.title, format))
            }

            HStack(spacing: 10) {
                GlassCapsuleButton(
                    title: L10n.string("ui.install_destination.add_folder"),
                    size: .large,
                    identifier: "install-destination-add-folder",
                    action: pickCustomFolder
                )
                Spacer(minLength: 0)
                GlassCapsuleButton(
                    title: L10n.string("ui.common.cancel"),
                    size: .large,
                    identifier: "install-destination-cancel",
                    action: cancel
                )
                .keyboardShortcut(.cancelAction)
                AccentCapsuleButton(
                    title: L10n.string("ui.install_destination.confirm"),
                    size: .large,
                    identifier: "install-destination-confirm"
                ) {
                    guard !selectedPath.isEmpty else { return }
                    confirm(selectedPath)
                }
                .keyboardShortcut(.defaultAction)
                .disabled(selectedPath.isEmpty)
            }
        }
        .padding(24)
        .frame(width: 520)
        .tint(ObeliskStyle.accent)
        .accessibilityIdentifier("install-destination-sheet")
        .onAppear { reloadDestinations(selecting: nil) }
    }

    private func destinationRow(_ target: InstallDestination) -> some View {
        let isSelected = target.path == selectedPath
        return Button {
            selectedPath = target.path
        } label: {
            HStack(alignment: .center, spacing: 12) {
                SymbolTile(
                    name: target.isInternal ? "laptopcomputer" : "externaldrive.fill",
                    colors: isSelected ? TileColors.blue : TileColors.grey
                )
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(target.title)
                            .font(.system(size: 13, weight: .semibold))
                        if target.isPrimary {
                            Text(L10n.string("ui.settings.libraries_default_badge"))
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(.primary.opacity(0.08), in: Capsule())
                        }
                    }
                    Text(shortPath(target.displayPath))
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    if !target.isConfiguredLibrary {
                        Text(L10n.string("ui.install_destination.new_library_note"))
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer(minLength: 8)
                if let available = target.availableBytes {
                    Text(L10n.string("ui.settings.libraries_free_space", GameFormatting.bytes(available)))
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                }
                Image(systemName: isSelected ? "checkmark.circle.fill" : "circle")
                    .font(.system(size: 16))
                    .foregroundStyle(isSelected ? ObeliskStyle.accent : .secondary.opacity(0.45))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            .contentShape(.rect)
            .background(isSelected ? ObeliskStyle.accent.opacity(0.08) : .clear)
        }
        .buttonStyle(.plain)
    }

    private func reloadDestinations(selecting preferred: String?) {
        gamesFolder.refreshLocalVolumes()
        destinations = gamesFolder.installDestinations
        if let preferred, destinations.contains(where: { $0.path == preferred }) {
            selectedPath = preferred
        } else if let primary = destinations.first(where: \.isPrimary) {
            selectedPath = primary.path
        } else {
            selectedPath = destinations.first?.path ?? ""
        }
    }

    private func pickCustomFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.directoryURL = URL(filePath: "/Volumes", directoryHint: .isDirectory)
        if panel.runModal() == .OK, let url = panel.url,
           let added = gamesFolder.addLibrary(url) {
            reloadDestinations(selecting: added)
        }
    }

    private func shortPath(_ path: String) -> String {
        let home = NSHomeDirectory()
        if path.hasPrefix(home + "/") {
            return "~" + path.dropFirst(home.count)
        }
        return path
    }
}
