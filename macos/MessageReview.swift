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

            func readBoundary(_ date: Date?) -> String? {
                guard let date else { return nil }
                switch self {
                case .read: return "Through \(date.formatted())"
                case .unread: return "From \(date.formatted())"
                default: return nil
                }
            }
        }
        let tool: Tool
        let text: String
        let subject, emoji, topic, comment, name, messageId: String?
        enum NotificationLevel: String, Decodable {
            case off, feed, bannerAndFeed = "banner_and_feed"
        }
        let level: NotificationLevel?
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
        let file: File?
        struct File: Decodable { let name: String }
        let subject: String?
        let preservedMentions: [Request.Mention]?
        let createdAt: Date?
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

        var originalMessage: String? {
            for case let text? in [excerpt, subject] {
                if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return text }
            }
            if let createdAt { return "Message from \(createdAt.formatted())" }
            return sender == nil ? nil : "Original message"
        }
    }

    struct Activity: Decodable {
        let excerpt: String
        let time: Date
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
    let recipient: Recipient
    let activity: Activity?
    private enum CodingKeys: String, CodingKey { case target, request, expires, operationId, proof, recipient, activity }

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
        if tool == .edit {
            item.details = item.editSummary + "\n\n" + item.details
        }
        return item
    }

    private var editSummary: String {
        func quoted(_ value: String) -> String { literal(String(reflecting: value)) }
        let destination = target.destination
        let original = destination.subject ?? ""
        var lines: [String] = []
        if let subject = request.subject {
            if subject.isEmpty {
                lines.append(original.isEmpty ? "No subject" : "Remove subject " + quoted(original))
            } else if original.isEmpty {
                lines.append("Set subject to " + quoted(subject))
            } else {
                lines.append("Change subject from \(quoted(original)) to \(quoted(subject))")
            }
        } else if !original.isEmpty {
            lines.append("Keep subject " + quoted(original))
        }
        let mentions = request.mentions ?? destination.preservedMentions ?? []
        if !mentions.isEmpty {
            let label = request.mentions == nil ? "Keep mentions " : "Mentions after edit "
            lines.append(label + mentions.map { quoted("@" + $0.name) }.joined(separator: ", "))
        } else {
            lines.append(request.mentions == nil ? "No mentions" : "Remove all mentions (names stay as plain text)")
        }
        return lines.joined(separator: "\n")
    }

    static let feedbackLimit = 500

    func decision(approve: Bool, feedback: String? = nil) throws -> Data {
        var payload: [String: Any] = ["operation_id": operationId, "proof": proof, "approve": approve]
        if let feedback {
            guard feedback.unicodeScalars.count <= Self.feedbackLimit else { throw CocoaError(.validationStringTooLong) }
            if !feedback.unicodeScalars.allSatisfy({ $0.properties.isWhitespace }) {
                payload["feedback"] = feedback
            }
        }
        return try JSONSerialization.data(withJSONObject: payload)
    }

    struct Recipient: Equatable, Decodable {
        enum Kind: String, Decodable {
            case person, group, channel

            func icon(filled: Bool) -> String {
                switch self {
                case .person: return filled ? "person.fill" : "person"
                case .group: return filled ? "person.2.fill" : "person.2"
                case .channel: return "number"
                }
            }
        }
        let kind: Kind
        let name: String
    }

    var fileName: String? { target.destination.file?.name ?? request.name }

    var message: AttributedString {
        if request.messageId == nil, let boundary = request.tool.readBoundary(target.destination.lastMessageAt) {
            return AttributedString(boundary)
        }
        if request.tool == .alerts, let level = request.level {
            if level == .off { return AttributedString("Off") }
            let delivery = level == .feed ? "Activity feed" : "Banner and feed"
            let replies = request.includeReplies == true ? "Include replies" : "Exclude replies"
            return AttributedString(delivery + " · " + replies)
        }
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
    let operationId, title: String
    private let excerpt: String
    private let lastMessageAt: Date?
    var context: String { tool.readBoundary(lastMessageAt) ?? excerpt }
    let tool: MessagePreview.Request.Tool
    let reply: Bool
    let kind: MessagePreview.Recipient.Kind
    let expires: Date

    private enum CodingKeys: String, CodingKey {
        case operationId, title, tool, reply, kind, expires, lastMessageAt
        case excerpt = "context"
    }

}

