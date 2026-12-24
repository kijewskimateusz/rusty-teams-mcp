import AppKit
import SwiftUI

enum Installation {
    #if NIGHTLY
    static let name = "Teams MCP Nightly"
    static let port: UInt16 = 40616
    static let clientKey = "teams-nightly"
    #else
    static let name = "Teams MCP"
    static let port: UInt16 = 40615
    static let clientKey = "teams"
    #endif
}

@MainActor
final class ClientSetup: ObservableObject {
    enum CopyItem { case path, json, url }
    enum TokenAction { case reveal, copy, regenerate }

    let command: String
    let argument = "stdio"
    @Published var isExpanded = false { didSet { reset() } }
    @Published var http: Bool { didSet { reset() } }
    @Published var portText: String { didSet { reset() } }
    @Published var confirming = false
    @Published private(set) var revealedToken: String?
    @Published private(set) var feedback = ""

    init(executable: URL, status: SessionStatus = .unavailable) {
        command = executable.path
        http = status.httpPort != nil
        portText = String(status.httpPort ?? Installation.port)
    }

    var port: UInt16? {
        guard portText.utf8.allSatisfy({ (48...57).contains($0) }),
              let port = UInt16(portText), port > 0 else { return nil }
        return port
    }

    var url: String? { port.map { "http://127.0.0.1:\($0)/mcp" } }

    func reset() {
        feedback = ""
        revealedToken = nil
        confirming = false
    }

    func sync(from previous: SessionStatus, to status: SessionStatus) {
        // A queue update must not interrupt a token confirmation or a port edit.
        if status.canEdit && previous.canEdit && status.server == previous.server &&
            status.httpPort == previous.httpPort { return }
        reset()
        guard status.canEdit else {
            isExpanded = false
            portText = String(status.httpPort ?? Installation.port)
            http = status.httpPort != nil
            return
        }
        if status.server == .active {
            http = status.httpPort != nil
        }
        // Copying a token can create settings with the default port. Keep a
        // typed port through that change and any unsuccessful start.
        if let port = status.httpPort,
           status.server == .active || portText == String(previous.httpPort ?? Installation.port) {
            portText = String(port)
        }
    }

    func copy(_ item: CopyItem, to pasteboard: NSPasteboard) {
        let text: String
        switch item {
        case .url:
            guard let url else { return }
            text = url
            feedback = "URL copied"
        case .path:
            text = command
            feedback = "Path copied"
        case .json:
            let server: [String: Any] = ["command": command, "args": [argument]]
            guard let data = try? JSONSerialization.data(
                withJSONObject: ["mcpServers": [Installation.clientKey: server]],
                options: [.prettyPrinted, .withoutEscapingSlashes, .sortedKeys]
            ) else {
                feedback = "Copy failed"
                return
            }
            text = String(decoding: data, as: UTF8.self)
            feedback = "JSON copied"
        }
        pasteboard.clearContents()
        if !pasteboard.setString(text, forType: .string) { feedback = "Copy failed" }
    }

    func token(_ action: TokenAction, model: MenuModel, to board: NSPasteboard = .general) async {
        let hide = revealedToken != nil && action == .reveal
        reset()
        guard !hide else { return }
        do {
            let token = try await model.token(regenerate: action == .regenerate)
            switch action {
            case .reveal:
                if isExpanded && http { revealedToken = token }
            case .copy:
                let item = NSPasteboardItem()
                item.setString(token, forType: .string)
                item.setData(Data(), forType: .init("org.nspasteboard.ConcealedType"))
                board.clearContents()
                feedback = board.writeObjects([item]) ? "Token copied" : "Copy failed"
            case .regenerate:
                feedback = "Token replaced. Copy it to reconnect."
            }
        } catch {
            feedback = "Couldn’t access the token. Refresh and retry."
        }
    }
}

struct ClientSetupView: View {
    @ObservedObject var model: MenuModel
    @ObservedObject var setup: ClientSetup

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Picker("Transport", selection: $setup.http) {
                Text("stdio").tag(false)
                Text("Streamable HTTP").tag(true)
            }
            .labelsHidden()
            .pickerStyle(.segmented)
            .disabled(model.current.server != .inactive)
            if setup.http { httpSettings } else { stdioSettings }
            if !setup.feedback.isEmpty {
                Text(setup.feedback).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .font(.system(size: 12))
        .controlSize(.small)
        .disabled(model.busy != nil)
    }

    private var httpSettings: some View {
        VStack(alignment: .leading, spacing: 9) {
            HStack {
                Text("Port").fontWeight(.medium)
                TextField(String(Installation.port), text: $setup.portText)
                    .frame(width: 62)
                    .disabled(model.current.server != .inactive)
                    .accessibilityLabel("HTTP port")
                Spacer()
                Text("This Mac only").foregroundStyle(.secondary)
            }
            if let url = setup.url {
                HStack {
                    Text(verbatim: url)
                        .font(.system(size: 11, design: .monospaced))
                        .textSelection(.enabled)
                    Spacer(minLength: 2)
                    Button("Copy URL") { setup.copy(.url, to: .general) }
                }
            } else {
                Text("Enter a port from 1 to 65535.").foregroundStyle(.red)
            }
            Divider()
            HStack {
                Text("Bearer token").fontWeight(.medium)
                Spacer()
                Button {
                    Task { await setup.token(.reveal, model: model) }
                } label: {
                    Image(systemName: setup.revealedToken == nil ? "eye" : "eye.slash")
                }
                .help(setup.revealedToken == nil ? "Show token" : "Hide token")
                .accessibilityLabel(setup.revealedToken == nil ? "Show token" : "Hide token")
                Button("Copy Token") { Task { await setup.token(.copy, model: model) } }
            }
            if let token = setup.revealedToken {
                Text(verbatim: token)
                    .font(.system(size: 11, design: .monospaced))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if setup.confirming {
                Text("Replacing the token disconnects all HTTP clients. Update each client to reconnect.")
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Cancel") { setup.confirming = false }
                    Button("Replace Token", role: .destructive) {
                        Task { await setup.token(.regenerate, model: model) }
                    }
                }
            } else {
                Text("Use the Bearer token field in your client or set this HTTP header.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Text(verbatim: "Authorization: Bearer <token>")
                    .font(.system(size: 11, design: .monospaced))
                HStack {
                    Spacer()
                    Button("Regenerate…") {
                        setup.reset()
                        setup.confirming = true
                    }
                }
            }
        }
        .disabled(model.current.server == .unavailable)
    }

    private var stdioSettings: some View {
        VStack(alignment: .leading, spacing: 9) {
            Text("Choose a local server (stdio) in your MCP client. No URL or bearer token is needed.")
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 4) {
                Text("Command").fontWeight(.medium)
                Text(verbatim: setup.command)
                    .font(.system(size: 11, design: .monospaced))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Text("Arguments").fontWeight(.medium)
                Text(verbatim: setup.argument)
                    .monospaced()
                    .textSelection(.enabled)
            }
            HStack {
                Spacer()
                Button("Copy Path") { setup.copy(.path, to: .general) }
                    .help("Copy the full path for the Command field")
                Button("Copy JSON") { setup.copy(.json, to: .general) }
                    .help("Copy the mcpServers configuration for your client")
            }
        }
    }
}
