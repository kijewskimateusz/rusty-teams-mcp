import SwiftUI

struct Panel: View {
    @ObservedObject var model: MenuModel
    let quit: () -> Void

    var body: some View {
        VStack(spacing: 11) {
            header
            serverCard
            sessionCard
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
                Button(model.stopping ? "Stopping…" : "Quit Teams MCP", action: quit)
                    .help("Stop the MCP server and quit without signing out")
                    .keyboardShortcut("q")
            }
            .font(.system(size: 12))
            .controlSize(.small)
            .padding(.horizontal, 4)
        }
        .padding(.horizontal, 15)
        .padding(.vertical, 14)
        .frame(width: 336)
        .disabled(model.stopping)
    }

    private var header: some View {
        HStack(spacing: 8) {
            Image(systemName: "bubble.left.and.bubble.right.fill")
                .foregroundStyle(.secondary)
            Text("Teams MCP").font(.system(size: 14, weight: .semibold))
            Spacer()
        }
        .padding(.horizontal, 4)
        .frame(height: 21)
    }

    private var serverCard: some View {
        let status: (String, Color, String) = switch model.current?.server {
        case .active: ("Active", .green, "Running locally over stdio.")
        case .inactive: ("Inactive", .secondary, "Start the server from your MCP client.")
        case .unavailable: ("Unavailable", .orange, "Couldn’t read the local server status.")
        case nil: ("Checking…", .secondary, "Reading local server status.")
        }
        return card {
            row("MCP Server", status.0, status.1)
            detail(status.2)
        }
    }

    private var sessionCard: some View {
        let status = session
        return card {
            row("Microsoft Teams", status.0, status.1)
            detail(status.2)
            if let action = model.busy ?? model.current?.action {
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
        if model.busy == .login || model.current?.state == .authenticating {
            return ("Signing in…", .blue, "Finish signing in through your browser.")
        }
        if model.busy == .verify {
            return ("Checking…", .blue, "Waiting for Microsoft to respond.")
        }
        switch model.current?.state {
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
            if model.failedAction != nil {
                return ("Unverified", .orange, "Couldn’t verify your Teams session.")
            }
            if let date = model.current?.lastVerifiedAt ?? model.standaloneCheck {
                let timestamp = date.formatted(.dateTime.locale(Locale(identifier: "en_GB"))
                    .day().month(.abbreviated).hour().minute())
                return (model.current?.state == .ready ? "Signed in" : "Verified",
                        .green, "Last verified · \(timestamp)")
            }
            return ("Unverified", .secondary, "Check your saved Teams session.")
        default:
            return ("Unknown", .secondary, "Sign-in status is unavailable.")
        }
    }

    private func card<Content: View>(@ViewBuilder content: () -> Content) -> some View {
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

    private func detail(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}
