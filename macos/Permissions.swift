import SwiftUI

enum ReviewGroup: String, CaseIterable, Codable {
    case newChatMessage = "new_chat_message", newChannelPost = "new_channel_post", reply
    case addReaction = "add_reaction", removeReaction = "remove_reaction"
    case edit, delete, restore, forward, upload, save, pin, follow
    case readState = "read_state", notification, schedule
    case channelNotifications = "channel_notifications", createChat = "create_chat"

    var title: String {
        switch self {
        case .newChatMessage: "New chat messages"
        case .newChannelPost: "New channel posts"
        case .reply: "Chat and channel replies"
        case .addReaction: "Add reactions"
        case .removeReaction: "Remove reactions"
        case .edit: "Edit messages"
        case .delete: "Delete messages"
        case .restore: "Restore messages"
        case .forward: "Forward messages"
        case .upload: "Post files"
        case .save: "Save and unsave messages"
        case .pin: "Pin and unpin messages"
        case .follow: "Follow and unfollow threads"
        case .readState: "Mark read and unread"
        case .notification: "Mark Activity alerts read"
        case .schedule: "Create, edit and cancel scheduled messages"
        case .channelNotifications: "Change channel notifications"
        case .createChat: "Create chats"
        }
    }
}

struct MenuPermissions: Decodable, Equatable {
    enum Scope: Codable, Equatable {
        case off, selected(Set<String>), all
        struct Selection: Codable { let selected: Set<String> }

        init(from decoder: Decoder) throws {
            let item = try decoder.singleValueContainer()
            if let value = try? item.decode(String.self) {
                switch value {
                case "all": self = .all
                case "none": self = .off
                default: throw CocoaError(.fileReadCorruptFile)
                }
            } else {
                self = .selected(try item.decode(Selection.self).selected)
            }
        }

        func encode(to encoder: Encoder) throws {
            var item = encoder.singleValueContainer()
            switch self {
            case .off: try item.encode("none")
            case .all: try item.encode("all")
            case .selected(let ids): try item.encode(Selection(selected: ids))
            }
        }

        var ids: Set<String> {
            if case .selected(let ids) = self { return ids }
            return []
        }
        func allows(_ id: String) -> Bool { self == .all || ids.contains(id) }
    }

    enum Activity: String, Codable {
        case none, scoped, includingGeneral = "including_general"
    }
    struct Grant: Codable, Equatable {
        let permission: String
        var conversationId: String?
    }
    struct Changes: Encodable {
        var revision: String?
        var chats, channels, sendChats, sendChannels: Scope?
        var activity: Activity?
        var saved: Bool?
        var grant, revoke: Grant?
        var reviewExceptions: Set<ReviewGroup>?
    }

    let revision: String
    let chats, channels, sendChats, sendChannels: Scope
    let activity: Activity
    let saved: Bool
    let reviewExceptions, activeReviewGroups: Set<ReviewGroup>
    let grants: [Grant]

    func changing(_ group: ReviewGroup, enabled: Bool) -> Changes {
        var groups = reviewExceptions
        if enabled { groups.insert(group) } else { groups.remove(group) }
        return Changes(revision: revision, reviewExceptions: groups)
    }

    func automaticActions(for grant: Grant) -> [String] {
        guard !grants.contains(grant) else { return [] }
        if grant.permission == "react" {
            return [ReviewGroup.addReaction, .removeReaction].filter(reviewExceptions.contains).map(\.title)
        }
        guard let group = ReviewGroup(rawValue: grant.permission), reviewExceptions.contains(group) else { return [] }
        if let id = grant.conversationId {
            let channel = id.hasSuffix("@thread.tacv2")
            if group == .readState && channel { return ["Mark read"] }
            if !(channel ? sendChannels : sendChats).allows(id) {
                if group == .upload || group == .forward { return [] }
                if group == .schedule { return ["Cancel scheduled messages"] }
            }
        }
        return [group.title]
    }

