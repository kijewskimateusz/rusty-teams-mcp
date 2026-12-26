import SwiftUI

enum ConversationDirectory: String {
    case chats, channels

    var title: String { self == .chats ? "Teams chats" : "Teams channels" }

}

struct ConversationBatch: Decodable {
    let items: [ConversationChoice]
    let cursor: String?
    let partial: Bool
}

struct ConversationChoice: Decodable, Identifiable {
    let id: String
    let title, team: String?
    let kind: String

    var subtitle: String {
        switch kind {
        case "channel": team ?? "Channel"
        case "meeting": "Meeting chat"
        case "group": "Group chat"
        case "oneOnOne": "Private chat"
        case "notes": "Personal notes"
        default: "Name unavailable"
        }
    }
}

struct ConversationSelection {
    let directory: ConversationDirectory
    let sending, actions: Bool
    let available: MenuPermissions.Scope
    var selected: Set<String>
    var search = ""
    var selectedOnly = false
    var failed = false
    private(set) var cursor: String?
    private(set) var partial = false
    private let existing: Set<String>
    private var items: [ConversationChoice] = []

    init(directory: ConversationDirectory, selected: Set<String>, sending: Bool = false,
         actions: Bool = false, available: MenuPermissions.Scope = .all) {
        self.sending = sending
        self.actions = actions
        self.available = available
        self.directory = directory
        self.selected = selected
        self.existing = selected.union(available.ids)
    }

    mutating func append(_ batch: ConversationBatch) {
        var seen = Set(items.map(\.id))
        items += batch.items.filter { seen.insert($0.id).inserted }
        cursor = batch.cursor
        partial = batch.partial
        failed = false
    }

    // Treat a pasted Teams link as an exact local filter. Never follow it or grant access on paste.
    static func linkID(_ value: String) -> String? {
        guard let url = URLComponents(string: value), url.scheme == "https",
              let host = url.host?.lowercased(), ["teams.microsoft.com", "teams.cloud.microsoft"].contains(host),
              url.user == nil, url.password == nil, url.port == nil else { return nil }
        let parts = url.percentEncodedPath.split(separator: "/")
        guard parts.count >= 3, parts[0] == "l", ["chat", "channel", "message"].contains(parts[1]) else { return nil }
        return String(parts[2]).removingPercentEncoding
    }

    var results: [ConversationChoice] {
        let query = search.trimmingCharacters(in: .whitespacesAndNewlines)
        let link = Self.linkID(query)
        let known = Set(items.map(\.id))
        // Preserve existing selections even when a name is missing or on a later page.
        let missing = existing.subtracting(known).sorted().map {
            ConversationChoice(id: $0, title: nil, team: nil, kind: "unknown")
        }
        return (items + missing).filter { row in
            guard available.allows(row.id), !selectedOnly || selected.contains(row.id) else { return false }
            if let link { return row.id == link }
            return query.isEmpty || [row.title ?? "", row.team ?? "", row.id, row.subtitle]
                .contains { $0.localizedStandardContains(query) }
        }
    }
}

extension Panel {
    func conversationPicker(_ picker: ConversationSelection) -> some View {
        let rows = picker.results
        return VStack(alignment: .leading, spacing: 11) {
            HStack {
                Button("Back") { permissions.cancelPicker() }.buttonStyle(.link)
                Spacer()
                Text(picker.actions ? "Conversation actions" : (picker.sending ? "Send to" : "Read") + " " + picker.directory.rawValue).font(.headline)
            }
            if !picker.actions && permissions.original?.scope(picker.directory, sending: picker.sending) == .all {
                detail("All still applies. Checking one conversation limits access to it immediately.")
            }
            TextField("Search or paste a Teams link", text: Binding(
                get: { picker.search }, set: { permissions.picker?.search = $0 }
            ))
            .textFieldStyle(.roundedBorder)
            HStack {
                Text("\(picker.selected.count) selected").foregroundStyle(.secondary)
                Spacer()
                Toggle("Selected only", isOn: Binding(
                    get: { picker.selectedOnly }, set: { permissions.picker?.selectedOnly = $0 }
                )).toggleStyle(.checkbox)
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(rows) { row in
                        if picker.actions {
                            Button { permissions.actionTarget = row } label: {
                                Label(row.title ?? row.id, systemImage: picker.selected.contains(row.id) ? "checkmark.circle.fill" : "circle")
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .padding(8)
                            }.buttonStyle(.plain)
                        } else { conversationRow(row, picker: picker) }
                        Divider()
                    }
                }
            }
            .frame(height: 235)
            .background(.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 9))
            .overlay {
                if rows.isEmpty && model.busy == nil {
                    Text("No matches in loaded \(picker.directory.rawValue)").foregroundStyle(.secondary)
                }
            }
            if model.busy != nil {
                HStack {
                    ProgressView().controlSize(.small)
                    detail("Loading \(picker.directory.rawValue)…")
                }
            } else if picker.failed {
                detail("Couldn’t load the list. Retry or reopen Permissions to refresh your session.")
                Button("Try Again") { Task { await permissions.loadMore(model) } }
            } else if picker.cursor != nil {
                Button("Load More") { Task { await permissions.loadMore(model) } }
            } else if picker.partial {
                detail("Teams returned an incomplete list. Existing selections are preserved.")
            }
            detail("Changes apply immediately to all MCP clients.")
        }
        .controlSize(.small)
        .font(.system(size: 13))

    }

    private func conversationRow(_ row: ConversationChoice, picker: ConversationSelection) -> some View {
        let checked = picker.selected.contains(row.id)
        return Toggle(isOn: Binding(get: { checked }, set: { enabled in
            Task { await permissions.check(row.id, enabled, model: model) }
        })) {
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: row.title ?? row.id).lineLimit(1).truncationMode(.middle)
                Text(verbatim: row.subtitle).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1)
                if picker.sending, !checked, let saved = permissions.original {
                    automaticWarning(saved.automaticWithSend(in: picker.directory, id: row.id))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .toggleStyle(.checkbox)
        .disabled(model.busy != nil || !model.current.canEdit)
        .padding(.horizontal, 10).padding(.vertical, 7)
        .help(row.id)
    }
}
