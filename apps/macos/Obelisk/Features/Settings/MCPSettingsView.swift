import AppKit
import SwiftUI

struct MCPSettingsView: View {
    let model: AppModel
    @State private var draft = MCPConfiguration()
    @State private var port = ""
    @State private var token = ""

    private var server: MCPPreferences { model.mcp }

    var body: some View {
        ObeliskCard {
            ObeliskRow(title: L10n.string("ui.settings.mcp.enable")) {
                SymbolTile(name: "network", colors: ObeliskStyle.installGradient)
            } detail: {
                HStack {
                    if server.applying { ProgressView().controlSize(.small) }
                    Text(server.keychainFailed ? L10n.string("ui.settings.mcp.failed") : server.status.title)
                    if server.status == .listening {
                        Text(server.configuration.endpoint).monospaced().textSelection(.enabled)
                    }
                }
            } accessory: {
                Toggle(L10n.string("ui.settings.mcp.enable"), isOn: Binding(get: { draft.enabled }, set: { enabled in
                    draft.enabled = enabled
                    apply()
                }))
                .toggleStyle(.switch)
                .labelsHidden()
            }
            ObeliskCardDivider()
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text(L10n.string("ui.settings.mcp.host"))
                    TextField(L10n.string("ui.settings.mcp.host"), text: $draft.host)
                    Text(L10n.string("ui.settings.mcp.port"))
                    TextField(L10n.string("ui.settings.mcp.port"), text: $port).frame(width: 82)
                }
                HStack {
                    Toggle(L10n.string("ui.settings.mcp.auth"), isOn: $draft.requireToken)
                    if draft.requireToken {
                        SecureField(L10n.string("ui.settings.mcp.token"), text: $token)
                        Button {
                            token = UUID().uuidString + UUID().uuidString
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(token, forType: .string)
                        } label: {
                            Label(L10n.string("ui.settings.mcp.generate"), systemImage: "key")
                        }
                    } else {
                        Text(L10n.string("ui.settings.mcp.warning")).font(.callout).foregroundStyle(.orange)
                    }
                    Spacer(minLength: 0)
                    Button(L10n.string("ui.settings.mcp.apply"), action: apply)
                }
            }
            .textFieldStyle(.roundedBorder)
            .padding(18)
        }
        .disabled(server.applying)
        .onChange(of: server.configuration, initial: true) { _, value in
            draft = value
            port = String(value.port)
        }
    }

    private func apply() {
        draft.host = draft.host.trimmingCharacters(in: .whitespacesAndNewlines)
        draft.port = Int(port) ?? 0
        let replacement = token.isEmpty || !draft.requireToken ? nil : token
        token = ""
        let next = draft
        Task { await server.apply(next, token: replacement, to: model) }
    }
}