    func automaticWithSend(in directory: ConversationDirectory, id: String? = nil) -> [String] {
        let current = scope(directory, sending: true)
        let read = scope(directory)
        guard current != .all, read != .off else { return [] }
        if let id, !read.allows(id) || current.allows(id) { return [] }
        let newMessage: ReviewGroup = directory == .chats ? .newChatMessage : .newChannelPost
        var actions: [String] = []
        if reviewExceptions.contains(newMessage) { actions.append(newMessage.title) }
        if reviewExceptions.contains(.reply) { actions.append(directory == .chats ? "Chat replies" : "Channel replies") }
        for group in [ReviewGroup.forward, .upload, .schedule] where reviewExceptions.contains(group) {
            let becomesAvailable = grants.contains { grant in
                guard grant.permission == group.rawValue, let target = grant.conversationId,
                      target.hasSuffix("@thread.tacv2") == (directory == .channels) else { return false }
                return (id == nil || id == target) && read.allows(target) && !current.allows(target)
            }
            if becomesAvailable {
                actions.append(group == .schedule ? "Create and edit scheduled messages" : group.title)
            }
        }
        return actions
    }

    func targets(in directory: ConversationDirectory) -> Set<String> {
        Set(grants.compactMap(\.conversationId).filter {
            $0.hasSuffix("@thread.tacv2") == (directory == .channels)
        })
    }

    func scope(_ directory: ConversationDirectory, sending: Bool = false) -> Scope {
        if sending { return directory == .chats ? sendChats : sendChannels }
        return directory == .chats ? chats : channels
    }
}

@MainActor
final class PermissionPage: ObservableObject {
    @Published var open = false
    @Published private(set) var original: MenuPermissions?
    @Published private(set) var failed = false
    @Published var picker: ConversationSelection?
    @Published var actionTarget: ConversationChoice?
    @Published var exceptionsExpanded = false
    private var directoryTask: Task<Void, Never>?

    func lock() {
        cancelPicker()
        original = nil
        exceptionsExpanded = false
        open = false
    }

    func choose(_ directory: ConversationDirectory, sending: Bool = false, actions: Bool = false, model: MenuModel) async {
        guard picker == nil, model.busy == nil, let original, model.current.canEdit else { return }
        let read = original.scope(directory)
        let selected = actions ? original.targets(in: directory) : original.scope(directory, sending: sending).ids
        picker = ConversationSelection(directory: directory, selected: selected, sending: sending,
                                       actions: actions, available: sending || actions ? read : .all)
        await loadMore(model)
    }

    func loadMore(_ model: MenuModel) async {
        guard let picker, let original, model.busy == nil else { return }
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
        actionTarget = nil
        picker = nil
    }

    func load(_ model: MenuModel) async {
        guard model.current.canEdit else { lock(); return }
        failed = false
        original = try? await model.permissions(.init())
        failed = original == nil
        open = true
    }

    func apply(_ changes: MenuPermissions.Changes, model: MenuModel) async {
        guard let original, model.current.canEdit, model.busy == nil else { return }
        var update = changes
        update.revision = changes.revision ?? original.revision
        do {
            let saved = try await model.permissions(update)
            self.original = saved
            if let picker {
                self.picker?.selected = picker.actions
                    ? saved.targets(in: picker.directory)
                    : saved.scope(picker.directory, sending: picker.sending).ids
            }
            failed = false
        } catch {
            failed = true
            cancelPicker()
            self.original = nil
            await model.refresh()
            if model.current.canEdit { self.original = try? await model.permissions(.init()) }
        }
    }

    func setScope(_ directory: ConversationDirectory, sending: Bool, to scope: MenuPermissions.Scope, model: MenuModel) async {
        var change = MenuPermissions.Changes()
        switch (directory, sending) {
        case (.chats, false): change.chats = scope
        case (.channels, false): change.channels = scope
        case (.chats, true): change.sendChats = scope
        case (.channels, true): change.sendChannels = scope
        }
        await apply(change, model: model)
    }

