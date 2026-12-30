import SwiftUI

extension MessagePreview.Request.Tool {
    var labels: (action: String, confirm: String) {
        switch self {
        case .write: ("Send message", "Send")
        case .post: ("Channel post", "Post")
        case .reply: ("Reply", "Send reply")
        case .react: ("Add reaction", "React")
        case .removeReaction: ("Remove reaction", "Remove")
        case .create: ("Create chat", "Create")
        case .edit: ("Edit message", "Save changes")
        case .delete: ("Delete message", "Delete")
        case .restore: ("Restore message", "Restore")
        case .forward: ("Forward messages", "Forward")
        case .upload: ("Share file", "Share")
        case .save: ("Save for later", "Save")
        case .unsave: ("Remove from saved", "Remove")
        case .pin: ("Pin for everyone", "Pin")
        case .unpin: ("Unpin for everyone", "Unpin")
        case .follow: ("Follow thread", "Follow")
        case .unfollow: ("Unfollow thread", "Unfollow")
        case .read: ("Mark conversation as read", "Mark read")
        case .unread: ("Mark as unread", "Mark unread")
        case .notification: ("Mark notification as read", "Mark read")
        case .schedule: ("Schedule message", "Schedule")
        case .update: ("Edit scheduled message", "Update")
        case .cancel: ("Cancel scheduled message", "Cancel send")
        case .alerts: ("Channel notifications", "Update")
        }
    }
}

private struct FeedbackField: View {
    @Binding var text: String
    let confirm: String
    let submit: (Bool) -> Void
    @FocusState private var focused: Bool

    // Resolve the editor in this panel, even when the popover isn't the key window.
    private struct EditorAnchor: NSViewRepresentable {
        let view = NSView(frame: .zero)
        func makeNSView(context: Context) -> NSView { view }
        func updateNSView(_ view: NSView, context: Context) {}
    }
    private var editorAnchor = State(initialValue: EditorAnchor())

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            TextField("Feedback for assistant (optional)", text: $text)
                .textFieldStyle(.roundedBorder)
                .focused($focused)
                .onAppear { focused = true }
                .background(editorAnchor.wrappedValue)
                .onKeyPress(.return, phases: [.down, .repeat]) { press in
                    guard focused else { return .ignored }
                    if press.phase == .repeat { return .handled }
                    // By onSubmit, the field editor has already cleared the marked range.
                    guard let editor = editorAnchor.wrappedValue.view.window?.firstResponder as? NSTextView,
                          editor.hasMarkedText() else { return .ignored }
                    editor.unmarkText()
                    return .handled
                }
                .onSubmit {
                    let event = NSApp.currentEvent
                    submit(event?.type == .keyDown && event?.isARepeat == true)
                }
            Text("Only the assistant can retrieve this, for 5 minutes. It stays out of Teams.")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if text.unicodeScalars.count > MessagePreview.feedbackLimit {
                Text("\(text.unicodeScalars.count)/\(MessagePreview.feedbackLimit) · Shorten or clear feedback.")
                    .foregroundStyle(.red)
            } else {
                Text("Enter to \(confirm.lowercased())").fontWeight(.medium)
            }
        }
        .font(.system(size: 12))
    }
}

extension Panel {
    var approvalsButton: some View {
        menuLink("Write Approvals", icon: "bubble.left.and.exclamationmark.bubble.right",
                 count: model.current.pendingMessages) {
            await review.load(model)
        }
        .disabled(!model.canReview)
        .help("Review pending Teams changes")
    }

    var reviewCount: (value: Int, label: String)? {
        guard model.current.isReady else { return nil }
        let count = model.current.pendingMessages ?? 0
        return (count, count == 1 ? "1 pending request" : "\(count) pending requests")
    }

