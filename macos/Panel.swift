import SwiftUI

struct Panel: View {
    @ObservedObject var model: MenuModel
    @ObservedObject var setup: ClientSetup
    @ObservedObject var permissions: PermissionPage
    @ObservedObject var review: MessageReviewPage
    let quit: () -> Void

    var body: some View {
        Group {
            if review.open { reviewPage }
            else if let picker = permissions.picker { conversationPicker(picker) }
            else if permissions.open { permissionsPage }
            else { dashboard }
        }
        .padding(.horizontal, 15)
        .padding(.vertical, 14)
        .frame(width: 336)
        .disabled(model.stopping)
        .onChange(of: model.current) { previous, snapshot in setup.sync(from: previous, to: snapshot) }
        .onDisappear { setup.reset() }
    }

    private var dashboard: some View {
        VStack(spacing: 11) {
            header
            serverCard
            sessionCard
            if model.current.server == .active && model.current.action == .verify {
                approvalsButton
            }
            permissionsButton
            HStack {
                Button {
                    Task { await model.refresh() }
                } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .help("Refresh local status without contacting Microsoft")
                .keyboardShortcut("r")
                .disabled(model.refreshing || model.busy != nil)
                Spacer()
                Button(model.stopping ? "Stopping…" : "Quit \(Installation.name)", action: quit)
                    .help("Stop the MCP server and quit without signing out")
                    .keyboardShortcut("q")
            }
            .font(.system(size: 12))
            .controlSize(.small)
            .padding(.horizontal, 4)
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Image(systemName: "bubble.left.and.bubble.right.fill")
                .foregroundStyle(.secondary)
            Text(Installation.name).font(.system(size: 14, weight: .semibold))
            Spacer()
        }
        .padding(.horizontal, 4)
        .frame(height: 21)
    }

