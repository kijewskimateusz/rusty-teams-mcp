import SwiftUI

/// The owner socket returns one in-memory proposal. The proof stays with
/// that proposal and never enters process arguments, preferences or the UI.
struct MessagePreview: Decodable {
    struct Account: Decodable { let userId: String }
    struct Picture: Decodable { let mimeType: String }
    struct Request: Decodable {
        enum Tool: String, Decodable {
            case write = "write_message"
            case reply = "reply_to_message"
            case post = "post_to_channel"
            case react = "add_reaction", removeReaction = "remove_reaction"
            case create = "create_chat", edit = "edit_message", delete = "delete_message", restore = "restore_message"
            case forward = "forward_messages", upload = "upload_file"
            case save = "save_message", unsave = "unsave_message", pin = "pin_message", unpin = "unpin_message"
            case follow = "follow_thread", unfollow = "unfollow_thread"
            case read = "mark_read", unread = "mark_unread", notification = "mark_notification_read"
            case schedule = "schedule_message", update = "update_scheduled", cancel = "cancel_scheduled"
            case alerts = "set_channel_notifications"

            var isMessage: Bool { self == .write || self == .post || self == .reply }
        }
        let tool: Tool
        let text: String
        let subject, emoji, topic, comment, name, level: String?
        let includeReplies, requireSelfOnly: Bool?
        let mentions: [Mention]?
        struct Mention: Decodable { let name: String }
        let images: [Picture]?
    }
    struct Target: Decodable {
        let account: Account
        let destination: Destination
    }
    struct Destination: Decodable {
        let conversationId: String
        let recipients: [String: String?]
        let chatType, topic, team, channel: String?
        let imagePreviews: [Thumbnail]?
        let sender, excerpt, messageId, currentText, kind, existingChat: String?
        let currentSendAt, sendAt, lastMessageAt: Date?
        let source: Source?
        struct Source: Decodable {
            let messages: [Forwarded]
            struct Forwarded: Decodable {
                let sender, excerpt: String?
                let files: [String]
            }
        }

        func name(_ id: String) -> String {
            let name = (recipients[id] ?? nil)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return name.isEmpty ? id : name
        }
    }
    struct Thumbnail: Decodable {
        let image: CGImage

