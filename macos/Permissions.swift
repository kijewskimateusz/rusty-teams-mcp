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

    var selectedChats, selectedChannels: Set<String>?

    var canSend: Bool { chats != .none || channels != .none }

    func scopeChanged(from initial: Self) -> Bool {
        chats != initial.chats || channels != initial.channels ||
            selectedChats != initial.selectedChats || selectedChannels != initial.selectedChannels
    }

    struct Changes: Encodable {
        var revision: String?
        var chats, channels, activity, saved: Bool?
        var selectedChats, selectedChannels: Set<String>?
        var send: String?
    }

    func changes(from initial: Self) -> Changes {
        var edits = Changes(revision: initial.revision)
        if chats != initial.chats || selectedChats != initial.selectedChats {
            if chats == .selected { edits.selectedChats = selectedChats }
            else { edits.chats = chats == .all }
        }
        if channels != initial.channels || selectedChannels != initial.selectedChannels {
            if channels == .selected { edits.selectedChannels = selectedChannels }
            else { edits.channels = channels == .all }
        }
        if activity != initial.activity { edits.activity = activity != .none }
        if saved != initial.saved { edits.saved = saved }
        if send != initial.send || (send.enabled && scopeChanged(from: initial)) {
            edits.send = send.rawValue
        }
        return edits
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

    @Published var picker: ConversationSelection?
    private var directoryTask: Task<Void, Never>?
    private var selections: [ConversationDirectory: Set<String>] = [:]

    var dirty: Bool { original != nil && original != draft }

    var enablingSend: Bool {
        draft.send == .direct && (original?.send != .direct || original.map { draft.scopeChanged(from: $0) } == true)
    }

    func setScope(_ key: WritableKeyPath<MenuPermissions, MenuPermissions.Scope>,
                  _ scope: MenuPermissions.Scope, ids: Set<String>? = nil) {
        let selection = key == \.chats ? \MenuPermissions.selectedChats : \MenuPermissions.selectedChannels
        guard draft[keyPath: key] != scope || draft[keyPath: selection] != ids else { return }
        draft[keyPath: key] = scope
        draft[keyPath: selection] = ids
        if draft.send.enabled {
            draft.send = original?.send == .custom ? .custom : .off
        }
    }

    func choose(_ directory: ConversationDirectory, model: MenuModel) async {
        guard picker == nil, model.busy == nil else { return }
        let ids = selections[directory] ?? draft[keyPath: directory.ids] ?? []
        picker = ConversationSelection(directory: directory, selected: ids)
        await loadMore(model)
    }

    func loadMore(_ model: MenuModel) async {
        guard let picker, let original, model.current.server == .active, model.busy == nil else { return }
        let task = Task {
            do {
                try Task.checkCancellation()
                let page = try await model.directory(picker.directory, revision: original.revision, cursor: picker.cursor)
                if !Task.isCancelled { self.picker?.append(page) }
            } catch {
                if !Task.isCancelled { self.picker?.failed = true }
            }
        }
        directoryTask = task
        await task.value
    }

    func cancelPicker() {
        directoryTask?.cancel()
        directoryTask = nil
        picker = nil
    }

    func finishPicking() {
        guard let picker else { return }
        selections[picker.directory] = picker.selected
        if picker.selected.isEmpty {
            setScope(picker.directory.scope, .none)
        } else {
            setScope(picker.directory.scope, .selected, ids: picker.selected)
        }
        self.picker = nil
    }

    func load(_ model: MenuModel) async {
        await request(model, changes: .init())
    }

    func save(_ model: MenuModel) async {
        guard let original, dirty, !failed else { return }
        await request(model, changes: draft.changes(from: original))
    }

    private func request(_ model: MenuModel, changes: MenuPermissions.Changes) async {
        do {
            let result = try await model.permissions(changes)
            selections.removeAll()
            if let chats = result.selectedChats { selections[.chats] = chats }
            if let channels = result.selectedChannels { selections[.channels] = channels }
            original = result
            draft = result
            failed = false
            saved = changes.revision != nil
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
                .help("Return to \(Installation.name) and discard unsaved changes")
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
            scopeControl(.chats)
            scopeControl(.channels)
            if permissions.draft.scopeChanged(from: original) {
                detail("Saving removes grants for conversations that lose read access.")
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

    @ViewBuilder private func scopeControl(_ directory: ConversationDirectory) -> some View {
        let key = directory.scope
        let choose: () -> Void = { Task { await permissions.choose(directory, model: model) } }
        HStack {
            Text(directory.title)
            Spacer()
            if let ids = permissions.draft[keyPath: directory.ids] {
                Button("Edit (\(ids.count))") { choose() }
                    .buttonStyle(.link)
                    .accessibilityLabel("Edit \(ids.count) selected \(directory.rawValue)")
            }
        }
        Picker(directory.title, selection: Binding(
            get: { permissions.draft[keyPath: key] },
            set: { scope in
                if scope == .selected { choose() }
                else { permissions.setScope(key, scope) }
            }
        )) {
            Text("Off").tag(MenuPermissions.Scope.none)
            Text("Selected").tag(MenuPermissions.Scope.selected)
            Text("All").tag(MenuPermissions.Scope.all)
        }
        .labelsHidden()
        .pickerStyle(.segmented)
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
                    if original.send.enabled && permissions.draft.scopeChanged(from: original) {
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
