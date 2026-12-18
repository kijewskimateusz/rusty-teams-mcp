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
        }
        let tool: Tool
        let text: String
        let subject: String?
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

    static func decode(_ data: Data) throws -> Self? {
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
        guard let item = try decoder.decode(Self?.self, from: data) else { return nil }
        let destination = item.target.destination
        guard !destination.recipients.isEmpty, !item.operationId.isEmpty, !item.proof.isEmpty,
              (destination.imagePreviews?.count ?? 0) == (item.request.images?.count ?? 0) else {
            throw CocoaError(.fileReadCorruptFile)
        }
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
        text += AttributedString(literal(request.text, multiline: true))
        return text
    }
}

struct DecisionResult: Decodable {
    enum State: String, Decodable {
        case succeeded, rejected, expired, changed, failed, unknown

        var explanation: String {
            switch self {
            case .succeeded: return "Message sent."
            case .rejected: return "Message declined."
            case .expired: return "This request expired or was already handled. Check Teams before retrying."
            case .changed: return "The conversation or original message changed. Nothing was sent."
            case .failed: return "Teams could not send this message."
            case .unknown: return "Delivery is uncertain. Check Teams before trying to send again."
            }
        }
    }
    let state: State
}

@MainActor
final class MessageReviewPage: ObservableObject {
    @Published private(set) var open = false
    @Published private(set) var preview: MessagePreview?
    @Published private(set) var outcome = ""
    @Published var expanded = false

    func close() {
        open = false
        preview = nil
        expanded = false
        outcome = ""
    }

    func load(_ model: MenuModel) async {
        guard model.canReview, preview == nil else { return }
        do {
            preview = try await model.reviewMessage()
            outcome = preview == nil ? "No messages waiting for approval." : ""
        } catch {
            outcome = "Couldn’t load the message. Refresh the server status and try again."
        }
        open = true
    }

    func decide(_ message: MessagePreview, approve: Bool, model: MenuModel) async {
        guard model.canReview, preview?.operationId == message.operationId else { return }
        do {
            let receipt = try await model.decide(message, approve: approve)
            outcome = receipt.state.explanation
        } catch {
            outcome = approve ? DecisionResult.State.unknown.explanation :
                "Couldn’t confirm your decision. Check the pending messages again."
        }
        // Never replace a reviewed message under the user's pointer.
        preview = nil
        expanded = false
    }
}

/// Display untrusted names and Markdown literally. Make directional overrides
/// and control characters visible without collapsing the message's paragraphs.
private func literal(_ text: String, multiline: Bool = false) -> String {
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

extension Panel {
    var approvalsButton: some View {
        menuLink("Message Approvals", icon: "bubble.left.and.exclamationmark.bubble.right",
                 count: model.current.pendingMessages) {
            await review.load(model)
        }
        .disabled(!model.canReview)
        .help("Review pending messages, channel posts and replies")
    }

    var reviewPage: some View {
        VStack(alignment: .leading, spacing: 11) {
            if let item = review.preview {
                let recipient = item.recipient
                let name = literal(recipient.name)
                Label {
                    Text(verbatim: name)
                        .lineLimit(3)
                        .truncationMode(.middle)
                        .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: recipient.kind.icon).foregroundStyle(.secondary)
                }
                .font(.system(size: 14, weight: .semibold))
                .padding(.horizontal, 4)
                .accessibilityLabel(recipient.kind.rawValue + ", " + name)
                .help(name)
                card {
                    let message = item.message
                    if !message.characters.isEmpty { messageText(message) }
                    if let images = item.target.destination.imagePreviews, !images.isEmpty {
                        HStack(spacing: 6) {
                            ForEach(images.indices, id: \.self) { i in
                                Image(images[i].image, scale: 1, label: Text("Image \(i + 1), first frame"))
                                    .resizable().scaledToFit()
                                    .frame(maxWidth: 96, maxHeight: 72)
                            }
                        }
                    }
                }
                .id(item.operationId)
                HStack(spacing: 8) {
                    Spacer()
                    Button("Decline", role: .destructive) {
                        Task { await review.decide(item, approve: false, model: model) }
                    }
                    Button("Approve") {
                        Task { await review.decide(item, approve: true, model: model) }
                    }
                    .buttonStyle(.borderedProminent)
                    .help("Send this message")
                }
                .disabled(!model.canReview)
            } else {
                card {
                    Text(review.outcome).fixedSize(horizontal: false, vertical: true)
                    HStack {
                        Spacer()
                        Button(model.current.pendingMessages == nil ? "Check Again" : "Next Message") {
                            Task { await review.load(model) }
                        }
                        .disabled(!model.canReview)
                        Button("Done") { review.close() }
                    }
                }
            }
        }
        .font(.system(size: 13))
        .disabled(model.busy != nil)
        .onExitCommand { if model.busy == nil { review.close() } }
    }

    @ViewBuilder private func messageText(_ message: AttributedString) -> some View {
        let body = Text(message).lineSpacing(2)
        let full = body.fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
        if review.expanded {
            ViewThatFits(in: .vertical) {
                full
                ScrollView { full }.frame(height: 280)
            }
            .frame(maxHeight: 280)
            Button("Show less") { review.expanded = false }
                .buttonStyle(.link)
        } else {
            // Let SwiftUI measure the wrapped text before the popover opens.
            ViewThatFits(in: .vertical) {
                full
                VStack(alignment: .leading, spacing: 4) {
                    body.lineLimit(3)
                    Button("Show more") { review.expanded = true }
                        .buttonStyle(.link)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 76)
        }
    }
}