struct FeedbackReceipt: Decodable, Equatable {
    let operationId: String
    let received: Bool
    let expires: Date
}

struct ReviewSnapshot: Decodable {
    let rows: [ReviewSummary]
    let receipt: FeedbackReceipt?

    static func decode(_ data: Data) throws -> Self {
        let snapshot = try MessagePreview.decoder().decode(Self.self, from: data)
        let rows = snapshot.rows
        guard Set(rows.map(\.id)).count == rows.count, rows.allSatisfy({ !$0.id.isEmpty }) else {
            throw CocoaError(.fileReadCorruptFile)
        }
        return snapshot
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
    @Published private(set) var receipt: FeedbackReceipt?
    private var submittedFeedbackId: String?
    private var expiry: Task<Void, Never>?
    private var snapshotVersion = 0
    private var activeRead: UUID?
    private var refreshPending = false
    private var needsSnapshot = false

    private func showReceipt(_ latest: FeedbackReceipt?) {
        let live: FeedbackReceipt? = latest.flatMap { receipt in
            guard receipt.expires > .now,
                  submittedFeedbackId == nil || submittedFeedbackId == receipt.operationId else { return nil }
            return receipt
        }
        guard live != receipt || live == nil else { return }
        expiry?.cancel()
        expiry = nil
        receipt = live
        guard let live else { return }
        expiry = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(max(0, live.expires.timeIntervalSinceNow))) }
            catch { return }
            self?.showReceipt(nil)
        }
    }

    func refreshReceipt(_ model: MenuModel) async {
        guard activeRead == nil, needsSnapshot || expiry != nil else { return }
        await refresh(model, background: true)
    }

    @Published private var drafts: [String: String] = [:]

    func addFeedback(for item: MessagePreview) {
        guard open, preview?.operationId == item.operationId, drafts[item.operationId] == nil else { return }
        drafts[item.operationId] = ""
    }

    func feedback(for item: MessagePreview) -> Binding<String>? {
        let id = item.operationId
        guard drafts[id] != nil else { return nil }
        return Binding(get: { self.drafts[id] ?? "" }, set: { text in
            guard self.preview?.operationId == id, self.drafts[id] != nil else { return }
            self.drafts[id] = text
        })
    }

    static let unavailable = "This request is no longer available."

    private func collapse() {
        preview = nil
        expanded = false
        showDetails = false
    }

    func close() {
        open = false
        activeRead = nil
        drafts.removeAll()
        snapshotVersion += 1
        needsSnapshot = false
        submittedFeedbackId = nil
        showReceipt(nil)
        refreshPending = false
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

    // A list read and a receipt poll fetch the same snapshot. Coalesce arrivals
    // and expiry while it is in flight, without taking focus from the editor.
    func refresh(_ model: MenuModel, background: Bool = false) async {
        guard open else { return }
        if activeRead != nil || model.busy == .review {
            refreshPending = true
            return
        }
        guard model.canReview else { return }
        let read = UUID()
        activeRead = read
        defer { if activeRead == read { activeRead = nil } }
        repeat {
            refreshPending = false
            let version = snapshotVersion
            do {
                let snapshot = try await model.reviewQueue(background: background)
                guard activeRead == read, model.canReview else { return }
                if version == snapshotVersion {
                    apply(snapshot)
                    model.updateReviewCount(rows.count)
                    needsSnapshot = false
                }
            } catch {
                guard activeRead == read, version == snapshotVersion else { return }
                needsSnapshot = true
                receipt = nil
                if !background {
                    rows = []
                    collapse()
                    outcome = "Couldn’t load the queue. Refresh to try again."
                }
            }
        } while refreshPending
    }

    private func apply(_ snapshot: ReviewSnapshot) {
        showReceipt(snapshot.receipt)
        rows = snapshot.rows
        let active = Set(rows.map(\.id))
        drafts = drafts.filter { active.contains($0.key) }
        if let preview, !active.contains(preview.operationId) {
            collapse()
            outcome = Self.unavailable
        } else if outcome != Self.unavailable {
            outcome = ""
        }
    }

    func select(_ id: String, model: MenuModel) async {
        guard open, model.canReview, let row = rows.first(where: { $0.id == id }) else { return }
        // A replaced proposal can leave the pending count unchanged. Retry a
        // discarded list on the next status tick even without a live receipt.
        if activeRead != nil { needsSnapshot = true }
        snapshotVersion += 1
        let wasOpen = preview?.operationId == id
        collapse()
        outcome = ""
        guard !wasOpen else { return }
        do {
            let selected = try await model.reviewMessage(id)
            guard open, model.current.isReady else { return }
            if let selected, selected.operationId == id, selected.request.tool == row.tool {
                preview = selected
            } else {
                drafts[id] = nil
                rows.removeAll { $0.id == id }
                outcome = Self.unavailable
                // A new request may have replaced this one without changing the count.
                refreshPending = true
            }
        } catch {
            outcome = "Couldn’t load the request. Refresh to try again."
        }
        if refreshPending {
            let notice = outcome
            await refresh(model)
            if open && outcome.isEmpty { outcome = notice }
        }
    }

    func submitFeedback(_ message: MessagePreview, repeating: Bool, model: MenuModel) async {
        guard !repeating, drafts[message.operationId] != nil else { return }
        await decide(message, approve: true, model: model)
    }

    func decide(_ message: MessagePreview, approve: Bool, model: MenuModel) async {
        guard open, model.canReview, preview?.operationId == message.operationId else { return }
        let feedback = drafts[message.operationId]
        guard (feedback?.unicodeScalars.count ?? 0) <= MessagePreview.feedbackLimit else { return }
        if let feedback, feedback.unicodeScalars.contains(where: { !$0.properties.isWhitespace }) {
            // A previous Received label must never appear to confirm this comment,
            // even if the decision or the next queue read loses its response.
            submittedFeedbackId = message.operationId
            showReceipt(nil)
            needsSnapshot = true
        }
        snapshotVersion += 1
        let receipt: DecisionResult
        do {
            receipt = try await model.decide(message, approve: approve, feedback: feedback)
            guard receipt.state == .expired ||
                    (receipt.operationId == message.operationId && receipt.state == (approve ? .queued : .rejected)) else {
                throw CocoaError(.fileReadCorruptFile)
            }
        } catch HelperError.decisionNotSubmitted {
            collapse()
            if !model.current.isReady { rows = [] }
            outcome = "Decision not submitted. Review the request again."
            return
        } catch {
            // A count change or a lost helper response cannot acknowledge this ID.
            collapse()
            rows = []
            needsSnapshot = true
            model.hasUnconfirmedDecision = true
            outcome = "Refresh to see pending requests."
            return
        }
        collapse()
        drafts[message.operationId] = nil
        rows.removeAll { $0.id == message.operationId }
        outcome = ""
        if !model.current.isReady {
            rows = []
        } else if feedback != nil || !rows.isEmpty || (model.current.pendingMessages ?? 0) > 0 {
            // A remaining row can expire and be replaced during the decision.
            // A matching count cannot tell us which IDs are still waiting.
            await refresh(model)
        }
        if open && receipt.state == .expired && outcome.isEmpty { outcome = Self.unavailable }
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