    var reviewPage: some View {
        VStack(spacing: 11) {
            HStack {
                Button { review.close() } label: { Label("Back", systemImage: "chevron.left") }
                    .buttonStyle(.link)
                Spacer()
                Button { Task { await review.refresh(model) } } label: {
                    Image(systemName: "arrow.clockwise")
                }.buttonStyle(.plain).help("Refresh pending requests")
                if let count = reviewCount {
                    Text("\(count.value)").fontWeight(.semibold).foregroundStyle(Color.accentColor)
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .background(Color.accentColor.opacity(0.1), in: Capsule())
                        .accessibilityLabel(count.label)
                }
            }
            .overlay { Text("Write Approvals").fontWeight(.semibold).allowsHitTesting(false) }
            decisionWarning
            if let receipt = review.receipt {
                Label(receipt.received ? "Latest feedback · Received" : "Latest feedback · Receipt unconfirmed",
                      systemImage: receipt.received ? "checkmark.circle.fill" : "clock")
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !review.outcome.isEmpty {
                Text(review.outcome).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            } else if review.rows.isEmpty {
                if model.busy == .review { ProgressView().controlSize(.small) }
                else { Text("No changes waiting for approval.").foregroundStyle(.secondary).padding(.vertical) }
            }
            if !review.rows.isEmpty {
                // Keep one editor when new rows make the queue scrollable.
                ScrollViewReader { reader in
                    ScrollView { reviewRows }
                        .scrollBounceBehavior(.basedOnSize)
                        .onChange(of: review.preview?.operationId) { _, selected in
                            if let selected { reader.scrollTo(selected) }
                        }
                }
                .frame(maxHeight: 486)
            }
        }
        .font(.system(size: 13))
        .disabled(!model.canReview)
        .onReceive(model.statusRefreshed) { Task { await review.refreshReceipt(model) } }
        .onExitCommand { if model.busy == nil { review.close() } }
        .task(id: review.rows.map(\.expires).min()) {
            // An expiry and arrival between status polls can leave the same count.
            guard let next = review.rows.map(\.expires).min() else { return }
            do { try await Task.sleep(for: .seconds(max(0, next.timeIntervalSinceNow + 0.1))) }
            catch { return }
            await review.refresh(model, background: true)
        }
    }

    private var reviewRows: some View {
        VStack(spacing: 7) {
            ForEach(review.rows) { row in
                if let item = review.preview, item.operationId == row.id {
                    expandedReview(item)
                } else {
                    Button { Task { await review.select(row.id, model: model) } } label: {
                        HStack(alignment: .top, spacing: 9) {
                            Image(systemName: row.kind.icon(filled: false))
                                .foregroundStyle(.secondary).frame(width: 17)
                            VStack(alignment: .leading, spacing: 3) {
                                HStack {
                                    Text(verbatim: literal(row.title)).fontWeight(.semibold).lineLimit(1)
                                        .truncationMode(.middle)
                                    Spacer(minLength: 3)
                                    deadline(row.expires, full: false)
                                }
                                let action = row.reply ? "Reply" : row.tool.labels.action
                                let text = action + (row.context.isEmpty ? "" : " · " + literal(row.context))
                                Text(verbatim: text).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
                            }
                            Image(systemName: "chevron.right").font(.caption).foregroundStyle(.secondary)
                                .frame(maxHeight: .infinity)
                        }
                        .padding(10).background(.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 11))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help("Open this request")
                }
            }
        }
    }

    private func deadline(_ date: Date, full: Bool) -> some View {
        let time = date.formatted(date: .omitted, time: full ? .standard : .shortened)
        return Text(full ? "Review by \(time)" : time)
            .foregroundStyle(.secondary).font(.system(size: 11)).monospacedDigit()
            .fixedSize().accessibilityLabel("Review by \(time)")
    }

    private func expandedReview(_ item: MessagePreview) -> some View {
        let destination = item.target.destination
        let recipient = item.recipient
        let name = literal(recipient.name)
        let labels = item.request.tool == .write && destination.messageId != nil
            ? MessagePreview.Request.Tool.reply.labels : item.request.tool.labels
        let feedback = review.feedback(for: item)
        let tooLong = (feedback?.wrappedValue.unicodeScalars.count ?? 0) > MessagePreview.feedbackLimit
        return VStack(alignment: .leading, spacing: 10) {
            Button { Task { await review.select(item.operationId, model: model) } } label: {
                HStack(spacing: 7) {
                    Image(systemName: recipient.kind.icon(filled: true)).foregroundStyle(Color.accentColor)
                        .frame(width: 30, height: 30).background(Color.accentColor.opacity(0.1), in: Circle())
                    VStack(alignment: .leading, spacing: 1) {
                        Text(verbatim: name).fontWeight(.semibold).lineLimit(3).truncationMode(.middle)
                            .fixedSize(horizontal: false, vertical: true)
                        Text(labels.action).font(.system(size: 11.5)).foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 0)
                    deadline(item.expires, full: true)
                    Image(systemName: "chevron.down").font(.caption).foregroundStyle(Color.accentColor)
                }.contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(recipient.kind.rawValue.capitalized), \(name), \(labels.action), review by \(item.expires.formatted())")
            .help(name)
            reviewContext(item)
            if !item.message.characters.isEmpty { messageText(item.message) }
            if let images = destination.imagePreviews, !images.isEmpty {
                HStack(spacing: 6) {
                    ForEach(images.indices, id: \.self) { i in
                        Image(images[i].image, scale: 1, label: Text("Image \(i + 1), first frame"))
                            .resizable().scaledToFit().frame(maxWidth: 96, maxHeight: 72)
                    }
                }
            }
            if review.showDetails {
                ScrollView {
                    Text(verbatim: item.details).font(.system(size: 11, design: .monospaced))
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }.frame(height: 148)
            }
            if let feedback {
                FeedbackField(text: feedback, confirm: labels.confirm) { repeating in
                    Task { await review.submitFeedback(item, repeating: repeating, model: model) }
                }
                .id(item.operationId)
            } else {
                Button { review.addFeedback(for: item) } label: {
                    Label("Add feedback", systemImage: "text.bubble")
                }
                .buttonStyle(.link)
            }
            HStack(spacing: 7) {
                Button { review.showDetails.toggle() } label: {
                    HStack(spacing: 3) {
                        Image(systemName: review.showDetails ? "chevron.down" : "chevron.right").font(.caption2)
                        Text("Details").font(.system(size: 12))
                    }.foregroundStyle(.secondary)
                }.buttonStyle(.plain)
                Spacer(minLength: 0)
                Button("Decline", role: .destructive) {
                    Task { await review.decide(item, approve: false, model: model) }
                }
                .disabled(tooLong)
                Button(labels.confirm) {
                    Task { await review.decide(item, approve: true, model: model) }
                }
                .buttonStyle(.borderedProminent)
                .disabled(tooLong)
                .help("Approve this exact change")
            }
        }
        .padding(12)
        .background(Color.accentColor.opacity(0.04), in: RoundedRectangle(cornerRadius: 12))
        .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Color.accentColor.opacity(0.28)) }
    }