    private var serverCard: some View {
        let status: (String, Color, String) = switch model.current.server {
        case .active where model.busy == .stop: ("Stopping…", .blue, "Closing client connections.")
        case .active where model.failedAction == .stop: ("Active", .orange, "Couldn’t stop the server. Try again.")
        case .active where setup.isExpanded:
            ("Active", .green, "Stop to change the transport or port.")
        case .active:
            ("Active", .green, model.current.httpPort.map { "http://127.0.0.1:\($0)/mcp" } ?? "Running locally over stdio.")
        case .inactive where model.busy == .start || model.busy == .http:
            ("Starting…", .blue, "Starting the local MCP server.")
        case .inactive where setup.http && model.failedAction == .http && model.portInUse == setup.port && setup.port != nil:
            ("Inactive", .orange, "Port in use. Choose another port.")
        case .inactive where model.failedAction == (setup.http ? .http : .start) && model.portInUse == nil:
            ("Inactive", .orange, "Couldn’t start the server. Try again.")
        case .inactive: ("Inactive", .secondary, setup.http ?
            "Streamable HTTP on this Mac." : "Use stdio or select HTTP in Client Setup.")
        case .unavailable: ("Unavailable", .orange, "Couldn’t read the local server status.")
        }
        return card {
            row("MCP Server", status.0, status.1)
            detail(status.2)
            HStack {
                Button {
                    setup.isExpanded.toggle()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: setup.isExpanded ? "chevron.down" : "chevron.right")
                            .font(.system(size: 10, weight: .semibold))
                            .frame(width: 10)
                            .accessibilityHidden(true)
                        Text("Client Setup").font(.system(size: 12, weight: .medium))
                    }
                }
                .buttonStyle(.plain)
                .foregroundStyle(.tint)
                .accessibilityValue(setup.isExpanded ? "Expanded" : "Collapsed")
                .help("Show connection settings for your MCP client")
                Spacer()
                if model.current.server == .inactive {
                    Button(setup.http ? "Start HTTP" : "Start Server") {
                        Task { await model.performAction(setup.http ? .http : .start, port: setup.port) }
                    }
                    .help(setup.http ? "Start Streamable HTTP on this Mac" : "Start a local server for one stdio client")
                    .controlSize(.small)
                    .disabled(model.busy != nil || model.refreshing || (setup.http && setup.port == nil))
                } else if model.current.server == .active {
                    Button("Stop Server") {
                        Task { await model.performAction(.stop) }
                    }
                    .help("Disconnect clients to change the transport or port")
                    .controlSize(.small)
                    .disabled(model.busy != nil || model.refreshing)
                }
            }
            .frame(minHeight: 20)
            .padding(.top, 2)
            if setup.isExpanded {
                Divider()
                ClientSetupView(model: model, setup: setup)
            }
        }
    }

    private var sessionCard: some View {
        let status = session
        return card {
            row("Microsoft Teams", status.0, status.1)
            detail(status.2)
            if let action = model.current.action {
                HStack {
                    Spacer()
                    if model.offerSignIn {
                        actionButton(.login)
                    }
                    actionButton(action)
                }
                .controlSize(.small)
                .disabled(model.busy != nil || model.refreshing)
                .padding(.top, 2)
            }
        }
    }

    private func actionButton(_ action: Action) -> some View {
        Button(action == .login ? "Sign In…" : "Check Session") {
            Task { await model.performAction(action) }
        }
        .help(action == .login ? "Open Microsoft sign-in in your browser" :
                "Verify your account and organization with Microsoft")
    }

    private var session: (String, Color, String) {
        if model.busy == .login || model.current.state == .authenticating {
            return ("Signing in…", .blue, "Finish signing in through your browser.")
        }
        if model.busy == .verify {
            return ("Checking…", .blue, "Waiting for Microsoft to respond.")
        }
        switch model.current.state {
        case .loginRequired:
            return ("Sign-in required", .secondary, model.failedAction == .login ?
                    "Sign-in failed. Please try again." : "Sign in with Microsoft in your browser.")
        case .identityMismatch:
            return ("Account mismatch", .orange, "The account or organization has changed.")
        case .offline:
            return ("Offline", .orange, "Check your internet connection.")
        case .degraded:
            return ("Session error", .orange, "Couldn’t verify your Teams session.")
        case .unverified, .ready:
            if model.sessionFailed {
                return ("Unverified", .orange, "Couldn’t verify your Teams session.")
            }
            if let date = model.current.lastVerifiedAt {
                let timestamp = date.formatted(.dateTime.locale(Locale(identifier: "en_GB"))
                    .day().month(.abbreviated).hour().minute())
                return (model.current.state == .ready ? "Signed in" : "Verified",
                        .green, "Last verified · \(timestamp)")
            }
            return ("Unverified", .secondary, "Check your saved Teams session.")
        default:
            return ("Unknown", .secondary, "Sign-in status is unavailable.")
        }
    }

    func menuLink(_ title: String, icon: String, count: Int? = nil,
                  load: @escaping @MainActor () async -> Void) -> some View {
        Button {
            setup.reset()
            Task { await load() }
        } label: {
            HStack {
                Label(title, systemImage: icon)
                Spacer()
                if let count {
                    Text(String(count))
                        .font(.system(size: 11, weight: .semibold))
                        .padding(.horizontal, 6).padding(.vertical, 1)
                        .foregroundStyle(.white).background(Color.accentColor, in: Capsule())
                }
                Image(systemName: "chevron.right").foregroundStyle(.secondary)
            }
            .font(.system(size: 13, weight: .medium))
            .padding(.horizontal, 13).padding(.vertical, 10)
            .contentShape(Rectangle())
            .background(.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 12))
        }
        .buttonStyle(.plain)
    }

    func card<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 7, content: content)
            .padding(.horizontal, 13)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(.primary.opacity(0.065)))
    }

    private func row(_ title: String, _ value: String, _ color: Color) -> some View {
        HStack(spacing: 6) {
            Text(title).font(.system(size: 13, weight: .medium))
            Spacer(minLength: 0)
            Circle().fill(color).frame(width: 7, height: 7).accessibilityHidden(true)
            Text(value).font(.system(size: 12, weight: .medium))
        }
        .accessibilityElement(children: .combine)
    }

    func detail(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}
