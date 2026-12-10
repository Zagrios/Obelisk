import SwiftUI
import UniformTypeIdentifiers

/// Adds the file the player picked: what it is as Obelisk reads it, the name
/// it shows under, and, for a Windows program, whether it is the game itself
/// or the installer that installs it. A Windows Installer package is always
/// an installer.
struct AddProgramSheet: View {
    let fileName: String
    /// What Obelisk reads the file as; fails with a localization key.
    let read: () async throws -> AddedPick
    /// Adds it under the title, empty for the one it read, as the role says.
    let add: (_ title: String, _ role: AddedRole) async -> Void
    let close: () -> Void
    @State private var pick: AddedPick?
    @State private var failure: String?
    @State private var title = ""
    @State private var role = AddedRole.program
    @State private var isAdding = false
    @FocusState private var editsTitle: Bool

    /// What the player picks among: Mac applications, Windows programs and
    /// Windows Installer packages.
    static let programTypes: [UTType] = [.applicationBundle] + ["exe", "msi"].map { UTType(filenameExtension: $0) ?? .item }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            SheetHeader(title: L10n.string("ui.added.add_title"), subtitle: fileName,
                        symbol: "plus.app", colors: TileColors.blue, close: close,
                        closeIdentifier: "added-add-close")
            if let failure {
                SheetFailure(message: L10n.message(failure))
                    .frame(height: 160)
            } else if let pick {
                form(pick)
            } else {
                ProgressView()
                    .frame(maxWidth: .infinity, minHeight: 160)
            }
            HStack(spacing: 10) {
                Spacer(minLength: 0)
                GlassCapsuleButton(title: L10n.string("ui.common.cancel"), size: .large,
                                   identifier: "added-add-cancel", action: close)
                if pick != nil, failure == nil {
                    AccentCapsuleButton(title: L10n.string("ui.added.add"), systemImage: "plus", size: .large,
                                        isBusy: isAdding, identifier: "added-add-confirm", action: confirm)
                        .keyboardShortcut(.defaultAction)
                        .disabled(isAdding)
                }
            }
        }
        .padding(24)
        .frame(width: 480)
        .task { await readFile() }
    }

    private func form(_ pick: AddedPick) -> some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 6) {
                SheetFieldLabel(text: L10n.string("ui.added.name"))
                TextField(L10n.string("ui.added.name"), text: $title, prompt: Text(pick.title))
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    .labelsHidden()
                    .focused($editsTitle)
                    .padding(.horizontal, 12)
                    .frame(height: 36)
                    .modifier(SignInWell(isFocused: editsTitle))
                    .accessibilityIdentifier("added-add-name")
            }
            Label(pick.form.kind, systemImage: pick.form.symbol)
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
            switch pick.form {
            case .application:
                EmptyView()
            case .program:
                VStack(alignment: .leading, spacing: 8) {
                    Picker(L10n.string("ui.added.role"), selection: $role) {
                        Text(L10n.string("ui.added.role_program")).tag(AddedRole.program)
                        Text(L10n.string("ui.added.role_installer")).tag(AddedRole.installer)
                    }
                    .pickerStyle(.radioGroup)
                    .accessibilityIdentifier("added-add-role")
                    help(L10n.string(role == .installer ? "ui.added.role_installer_help" : "ui.added.role_program_help"))
                }
            case .package:
                help(L10n.string("ui.added.role_installer_help"))
            }
        }
    }

    private func help(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func readFile() async {
        do {
            let pick = try await read()
            role = pick.form.role
            self.pick = pick
        } catch let GameSessionError.Failure(reason) {
            failure = reason
        } catch {
            failure = "backend.added.notAProgram"
        }
    }

    private func confirm() {
        isAdding = true
        Task {
            await add(title, role)
            isAdding = false
            close()
        }
    }
}

extension AddedForm {
    /// What the file is, as the sheet names it.
    var kind: String {
        switch self {
        case .application: L10n.string("ui.added.kind_mac")
        case .program: L10n.string("ui.added.kind_windows")
        case .package: L10n.string("ui.added.kind_package")
        }
    }

    var symbol: String {
        switch self {
        case .application: "apple.logo"
        case .program: "pc"
        case .package: "shippingbox"
        }
    }

    /// The role it is added as, until the player picks another: an
    /// installer for a package or a program named as one.
    var role: AddedRole {
        switch self {
        case .application, .program(installer: false): .program
        case .program(installer: true), .package: .installer
        }
    }
}