    func check(_ id: String, _ enabled: Bool, model: MenuModel) async {
        guard let picker, picker.available.allows(id) else { return }
        var ids = picker.selected
        if enabled { ids.insert(id) } else { ids.remove(id) }
        await setScope(picker.directory, sending: picker.sending,
                       to: ids.isEmpty ? .off : .selected(ids), model: model)
    }
}

extension Panel {
    var permissionsButton: some View {
        menuLink("Permissions", icon: "lock.shield") { await permissions.load(model) }
            .disabled(model.busy != nil || !model.current.canEdit)
    }

    var permissionsPage: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Button {
                    permissions.lock()
                } label: {
                    Label("Back", systemImage: "chevron.left")
                }
                .buttonStyle(.plain)
                .foregroundStyle(.tint)
                .help("Return to \(Installation.name)")
                Spacer()
                Text("Permissions").font(.headline)
                Spacer()
                Button("Reload") { Task { await permissions.load(model) } }
            }
            if permissions.failed {
                Text(permissions.original == nil ? "Couldn’t load permissions. Retry after verification."
                     : "Change failed. Showing saved permissions.").foregroundStyle(.orange)
            }
            if let saved = permissions.original {
                detail("Changes apply immediately to all MCP clients.")
                ScrollView {
                    VStack(spacing: 10) {
                        reviewChoices(saved)
                        scopeCard(.chats, saved)
                        scopeCard(.channels, saved)
                        card {
                            permissionToggle("Activity", saved.activity != .none) { on in
                                Task { await permissions.apply(.init(activity: on ? .scoped : MenuPermissions.Activity.none), model: model) }
                            }
                            if saved.activity != .none {
                                permissionToggle("Include general alerts", saved.activity == .includingGeneral) { on in
                                    Task { await permissions.apply(.init(activity: on ? .includingGeneral : .scoped), model: model) }
                                }
                                if saved.activity == .includingGeneral {
                                    grantToggle("notification", "Mark general alerts read", nil, saved)
                                }
                            }
                            permissionToggle("Read saved messages", saved.saved) { on in
                                Task { await permissions.apply(.init(saved: on), model: model) }
                            }
                            grantToggle("people", "Search people", nil, saved)
                            grantToggle("create_chat", "Create chats", nil, saved)
                        }
                    }
                }.frame(height: 425)
            }
        }
        .font(.system(size: 12))
        .controlSize(.small)
        .disabled(model.busy != nil || !model.current.canEdit)
    }

    private func reviewChoices(_ saved: MenuPermissions) -> some View {
        card {
            DisclosureGroup(isExpanded: $permissions.exceptionsExpanded) {
                VStack(alignment: .leading, spacing: 9) {
                    detail("All clients can make selected changes without asking wherever you grant access.")
                    Button("Require approval for all") {
                        Task { await permissions.apply(.init(revision: saved.revision, reviewExceptions: []), model: model) }
                    }.disabled(saved.reviewExceptions.isEmpty)
                    ForEach(ReviewGroup.allCases, id: \.self) { group in
                        if group == .newChatMessage || group == .addReaction || group == .edit { Divider() }
                        let enabled = saved.reviewExceptions.contains(group)
                        VStack(alignment: .leading, spacing: 2) {
                            permissionToggle(group.title, enabled) { on in
                                Task { await permissions.apply(saved.changing(group, enabled: on), model: model) }
                            }
                            if enabled && !saved.activeReviewGroups.contains(group) {
                                detail("Inactive until you grant access")
                            }
                        }
                    }
                }.padding(.top, 6)
            } label: {
                HStack {
                    Text("Review exceptions").fontWeight(.semibold)
                    Spacer()
                    Text("\(saved.reviewExceptions.count) of \(ReviewGroup.allCases.count)").foregroundStyle(.secondary)
                }
            }
        }
    }

    private func permissionToggle(_ title: String, _ current: Bool, change: @escaping (Bool) -> Void) -> some View {
        Toggle(isOn: Binding(get: { current }, set: change)) {
            Text(title)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }.toggleStyle(.switch)
    }

    @ViewBuilder func automaticWarning(_ actions: [String]) -> some View {
        if !actions.isEmpty {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Enabling access lets all clients act without approval.").fontWeight(.medium)
                    Text(actions.joined(separator: " · "))
                }
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
            }
            .font(.system(size: 11))
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityElement(children: .combine)
        }
    }

    private func scopeCard(_ directory: ConversationDirectory, _ saved: MenuPermissions) -> some View {
        let read = saved.scope(directory)
        return card {
            Text(directory.title).fontWeight(.semibold)
            ForEach([false, true], id: \.self) { sending in
                let scope = saved.scope(directory, sending: sending)
                HStack {
                    Text(sending ? "Send" : "Read")
                    Spacer()
                    ForEach(["Off", "Selected", "All"], id: \.self) { title in
                        let selected = title == "Selected"
                        let active = selected ? !scope.ids.isEmpty : scope == (title == "Off" ? .off : .all)
                        Button(selected && active ? "Selected (\(scope.ids.count))" : title) {
                            Task {
                                if selected { await permissions.choose(directory, sending: sending, model: model) }
                                else { await permissions.setScope(directory, sending: sending, to: title == "All" ? .all : .off, model: model) }
                            }
                        }
                        .foregroundStyle(active ? Color.accentColor : Color.primary)
                        .disabled(sending && (read == .off || (title == "All" && read != .all)))
                    }
                }
                if sending && read == .all {
                    automaticWarning(saved.automaticWithSend(in: directory))
                }
            }
            Button("Manage actions by conversation…") {
                Task { await permissions.choose(directory, actions: true, model: model) }
            }.disabled(read == .off)
        }
    }

    func grantToggle(_ name: String, _ label: String, _ id: String?, _ saved: MenuPermissions) -> some View {
        let grant = MenuPermissions.Grant(permission: name, conversationId: id)
        return VStack(alignment: .leading, spacing: 3) {
            permissionToggle(label, saved.grants.contains(grant)) { enabled in
                Task { await permissions.apply(enabled ? .init(grant: grant) : .init(revoke: grant), model: model) }
            }
            automaticWarning(saved.automaticActions(for: grant))
        }
    }

    func actionsPage(_ row: ConversationChoice, _ directory: ConversationDirectory, _ saved: MenuPermissions) -> some View {
        let sending = saved.scope(directory, sending: true).allows(row.id)
        return VStack(alignment: .leading, spacing: 10) {
            Button("Back") { permissions.actionTarget = nil }.buttonStyle(.link)
            Text(verbatim: row.title ?? row.id).font(.headline).lineLimit(2).truncationMode(.middle)
            detail(row.id)
            if !sending { detail("Forwarding, uploading and scheduling need Send. Saved grants stay on. You can still cancel scheduled messages with management access.") }
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    grantToggle("forward", "Forward messages", row.id, saved)
                    grantToggle("upload", "Post files", row.id, saved)
                    grantToggle("download", "Download files", row.id, saved)
                    if row.id != "48:notes" {
                        grantToggle("scheduled_read", "Read scheduled messages", row.id, saved)
                        grantToggle("schedule", "Manage scheduled messages", row.id, saved)
                    }
                    grantToggle("react", "React", row.id, saved)
                    grantToggle("edit", "Edit messages", row.id, saved)
                    grantToggle("delete", "Delete messages", row.id, saved)
                    grantToggle("restore", "Restore messages", row.id, saved)
                    grantToggle("save", "Save and unsave", row.id, saved)
                    grantToggle("pin", "Pin and unpin", row.id, saved)
                    grantToggle("read_state", "Change read state", row.id, saved)
                    if saved.activity != .none { grantToggle("notification", "Mark alerts read", row.id, saved) }
                    if directory == .channels {
                        grantToggle("follow", "Follow threads", row.id, saved)
                        grantToggle("channel_notifications", "Change notifications", row.id, saved)
                    }
                }
            }.frame(height: 330)
        }.font(.system(size: 12)).controlSize(.small).disabled(model.busy != nil)
    }
}
