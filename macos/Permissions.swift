import SwiftUI

struct MenuPermissions: Decodable, Equatable {
    enum Scope: String, Decodable { case none, selected, all }
    enum Activity: String, Decodable {
        case none, scoped
        case includingGeneral = "including_general"
    }
    enum Sending: String, Decodable {
        case off, custom, review, direct
        var enabled: Bool { self == .review || self == .direct }
    }

    let revision: String
    var chats, channels: Scope
    var activity: Activity
    var saved: Bool
    var send: Sending

    var canSend: Bool { chats != .none || channels != .none }

    func changes(from initial: Self) -> [String] {
        var args: [String] = []
        if chats != initial.chats { args += ["--chats", String(chats == .all)] }
        if channels != initial.channels { args += ["--channels", String(channels == .all)] }
        if activity != initial.activity { args += ["--activity", String(activity != .none)] }
        if saved != initial.saved { args += ["--saved", String(saved)] }
        // Reconfirm sending when the read scope changes in the same edit.
        if send != initial.send || (send.enabled && (chats != initial.chats || channels != initial.channels)) {
            args += ["--send", send.rawValue]
        }
        return args.isEmpty ? [] : ["--revision", initial.revision] + args
    }
}

/// One editor per popover. Closing it discards the draft, including any unsaved opt-in.
@MainActor
final class PermissionPage: ObservableObject {
    @Published var open = false
    @Published private(set) var original: MenuPermissions?
    @Published var draft = MenuPermissions(revision: "", chats: .none, channels: .none,
                                          activity: .none, saved: false, send: .off)
    @Published private(set) var failed = false
    @Published private(set) var saved = false

    var dirty: Bool { original != nil && original != draft }

    var enablingSend: Bool {
        draft.send == .direct && (original?.send != .direct || original?.chats != draft.chats
                                  || original?.channels != draft.channels)
    }

    func setScope(_ key: WritableKeyPath<MenuPermissions, MenuPermissions.Scope>,
                  _ scope: MenuPermissions.Scope) {
        guard draft[keyPath: key] != scope else { return }
        draft[keyPath: key] = scope
        if draft.send.enabled {
            draft.send = original?.send == .custom ? .custom : .off
        }
    }

    func load(_ model: MenuModel) async {
        await request(model, changes: [])
    }

    func save(_ model: MenuModel) async {
        guard let original, dirty, !failed else { return }
        await request(model, changes: draft.changes(from: original))
    }

    private func request(_ model: MenuModel, changes: [String]) async {
        do {
            let result = try await model.permissions(changes)
            original = result
            draft = result
            failed = false
            saved = !changes.isEmpty
        } catch {
            failed = true
            saved = false
        }
        open = true
    }
}

extension Panel {
    var permissionsButton: some View {
        menuLink("Permissions", icon: "lock.shield") {
            await permissions.load(model)
        }
        .disabled(model.busy != nil || model.refreshing || model.current.action != .verify)
        .help(model.current.action == .verify ? "Manage what MCP clients can read and send" :
                "Sign in to Teams to manage permissions")
    }