        private enum CodingKeys: String, CodingKey { case width, height, rgb }
        init(from decoder: Decoder) throws {
            let data = try decoder.container(keyedBy: CodingKeys.self)
            let width = try data.decode(Int.self, forKey: .width)
            let height = try data.decode(Int.self, forKey: .height)
            let pixels = try data.decode(Data.self, forKey: .rgb)
            guard (1...64).contains(width), (1...48).contains(height), pixels.count == width * height * 3,
                  let provider = CGDataProvider(data: pixels as CFData),
                  let image = CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 24,
                                      bytesPerRow: width * 3, space: CGColorSpaceCreateDeviceRGB(),
                                      bitmapInfo: [], provider: provider, decode: nil,
                                      shouldInterpolate: false, intent: .defaultIntent) else {
                throw CocoaError(.fileReadCorruptFile)
            }
            self.image = image
        }
    }

    let target: Target
    let request: Request
    let expires: Date
    let operationId: String
    private let proof: String
    private(set) var details = ""
    private(set) var newMembers: [String] = []
    private enum CodingKeys: String, CodingKey { case target, request, expires, operationId, proof }

    static func decoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        decoder.dateDecodingStrategy = .custom { input in
            let raw = try input.singleValueContainer().decode(String.self)
            // Older Foundation versions require separate formats for fractional and whole seconds.
            let fractional = Date.ISO8601FormatStyle(includingFractionalSeconds: true)
            if let date = try? Date(raw, strategy: fractional) {
                return date
            }
            return try Date(raw, strategy: .iso8601)
        }
        return decoder
    }

    static func decode(_ data: Data) throws -> Self? {
        let decoder = decoder()
        guard var envelope = try JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed) as? [String: Any],
              var target = envelope["target"] as? [String: Any],
              var destination = target["destination"] as? [String: Any],
              var request = envelope["request"] as? [String: Any],
              let raw = request["tool"] as? String, let tool = Request.Tool(rawValue: raw) else {
            if String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines) == "null" { return nil }
            throw CocoaError(.fileReadCorruptFile)
        }
        let originalRequest = request
        var reviewedTarget = target
        var location = destination
        location.removeValue(forKey: "image_previews")
        reviewedTarget["destination"] = location
        // Some actions have no conversation or recipient list. Preserve their
        // complete reviewed target in the details, including resolved identities.
        if !tool.isMessage {
            request["text"] = request["text"] as? String ?? ""
            destination["conversation_id"] = destination["conversation_id"] as? String ?? ""
            if !(destination["recipients"] is [String: String?]) { destination["recipients"] = [String: String]() }
            target["destination"] = destination
            envelope["target"] = target
            envelope["request"] = request
        }
        var item = try decoder.decode(Self.self, from: JSONSerialization.data(withJSONObject: envelope))
        let dest = item.target.destination
        guard (!tool.isMessage || !dest.recipients.isEmpty), !item.operationId.isEmpty, !item.proof.isEmpty,
              (dest.imagePreviews?.count ?? 0) == (item.request.images?.count ?? 0) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        if tool == .create, let members = location["recipients"] as? [[String: Any]] {
            item.newMembers = members.compactMap {
                ($0["name"] as? String) ?? ($0["address"] as? String) ?? ($0["user_id"] as? String)
            }
        }
        // Keep literal string values quoted so user content cannot impersonate
        // a label. Include every field of the original request and target.
        func fields(_ object: [String: Any]) throws -> String {
            try object.keys.sorted().map { key in
                let label = key.replacingOccurrences(of: "_", with: " ").capitalized
                let data = try JSONSerialization.data(withJSONObject: object[key]!,
                    options: [.fragmentsAllowed, .prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
                return label + "  " + literal(String(decoding: data, as: UTF8.self), multiline: true)
            }.joined(separator: "\n")
        }
        reviewedTarget.removeValue(forKey: "destination")
        item.details = try fields(originalRequest) + "\n\nDestination\n" + fields(location)
            + "\n\nSigned in as\n" + fields(reviewedTarget)
        return item
    }

    func decision(approve: Bool) throws -> Data {
        try JSONSerialization.data(withJSONObject: [
            "operation_id": operationId, "proof": proof, "approve": approve
        ])
    }

    struct Recipient: Equatable {
        enum Kind: String {
            case person = "Person", group = "Group", channel = "Channel"

            var icon: String {
                switch self {
                case .person: return "person.fill"
                case .group: return "person.2.fill"
                case .channel: return "number"
                }
            }
        }
        let kind: Kind
        let name: String
    }

    var recipient: Recipient {
        let dest = target.destination
        if !newMembers.isEmpty {
            return Recipient(kind: newMembers.count == 1 ? .person : .group, name: newMembers.joined(separator: ", "))
        }
        if request.tool == .notification { return Recipient(kind: .person, name: "Activity") }
        if dest.conversationId.isEmpty { return Recipient(kind: .person, name: "Teams account") }
        if let channel = dest.channel {
            let names = [dest.team, channel.isEmpty ? dest.conversationId : channel].compactMap { $0 }
                .filter { !$0.isEmpty }
            return Recipient(kind: .channel, name: names.joined(separator: " › "))
        }
        if dest.conversationId == "48:notes" {
            return Recipient(kind: .person, name: "Notes to self")
        }
        let others = dest.recipients.keys.filter { $0 != target.account.userId }.sorted()
        let topic = dest.topic?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if others.count == 1 && (dest.chatType == "oneOnOne" || (dest.chatType == nil && topic.isEmpty)) {
            return Recipient(kind: .person, name: dest.name(others[0]))
        }
        if !topic.isEmpty { return Recipient(kind: .group, name: topic) }
        let members = others.prefix(3).map(dest.name).joined(separator: ", ")
        let suffix = others.count > 3 ? " +\(others.count - 3)" : ""
        return Recipient(kind: .group, name: others.isEmpty ? dest.conversationId : members + suffix)
    }

    var message: AttributedString {
        var text = AttributedString()
        if let subject = request.subject, !subject.isEmpty {
            text = AttributedString(literal(subject))
            text.font = .system(size: 13, weight: .semibold)
            if !request.text.isEmpty { text += AttributedString("\n") }
        }
        text += AttributedString(literal(request.comment ?? request.text, multiline: true))
        return text
    }
}

struct ReviewSummary: Decodable, Identifiable {
    var id: String { operationId }
    let operationId, title, context: String
    let tool: MessagePreview.Request.Tool
    let reply: Bool
    let kind: String
    let expires: Date