    @ViewBuilder private func reviewContext(_ item: MessagePreview) -> some View {
        let destination = item.target.destination
        let action = item.request
        if let excerpt = destination.originalMessage {
            VStack(alignment: .leading, spacing: 3) {
                if let sender = destination.sender {
                    Text(verbatim: literal(sender)).fontWeight(.semibold)
                }
                Text(verbatim: literal(excerpt, multiline: true)).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .font(.system(size: 12))
            .padding(.leading, 9)
            .overlay(alignment: .leading) { Rectangle().fill(Color.accentColor).frame(width: 2) }
        }
        if let emoji = action.emoji { Text(verbatim: literal(emoji)).font(.title2) }
        if action.tool != .edit, let mentions = action.mentions, !mentions.isEmpty {
            let names = mentions.map { "@" + literal($0.name) }.joined(separator: ", ")
            Text(verbatim: "Mentions " + names).font(.system(size: 12)).foregroundStyle(.secondary)
        }
        if destination.existingChat != nil { Text("Use the existing chat with this person.") }
        if let topic = action.topic { Text(verbatim: literal(topic)).fontWeight(.medium) }
        if let name = item.fileName { Text(verbatim: literal(name)).fontWeight(.medium) }
        if let date = destination.currentSendAt { Text("Currently scheduled for \(date.formatted())") }
        if let current = destination.currentText { Text(verbatim: literal(current, multiline: true)).foregroundStyle(.secondary) }
        if action.tool != .cancel, let date = destination.sendAt { Text("Send on \(date.formatted())") }
        if action.requireSelfOnly == true { Text("Only if you are the sole member") }
        if let activity = item.activity, let kind = destination.kind {
            let label = kind.replacingOccurrences(of: "_", with: " ").capitalized
            Text(verbatim: literal(label) + " · " + activity.time.formatted()).foregroundStyle(.secondary)
            if !activity.excerpt.isEmpty {
                Text(verbatim: literal(activity.excerpt, multiline: true)).fixedSize(horizontal: false, vertical: true)
            }
        }
        if let source = destination.source {
            ForEach(source.messages.indices, id: \.self) { index in
                let message = source.messages[index]
                VStack(alignment: .leading) {
                    if let sender = message.sender { Text(verbatim: literal(sender)).fontWeight(.medium) }
                    Text(verbatim: literal(message.excerpt ?? "", multiline: true))
                    ForEach(message.files.indices, id: \.self) { i in Text(verbatim: literal(message.files[i])) }
                }
                .font(.system(size: 12))
            }
        }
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
