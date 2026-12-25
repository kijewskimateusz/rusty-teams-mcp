import SwiftUI

struct Panel: View {
    @ObservedObject var model: MenuModel
    @ObservedObject var setup: ClientSetup
    @ObservedObject var permissions: PermissionPage
    @ObservedObject var review: MessageReviewPage
    let quit: () -> Void

    var body: some View {
        Group {
            if !model.current.canEdit { dashboard }
            else if review.open && model.current.isReady { reviewPage }
            else if let row = permissions.actionTarget, let picker = permissions.picker, let saved = permissions.original {
                actionsPage(row, picker.directory, saved)
            }
            else if let picker = permissions.picker { conversationPicker(picker) }
            else if permissions.open { permissionsPage }
            else { dashboard }
        }
        .padding(.horizontal, 15)
        .padding(.vertical, 14)
        .frame(width: 336)
        .disabled(model.stopping)
        .onChange(of: model.current, statusChanged)
        .onDisappear { setup.reset() }
    }

    func statusChanged(from previous: SessionStatus, to snapshot: SessionStatus) {
        setup.sync(from: previous, to: snapshot)
        if !snapshot.canEdit {
            permissions.lock()
        }
        if !snapshot.isReady {
            review.lock(during: model.busy)
        } else if review.open, previous.pendingMessages != snapshot.pendingMessages,
                  review.rows.count != (snapshot.pendingMessages ?? 0) {
            Task { await review.refresh(model) }
        }
    }

    @ViewBuilder var decisionWarning: some View {
        if model.hasUnconfirmedDecision {
            HStack(alignment: .top) {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                Text("Couldn’t confirm your decision. The change may already be in progress. Ask your assistant to check its status.")
                    .font(.system(size: 12)).fixedSize(horizontal: false, vertical: true)
                Button { model.hasUnconfirmedDecision = false } label: {
                    Label("Dismiss warning", systemImage: "xmark").labelStyle(.iconOnly)
                }
                .buttonStyle(.plain)
            }
        }
    }

    private var dashboard: some View {
        VStack(spacing: 11) {
            header
            decisionWarning
            sessionCard
            if model.current.canEdit || model.current.server == .active { serverCard }
            if model.current.isReady {
                approvalsButton
            }
            if model.current.canEdit { permissionsButton }
            if model.current.state != .loginRequired || model.current.ownerOnly == true || model.current.server == .active || model.current.httpPort != nil {
                if model.confirmingRemoval {
                    detail("Delete this Mac’s browser data, settings, grants, journal and HTTP token? Your Teams account and messages stay intact.")
                    HStack {
                        Button("Keep connection") { model.confirmingRemoval = false }
                        Button("Remove connection", role: .destructive) { Task { await model.performAction(.remove) } }
                    }
                } else {
                    Button("Remove connection…", role: .destructive) { model.confirmingRemoval = true }
                }
            }
            if model.failedAction == .remove { detail("Removal failed. Retry to finish clearing local data.") }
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
                .disabled(!model.current.canEdit)
                .accessibilityValue(setup.isExpanded ? "Expanded" : "Collapsed")
                .help("Show connection settings for your MCP client")
                Spacer()
                if model.current.server == .inactive {
                    Button(setup.http ? "Start HTTP" : "Start Server") {
                        Task { await model.performAction(setup.http ? .http : .start, port: setup.port) }
                    }
                    .help(setup.http ? "Start Streamable HTTP on this Mac" : "Start a local server for one stdio client")
                    .controlSize(.small)
                    .disabled(model.busy != nil || (setup.http && setup.port == nil))
                } else if model.current.server == .active {
                    Button("Stop Server") {
                        Task { await model.performAction(.stop) }
                    }
                    .help("Disconnect clients to change the transport or port")
                    .controlSize(.small)
                    .disabled(model.busy != nil)
                }
            }
            .frame(minHeight: 20)
            .padding(.top, 2)
            if setup.isExpanded && model.current.canEdit {
                Divider()
                ClientSetupView(model: model, setup: setup)
            }
        }
    }

    private var sessionCard: some View {
        let status = model.sessionPresentation
        return card {
            row("Microsoft Teams", status.0, status.1)
            detail(status.2)
            if model.current.state == .loginRequired {
                Picker("Browser", selection: $model.browser) {
                    Text("Chrome").tag("chrome")
                    Text("Chromium").tag("chromium")
                    Text("Edge").tag("edge")
                    Text("Brave").tag("brave")
                }.controlSize(.small)
            }
            if let action = model.current.action {
                HStack {
                    Spacer()
                    actionButton(action)
                }
                .controlSize(.small)
                .disabled(model.busy != nil)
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

@MainActor
extension MenuModel {
    var sessionPresentation: (String, Color, String) {
        if busy == .login || current.state == .authenticating {
            return ("Signing in…", .blue, "Finish signing in through your browser.")
        }
        if busy == .verify {
            return ("Checking…", .blue, "Waiting for Microsoft to respond.")
        }
        switch current.state {
        case .loginRequired:
            return ("Sign-in required", .secondary, failedAction == .login ?
                    "Sign-in failed. Please try again." : "Sign in with Microsoft in your browser.")
        case .identityMismatch:
            return ("Account mismatch", .orange, "Remove the connection before changing accounts or organizations.")
        case .identityUnverified:
            return ("Identity unverified", .orange, "Couldn’t verify your Teams account")
        case .offline:
            return ("Offline", .orange, "Teams is temporarily unreachable")
        case .degraded:
            return ("Limited availability", .orange, "Some Teams features are unavailable")
        case .unverified, .ready:
            if sessionFailed {
                return ("Unverified", .orange, "Couldn’t verify your Teams session.")
            }
            if let date = current.lastVerifiedAt {
                let timestamp = date.formatted(.dateTime.locale(Locale(identifier: "en_GB"))
                    .day().month(.abbreviated).hour().minute())
                return (current.canEdit ? "Signed in" : "Unverified",
                        current.canEdit ? .green : .secondary, "Last verified · \(timestamp)")
            }
            if current.canEdit { return ("Signed in", .green, "Your Teams session is ready.") }
            return ("Unverified", .secondary, "Check your saved Teams session.")
        default:
            return ("Unknown", .secondary, "Sign-in status is unavailable.")
        }
    }
}