    static func decode(_ data: Data) throws -> [Self] {
        let rows = try MessagePreview.decoder().decode([Self].self, from: data)
        guard Set(rows.map(\.id)).count == rows.count, rows.allSatisfy({ !$0.id.isEmpty }) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        return rows
    }
}

struct DecisionResult: Decodable {
    enum State: String, Decodable { case queued, rejected, expired }
    let state: State
    let operationId: String?
}

@MainActor
final class MessageReviewPage: ObservableObject {
    @Published private(set) var open = false
    @Published private(set) var rows: [ReviewSummary] = []
    @Published private(set) var preview: MessagePreview?
    @Published private(set) var outcome = ""
    @Published var expanded = false
    @Published var showDetails = false

    static let unavailable = "This request is no longer available."
    static let unconfirmed = "Couldn’t confirm your decision. Refresh the queue before trying again."

    private func collapse() {
        preview = nil
        expanded = false
        showDetails = false
    }

    func close() {
        open = false
        rows = []
        collapse()
        outcome = ""
    }

    func lock(during action: Action?) {
        guard open else { return }
        close()
        if action == .decision {
            open = true
            outcome = "Waiting for confirmation…"
        }
    }

    func load(_ model: MenuModel) async {
        guard model.canReview else { return }
        collapse()
        open = true
        await refresh(model)
        if let first = rows.first { await select(first.id, model: model) }
    }

    // Only an explicit entry into Write Approvals can automatically open a row.
    func refresh(_ model: MenuModel) async {
        guard open, model.canReview else { return }
        do {
            let latest = try await model.reviewQueue()
            guard open, model.current.isReady else { return }
            rows = latest
            if let preview, !latest.contains(where: { $0.id == preview.operationId }) {
                collapse()
                outcome = Self.unavailable
            } else {
                outcome = ""
            }
        } catch {
            rows = []
            collapse()
            outcome = "Couldn’t load the queue. Refresh to try again."
        }
    }

    func select(_ id: String, model: MenuModel) async {
        guard open, model.canReview, let row = rows.first(where: { $0.id == id }) else { return }
        let wasOpen = preview?.operationId == id
        collapse()
        outcome = ""
        guard !wasOpen else { return }
        do {
            let selected = try await model.reviewMessage(id)
            guard open, model.current.isReady else { return }
            guard let selected, selected.operationId == id, selected.request.tool == row.tool else {
                rows.removeAll { $0.id == id }
                outcome = Self.unavailable
                return
            }
            preview = selected
        } catch {
            outcome = "Couldn’t load the request. Refresh to try again."
        }
    }

    func decide(_ message: MessagePreview, approve: Bool, model: MenuModel) async {
        guard open, model.canReview, preview?.operationId == message.operationId else { return }
        do {
            let receipt = try await model.decide(message, approve: approve)
            guard receipt.state == .expired ||
                    (receipt.operationId == message.operationId && receipt.state == (approve ? .queued : .rejected)) else {
                throw CocoaError(.fileReadCorruptFile)
            }
            rows.removeAll { $0.id == message.operationId }
            outcome = receipt.state == .expired ? Self.unavailable : ""
        } catch HelperError.decisionNotSubmitted {
            outcome = "Decision not submitted. Review the request again."
        } catch {
            // A count change or a lost helper response cannot acknowledge this ID.
            rows = []
            outcome = Self.unconfirmed
        }
        collapse()
        if !model.current.isReady {
            rows = []
        } else if outcome.isEmpty, rows.count != (model.current.pendingMessages ?? 0) {
            // A new arrival can replace the decided row without changing the status count.
            await refresh(model)
        }
    }
}

/// Display untrusted names and Markdown literally. Make directional overrides
/// and control characters visible without collapsing the message's paragraphs.
func literal(_ text: String, multiline: Bool = false) -> String {
    var output = ""
    for scalar in text.unicodeScalars {
        if multiline && scalar == "\n" {
            output.append("\n")
        } else if scalar.properties.generalCategory == .control ||
                    (0x2028...0x202e).contains(scalar.value) || (0x2066...0x2069).contains(scalar.value) {
            output += String(format: "\\u{%04X}", scalar.value)
        } else {
            output.unicodeScalars.append(scalar)
        }
    }
    return output
}