    var permissionsPage: some View {
        VStack(alignment: .leading, spacing: 11) {
            HStack {
                Button {
                    permissions.open = false
                } label: {
                    Label("Back", systemImage: "chevron.left")
                }
                .buttonStyle(.plain)
                .foregroundStyle(.tint)
                .help("Return to Teams MCP and discard unsaved changes")
                Spacer()
                Text("Permissions").font(.system(size: 14, weight: .semibold))
                Spacer()
                Button {
                    Task { await permissions.load(model) }
                } label: {
                    Image(systemName: "arrow.clockwise").frame(width: 40, alignment: .trailing)
                }
                .buttonStyle(.plain)
                .help("Reload permissions and discard unsaved changes")
                .accessibilityLabel("Reload permissions")
                .disabled(permissions.dirty && !permissions.failed)
            }
            .padding(.horizontal, 4)
            .frame(height: 21)
            if permissions.failed {
                card {
                    Text("Couldn’t confirm permissions").fontWeight(.medium)
                    detail("Your account or settings may have changed. Reload the current permissions before editing.")
                    Button("Reload Permissions") { Task { await permissions.load(model) } }
                }
            } else if let original = permissions.original {
                readCard(original)
                sendCard(original)
                if permissions.dirty {
                    detail("Saving affects all clients and ends pending reviews and temporary exceptions.")
                } else if permissions.saved {
                    detail("Saved. If tools are missing, refresh the tool list or reconnect your MCP client.")
                } else {
                    detail("These permissions apply to all MCP clients on this Mac.")
                }
                HStack {
                    Spacer()
                    if permissions.dirty {
                        Button("Cancel") { permissions.open = false }
                    }
                    Button(permissions.enablingSend ? "Enable Direct Sending" : "Save Changes") {
                        Task { await permissions.save(model) }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(!permissions.dirty)
                }
            }
        }
        .controlSize(.small)
        .toggleStyle(.switch)
        .font(.system(size: 13))
        .disabled(model.busy != nil)
    }

    private func switchRow(_ title: String, _ enabled: Binding<Bool>) -> some View {
        Toggle(isOn: enabled) {
            Text(title).frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func readCard(_ original: MenuPermissions) -> some View {
        card {
            Text("Read access").fontWeight(.semibold)
            scopeControl("Teams chats", \.chats, original)
            scopeControl("Teams channels", \.channels, original)
            if (original.chats == .selected && permissions.draft.chats != .selected)
                || (original.channels == .selected && permissions.draft.channels != .selected) {
                detail("Changing a selection replaces its CLI list and removes any grants that lose read access.")
            } else {
                detail("Includes private, group and meeting chats and all threads in allowed channels.")
            }
            Divider()
            switchRow("Activity", Binding(
                get: { permissions.draft.activity != .none },
                set: { permissions.draft.activity = $0 ?
                    (original.activity == .includingGeneral ? .includingGeneral : .scoped) : .none }
            ))
            switchRow("Saved messages", $permissions.draft.saved)
            detail(permissions.draft.activity == .includingGeneral ?
                "Activity also includes general alerts. Saved messages follow read access." :
                "Activity and saved messages are limited to the chats and channels you allow.")
        }
    }

    @ViewBuilder private func scopeControl(_ title: String,
                                           _ key: WritableKeyPath<MenuPermissions, MenuPermissions.Scope>,
                                           _ original: MenuPermissions) -> some View {
        if original[keyPath: key] == .selected {
            Text(title)
            Picker(title, selection: Binding(
                get: { permissions.draft[keyPath: key] },
                set: { permissions.setScope(key, $0) }
            )) {
                Text("Off").tag(MenuPermissions.Scope.none)
                Text("Selected").tag(MenuPermissions.Scope.selected)
                Text("All").tag(MenuPermissions.Scope.all)
            }
            .labelsHidden()
            .pickerStyle(.segmented)
        } else {
            switchRow(title, Binding(
                get: { permissions.draft[keyPath: key] == .all },
                set: { permissions.setScope(key, $0 ? .all : .none) }
            ))
        }
    }

    private func sendCard(_ original: MenuPermissions) -> some View {
        card {
            Text("Send messages").fontWeight(.semibold)
            Picker("Send messages", selection: $permissions.draft.send) {
                Text("Off").tag(MenuPermissions.Sending.off)
                Text("Require approval").tag(MenuPermissions.Sending.review)
                Text("Send without review").tag(MenuPermissions.Sending.direct)
                if original.send == .custom {
                    Text("Keep existing CLI rules").tag(MenuPermissions.Sending.custom)
                }
            }
            .labelsHidden()
            .pickerStyle(.radioGroup)
            .disabled(!permissions.draft.canSend)
            if !permissions.draft.canSend {
                detail("Allow chats or channels to enable sending.")
            } else {
                switch permissions.draft.send {
                case .off:
                    if original.send.enabled && (original.chats != permissions.draft.chats ||
                                                 original.channels != permissions.draft.channels) {
                        detail("Read access changed. Choose a sending mode for the new conversations.")
                    } else {
                        detail("Clients cannot send messages, channel posts or replies.")
                    }
                case .review:
                    detail("Review each message, post or reply in Message Approvals. Requests expire after 10 minutes.")
                case .direct:
                    detail("All clients can send messages, posts and replies immediately in any chat or channel they can read.")
                case .custom:
                    detail("Sending follows your existing rules for individual conversations.")
                }
                if original.send == .custom && permissions.draft.send != .custom {
                    detail("Saving replaces your CLI send rules.")
                }
            }
        }
    }
}
