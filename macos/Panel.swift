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
        .onDisappear { review.close(); setup.reset(); model.confirmingReset = false }
    }

    func statusChanged(from previous: SessionStatus, to snapshot: SessionStatus) {
        if !snapshot.canEdit {
            permissions.lock()
        }
        if !snapshot.isReady {
            review.lock(during: model.busy)
        } else if review.open, previous.pendingMessages != snapshot.pendingMessages,
                  review.rows.count != (snapshot.pendingMessages ?? 0) {
            Task { await review.refresh(model, background: true) }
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
            serverCard
            if model.current.isReady {
                approvalsButton
            }
            if model.current.canEdit { permissionsButton }
            if model.current.state != .loginRequired || model.current.ownerOnly == true || model.current.server == .active || model.current.httpPort != nil || model.current.httpSettingsInvalid == true {
                if model.confirmingRemoval {
                    detail("Delete this Mac’s browser data, settings, grants, journal and HTTP token? Your Teams account and messages stay intact.")
                    HStack {
                        Button("Keep connection") { model.confirmingRemoval = false }
                        Button("Remove connection", role: .destructive) { Task { await model.performAction(.remove) } }
                            .disabled(!model.canRunAction)
                    }
                } else {
                    Button("Remove connection…", role: .destructive) { model.confirmingRemoval = true }
                        .disabled(!model.canRunAction)
                }
            }
            if model.settingsWarning == .remove { detail("Couldn’t confirm that all local data was removed.") }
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

    var serverStatus: (String, Color, String) {
        let status = model.current
        if status.server == .unavailable { return ("Unavailable", .secondary, "Can’t read local status.") }
        if model.cancellingStart { return ("Cancelling…", .blue, "Saving your choice.") }
        if model.busy == .http { return ("Starting…", .blue, "Connecting on this Mac.") }
        if model.disconnecting { return ("Stopping…", .blue, "Closing client connections.") }
        if status.server == .active {
            if model.stopFailed { return ("Running", .orange, "Couldn’t stop the server. Try again.") }
            let url = status.httpPort.map { "http://127.0.0.1:\($0)/mcp" } ?? "Streamable HTTP on this Mac."
            return ("Running", .green, setup.isExpanded ? "Stop the server to change its port." : url)
        }
        if status.httpSettingsInvalid == true {
            let hint = status.canEdit ? "Reset them to reconnect clients." : "Verify Teams to reset them."
            return ("Couldn’t start", .orange, "Can’t read HTTP settings. " + hint)
        }
        switch model.startup {
        case .waiting: return ("Waiting for Teams", .blue, "Starts after Teams verifies your account.")
        case .timedOut, .settingsUnavailable:
            let reason = model.startup == .timedOut ? "Automatic startup timed out." : "HTTP settings were unavailable at startup."
            let hint = switch status.action {
            case nil where status.canEdit: "Choose Retry to start the server."
            case .verify: "Choose Retry under Microsoft Teams, then retry the server."
            case .login: "Sign in, then choose Retry."
            default: "Check the Teams status above."
            }
            return ("Stopped", .orange, reason + " " + hint)
        case .cancelFailed: return ("Stopped", .orange, "Couldn’t save your startup choice. Choose Cancel Start to try again.")
        case .unexpectedExit: return ("Stopped unexpectedly", .orange, "Check your Teams session, then retry.")
        case .failed:
            switch (model.startError, model.attemptedPort) {
            case (.portInUse, let port?):
                return ("Couldn’t start", .orange, "Port \(port) is in use. Free it or change the port in Client Setup.")
            case (.httpUnavailable, let port?):
                return ("Couldn’t start", .orange, "Can’t listen on port \(port). Try another port in Client Setup.")
            case (.profileUnavailable, _):
                return ("Couldn’t start", .orange, "Check access to the local profile and HTTP settings, then retry.")
            default:
                return ("Couldn’t start", .orange, "Check the port and your Teams session, then retry.")
            }
        case .unconfirmedSettingsChange, nil:
            return ("Stopped", .secondary, status.canEdit ? "Streamable HTTP on this Mac." : "Verify Teams to start the server.")
        }
    }

    var showsCancelStart: Bool {
        model.current.server == .inactive && model.startup != nil &&
            !(model.current.httpSettingsInvalid == true && model.current.canEdit)
    }

    var startButton: (title: String, enabled: Bool)? {
        let current = model.current
        guard current.server == .inactive, current.httpSettingsInvalid != true,
              model.startup != .waiting, model.busy != .http else { return nil }
        let enabled = current.canEdit && model.busy == nil && !model.cancellingStart && setup.port != nil
        let retry = model.startup?.offersRetry == true
        return (retry ? "Retry" : "Start Server", enabled)
    }

    private var serverCard: some View {
        let status = serverStatus
        let current = model.current
        let invalid = current.httpSettingsInvalid == true
        return card {
            row("MCP Server", status.0, status.1)
            detail(status.2)
            if model.settingsWarning == .resetHTTP && !model.confirmingReset {
                detail("Couldn’t confirm the HTTP settings reset. Check the port and token before reconnecting clients.")
            }
            if current.startOnLaunch == true && model.startup != .waiting {
                detail("Starts after Teams verification on the next launch.")
            }
            if model.urlChanged && current.server == .active {
                detail("Port changed. Update the URL in each MCP client.")
            }
            if invalid && current.canEdit && current.server == .inactive {
                resetSettings
            } else {
                HStack {
                    if current.canEdit && !invalid {
                        Button { setup.isExpanded.toggle() } label: {
                            Label("Client Setup", systemImage: setup.isExpanded ? "chevron.down" : "chevron.right")
                                .font(.system(size: 12, weight: .medium))
                        }
                        .buttonStyle(.plain)
                        .foregroundStyle(.tint)
                        .accessibilityValue(setup.isExpanded ? "Expanded" : "Collapsed")
                    }
                    Spacer()
                    if current.server == .active {
                        Button("Stop Server") { Task { await model.performAction(.stop) } }
                            .disabled(!model.canStop)
                            .help("Disconnect all clients and leave the server off on the next launch")
                    } else {
                        if showsCancelStart {
                            Button("Cancel Start") { Task { await model.cancelStart() } }
                                .disabled(model.cancellingStart || (model.busy != nil && model.busy != .verify && model.busy != .login))
                        }
                        if let startButton {
                            Button(startButton.title) {
                                Task { await model.performAction(.http, port: setup.port) }
                            }
                            .disabled(!startButton.enabled)
                            .help("Start now and after Teams verification on future launches")
                        }
                    }
                }
                .controlSize(.small)
                .frame(minHeight: 20)
                if setup.isExpanded && current.canEdit && !invalid {
                    Divider()
                    ClientSetupView(model: model, setup: setup)
                }
            }
        }
    }

    @ViewBuilder private var resetSettings: some View {
        if model.confirmingReset {
            detail("Restore port \(String(Installation.port)), replace the token and turn off automatic startup? Your sign-in, permissions and operation history stay intact. Update your clients afterwards.")
            HStack {
                Button("Cancel") { model.confirmingReset = false }
                Button("Reset HTTP Settings", role: .destructive) {
                    Task { await model.performAction(.resetHTTP) }
                }
                .disabled(!model.canRunAction)
            }.controlSize(.small)
        } else {
            Button("Reset HTTP Settings…") { model.confirmingReset = true }
                .controlSize(.small).disabled(!model.canRunAction)
        }
    }

    private var sessionCard: some View {
        let status = model.sessionPresentation
        return card {
            row("Microsoft Teams", status.0, status.1)
            if !status.2.isEmpty { detail(status.2) }
            if !model.connecting && model.current.action == .login {
                Picker("Browser", selection: $model.browser) {
                    Text("Chrome").tag("chrome")
                    Text("Chromium").tag("chromium")
                    Text("Edge").tag("edge")
                    Text("Brave").tag("brave")
                }.controlSize(.small)
            }
            if !model.connecting, let action = model.current.action {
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
        Button(action == .login ? "Sign In…" : "Retry") {
            Task { await model.performAction(action) }
        }
        .help(action == .login ? "Open Microsoft sign-in in your browser" :
                "Try connecting again with the saved sign-in")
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
    private var browserHint: String? {
        switch current.lastError {
        case "browser_unavailable":
            "Check that the selected browser is installed and opens, then try again."
        case "browser_in_use":
            "Close the browser using the Teams MCP profile, then try again."
        default: nil
        }
    }

    var sessionPresentation: (String, Color, String) {
        guard current.server != .unavailable else {
            return ("Local status unavailable", .orange, "Try refreshing the menu.")
        }
        if connecting {
            let interactive = busy == .login || current.state == .authenticating
            return ("Connecting…", .blue, interactive ? "Finish signing in through your browser." : "")
        }
        switch current.state {
        case .loginRequired:
            if let browserHint { return ("Sign-in required", .orange, browserHint) }
            return ("Sign-in required", .secondary, failedAction == .login ?
                    "Sign-in failed. Please try again." : "Sign in with Microsoft in your browser.")
        case .identityMismatch:
            return ("Account mismatch", .orange, "Remove the connection before changing accounts or organizations.")
        case .unverified where failedAction != .verify:
            return ("Sign-in saved", .secondary, "Choose Retry to reconnect to Teams.")
        case .degraded where current.canEdit:
            return ("Signed in", .orange, "Some Teams features are unavailable.")
        case .ready where current.canEdit:
            return ("Signed in", .green, "")
        default:
            return ("Couldn't connect", .orange, browserHint ?? "We couldn't connect to Microsoft Teams. Try again later.")
        }
    }
}
