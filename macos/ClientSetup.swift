import AppKit
import Combine
import SwiftUI

enum Installation {
    #if NIGHTLY
    static let name = "Teams MCP Nightly"
    static let port: UInt16 = 40616
    #else
    static let name = "Teams MCP"
    static let port: UInt16 = 40615
    #endif
}

@MainActor
final class ClientSetup: ObservableObject {
    enum TokenAction { case reveal, copy, regenerate }

    @Published var isExpanded = false { didSet { reset() } }
    @Published var portText: String { didSet { reset() } }
    @Published var confirming = false
    @Published private(set) var revealedToken: String?
    @Published private(set) var feedback = ""
    private var interruptedPortEdit: String?
    private var startCancellation: AnyCancellable?

    private static func portText(for status: SessionStatus, attemptedPort: UInt16? = nil) -> String {
        guard status.httpSettingsInvalid != true else { return "" }
        return String(attemptedPort ?? status.httpPort ?? Installation.port)
    }

    init(status: SessionStatus = .unavailable) {
        portText = Self.portText(for: status)
    }

    init(model: MenuModel) {
        portText = Self.portText(for: model.current, attemptedPort: model.attemptedPort)
        // Cancelling can leave the status unchanged. Reset before the save can race a new edit.
        startCancellation = model.$cancellingStart.sink { [weak self, weak model] cancelling in
            guard cancelling, let model else { return }
            self?.interruptedPortEdit = nil
            self?.portText = Self.portText(for: model.current)
        }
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

    func sync(from previous: SessionStatus, to status: SessionStatus, model: MenuModel? = nil) {
        // A queue update must not interrupt a token confirmation or a port edit.
        if status.canEdit && previous.canEdit && status.server == previous.server &&
            status.httpPort == previous.httpPort && status.httpSettingsInvalid == previous.httpSettingsInvalid { return }
        reset()
        let attemptedPort = model?.attemptedPort
        // A timeout or unexpected exit offers Retry even without a previous port attempt.
        let pendingStart = model?.startup != nil || attemptedPort != nil
        let setupWasAvailable = previous.canEdit && previous.httpSettingsInvalid != true
        // A confirmed reset discards the edit even if the next status read fails.
        if previous.httpSettingsInvalid == true && !pendingStart { interruptedPortEdit = nil }
        guard status.canEdit, status.httpSettingsInvalid != true else {
            // Hide credentials without losing an edit while the helper or Teams recovers.
            if status.server != .unavailable && !pendingStart {
                interruptedPortEdit = nil
            } else if previous.server == .inactive, setupWasAvailable,
                      portText != String(attemptedPort ?? previous.httpPort ?? Installation.port) {
                interruptedPortEdit = portText
            }
            isExpanded = false
            portText = Self.portText(for: status)
            return
        }
        defer { interruptedPortEdit = nil }
        if status.server == .inactive && !setupWasAvailable {
            // A reopened panel only knows the last failed attempt from the model.
            portText = interruptedPortEdit ?? String(attemptedPort ?? status.httpPort ?? Installation.port)
            return
        }
        // Copying a token can create settings with the default port. Keep a
        // typed port through that change and any unsuccessful start.
        if let port = status.httpPort,
           status.server == .active || portText == String(previous.httpPort ?? Installation.port) {
            portText = String(port)
        }
    }

    func copyURL(to pasteboard: NSPasteboard) {
        guard let url else { return }
        pasteboard.clearContents()
        feedback = pasteboard.setString(url, forType: .string) ? "URL copied" : "Copy failed"
    }

    func token(_ action: TokenAction, model: MenuModel, to board: NSPasteboard = .general) async {
        let hide = revealedToken != nil && action == .reveal
        reset()
        guard !hide else { return }
        do {
            let token = try await model.token(regenerate: action == .regenerate)
            switch action {
            case .reveal:
                if isExpanded { revealedToken = token }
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
            httpSettings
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
                    Button("Copy URL") { setup.copyURL(to: .general) }
                }
            } else {
                Text("Enter a port from 1 to 65535.").foregroundStyle(.red)
            }
            Divider()
            HStack {
                Text("Bearer token").fontWeight(.medium)
                if setup.revealedToken == nil { Text("••••••").foregroundStyle(.secondary) }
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
}
