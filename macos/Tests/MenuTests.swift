import AppKit
import SwiftUI

@main
enum MenuTests {
    #if NIGHTLY
    static let expectedPort: UInt16 = 40616
    static let clientKey = "teams-nightly"
    #else
    static let expectedPort: UInt16 = 40615
    static let clientKey = "teams"
    #endif

    @MainActor static func testClientSetup() throws {
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let path = #"/Applications/Żółć "Test" 50%/Teams MCP.app/Contents/MacOS/teams-mcp"#
        let binary = URL(fileURLWithPath: path)
        let setup = ClientSetup(executable: binary)
        precondition(!setup.isExpanded && setup.command == path && setup.argument == "stdio")
        setup.isExpanded = true
        setup.copy(.path, to: board)
        precondition(board.string(forType: .string) == path && setup.feedback == "Path copied")
        setup.copy(.json, to: board)
        let json = Data(board.string(forType: .string)!.utf8)
        let config = try JSONSerialization.jsonObject(with: json) as! NSDictionary
        let server: [String: Any] = ["command": binary.path, "args": ["stdio"]]
        precondition(config.isEqual(to: ["mcpServers": [clientKey: server]]))
        precondition(setup.feedback == "JSON copied")
        setup.isExpanded = false
        precondition(setup.feedback.isEmpty)
        setup.http = true
        precondition(setup.url == "http://127.0.0.1:\(expectedPort)/mcp")
        for value in ["", "0", "65536", "1234.5", "+123", "-123", "80 ", "localhost:80"] {
            setup.portText = value
            precondition(setup.url == nil)
        }
        setup.portText = "65535"
        setup.copy(.url, to: board)
        precondition(board.string(forType: .string) == "http://127.0.0.1:65535/mcp")
    }

    /// Keep a loopback port busy for the first start, then release it for the next start.
    static func reservePort() -> (Int32, UInt16) {
        let socket = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        withUnsafeMutablePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { ptr in
                precondition(bind(socket, ptr, length) == 0)
                precondition(listen(socket, 1) == 0)
                precondition(getsockname(socket, ptr, &length) == 0)
            }
        }
        return (socket, UInt16(bigEndian: address.sin_port))
    }

    @MainActor static func testHTTP(_ panel: MenuModel, binary: URL) async {
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let (socket, port) = reservePort()
        let initial = panel.current
        let editing = ClientSetup(executable: binary, status: initial)
        editing.isExpanded = true
        editing.http = true
        editing.portText = String(port)
        await editing.token(.copy, model: panel, to: board)
        let first = board.string(forType: .string)
        await panel.performAction(.http, port: editing.port)
        editing.sync(from: initial, to: panel.current)
        precondition(panel.failedAction == .http && panel.portInUse == port)
        precondition(panel.current.httpPort == expectedPort && editing.port == port)
        Darwin.close(socket)
        await panel.performAction(.http, port: editing.port)
        precondition(panel.current.server == .active && panel.current.httpPort == port)
        let setup = ClientSetup(executable: binary, status: panel.current)
        precondition(setup.http && setup.port == port)
        setup.isExpanded = true
        await setup.token(.copy, model: panel, to: board)
        let original = board.string(forType: .string)
        precondition(original?.count == 64 && original == first && setup.revealedToken == nil)
        precondition(board.types?.contains(.init("org.nspasteboard.ConcealedType")) == true)
        await setup.token(.reveal, model: panel, to: board)
        precondition(setup.revealedToken == original)
        setup.isExpanded = false
        precondition(setup.revealedToken == nil)
        setup.isExpanded = true
        await setup.token(.regenerate, model: panel, to: board)
        precondition(setup.revealedToken == nil)
        await setup.token(.copy, model: panel, to: board)
        let replacement = board.string(forType: .string)
        precondition(replacement?.count == 64 && replacement != original)
        await panel.performAction(.stop)
        precondition(panel.current.server == .inactive && panel.current.httpPort == port)
        await setup.token(.copy, model: panel, to: board)
        precondition(board.string(forType: .string) == replacement)
    }

    @MainActor static func testPermissions(_ model: MenuModel, home: URL) async throws {
        let page = PermissionPage()
        let settings = home.appendingPathComponent("p-work.json")
        let fixture = Data(#"{"browser":"chrome","chats":{"selected":["48:notes"]},"identity":{"user_id":"example","tenant_id":"org"},"mismatch":false}"#.utf8)
        try fixture.write(to: settings)
        await model.prepareForDisplay()
        await page.load(model)
        precondition(page.open && !page.failed && !page.dirty)
        precondition(page.draft.chats == .selected && page.draft.send == .off)
        precondition(page.draft.selectedChats == ["48:notes"])
        await page.choose(.chats, model: model)
        precondition(page.picker?.results.first?.id == "48:notes")
        page.cancelPicker()
        precondition(!page.dirty)
        // A temporary change of mode must not resurrect the saved list over the draft.
        await page.choose(.chats, model: model)
        page.picker?.selected = ["19:alpha@thread.v2"]
        page.finishPicking()
        page.setScope(\.chats, .all)
        await page.choose(.chats, model: model)
        precondition(page.picker?.selected == ["19:alpha@thread.v2"])
        page.cancelPicker()
        await page.load(model)
        await page.choose(.chats, model: model)
        precondition(page.picker?.selected == ["48:notes"])
        page.cancelPicker()
        page.draft.saved = true
        page.draft.activity = .scoped
        await page.save(model)
        precondition(page.saved && page.draft.chats == .selected && !page.dirty)
        let stale = PermissionPage()
        await stale.load(model)
        let (socket, port) = reservePort()
        Darwin.close(socket)
        await model.performAction(.http, port: port)
        precondition(model.current.httpPort == port && model.current.server == .active)
        page.setScope(\.channels, .all)
        page.draft.send = .review
        precondition(!page.enablingSend)
        await page.save(model)
        precondition(page.saved && page.draft.send == .review && !page.dirty)
        let empty = try await model.reviewMessage()
        precondition(empty == nil)
        let staleMessage = try MessagePreview.decode(sampleMessage)!
        let result = try await model.decide(staleMessage, approve: true)
        precondition(result.state == .expired)
        page.draft.send = .direct
        precondition(page.enablingSend)
        await page.save(model)
        precondition(page.saved && page.draft.send == .direct && !page.dirty)
        var selection = ConversationSelection(directory: .chats, selected: ["48:notes"])
        selection.append(sampleChats)
        selection.selected.insert("19:alpha@thread.v2")
        page.picker = selection
        page.finishPicking()
        precondition(page.dirty && page.draft.send == .off)
        page.draft.send = .direct
        precondition(page.enablingSend)
        await page.save(model)
        precondition(page.saved && page.draft.selectedChats == selection.selected && page.draft.send == .direct)
        stale.draft.saved = false
        await stale.save(model)
        precondition(stale.failed && !stale.saved)
        await stale.load(model)
        precondition(stale.draft == page.draft && !stale.failed)
        stale.setScope(\.chats, .all)
        precondition(stale.draft.send == .off)
        stale.draft.send = .direct
        precondition(stale.enablingSend)
        await stale.save(model)
        precondition(stale.draft.send == .direct && !stale.failed)
        await model.performAction(.stop)
        await page.load(model)
        precondition(page.draft == stale.draft)
        page.setScope(\.chats, .none)
        page.setScope(\.channels, .none)
        precondition(!page.draft.canSend && page.draft.send == .off)
        await page.save(model)
        precondition(page.saved && !page.dirty)
        precondition(!FileManager.default.fileExists(atPath: home.appendingPathComponent("p-work.browser").path))
    }

    static let sampleChats = ConversationBatch(items: [
        .init(id: "19:alpha@thread.v2", title: "Platform planning", team: nil, kind: "group"),
        .init(id: "19:ada@unq.gbl.spaces", title: "Ada Example", team: nil, kind: "oneOnOne"),
        .init(id: "19:design@thread.v2", title: "Design review", team: nil, kind: "meeting"),
        .init(id: "19:beta@thread.v2", title: "Release coordination", team: nil, kind: "group"),
        .init(id: "48:notes", title: "Notes", team: nil, kind: "notes"),
        .init(id: "19:ops@thread.v2", title: "Operations", team: nil, kind: "group")
    ], cursor: "more", partial: true)

    @MainActor static func testPicker() async throws {
        let initial = Data(#"{"chats":"none","channels":"none","activity":"none","saved":false,"send":"off","revision":"current"}"#.utf8)
        var slow = false
        let model = MenuModel { arguments, data in
            switch arguments.first {
            case "status": return Data(#"{"server":"active","state":"ready"}"#.utf8)
            case "menu-permissions": return initial
            case "menu-directory":
                if slow { try await Task.sleep(for: .seconds(30)) }
                let query = try JSONDecoder().decode([String:String].self, from: data!)
                precondition(query == ["revision":"current", "directory":"channels"])
                return Data(#"{"items":[{"id":"19:s@thread.tacv2","team":"Platform","title":"General","kind":"channel"}],"partial":false}"#.utf8)
            default: preconditionFailure("Unexpected helper command")
            }
        }
        await model.refresh()
        let page = PermissionPage()
        await page.load(model)
        await page.choose(.channels, model: model)
        page.picker?.search = "plat"
        precondition(page.picker?.results.first?.title == "General")
        page.picker?.search = "https://teams.microsoft.com/l/channel/19%3As%40thread.tacv2/General"
        precondition(page.picker?.results.count == 1 && !page.dirty)
        page.picker?.selected.insert("19:s@thread.tacv2")
        page.finishPicking()
        let changes = page.draft.changes(from: page.original!)
        precondition(changes.selectedChannels == ["19:s@thread.tacv2"] && changes.channels == nil)
        precondition(changes.chats == nil && changes.selectedChats == nil)
        await page.choose(.channels, model: model)
        page.picker?.selected.removeAll()
        page.finishPicking()
        precondition(!page.dirty && page.draft.channels == .none)

        slow = true
        let loading = Task { await page.choose(.channels, model: model) }
        while model.busy == nil { await Task.yield() }
        page.cancelPicker()
        await loading.value
        precondition(page.picker == nil && model.busy == nil && !page.dirty)

        var picker = ConversationSelection(directory: .chats, selected: ["19:missing@thread.v2"])
        picker.append(sampleChats)
        picker.append(sampleChats)
        precondition(picker.results.count == 7 && picker.cursor == "more")
        picker.selectedOnly = true
        precondition(picker.results.map(\.id) == ["19:missing@thread.v2"])
        picker.append(.init(items: [.init(id: "19:missing@thread.v2", title: "Łódź", team: nil, kind: "group")],
                            cursor: nil, partial: false))
        precondition(picker.results.first?.title == "Łódź" && picker.cursor == nil)
        picker.selectedOnly = false
        picker.search = "https://teams.cloud.microsoft/l/message/19:alpha@thread.v2/123?context=chat"
        precondition(picker.results.map(\.id) == ["19:alpha@thread.v2"])
        picker.search = "https://example.com/l/chat/19:alpha@thread.v2/conversations"
        precondition(picker.results.isEmpty)
        for index in 1...100 { picker.setChecked("19:sample\(index)@thread.v2", true) }
        precondition(picker.selected.count == 100)
        picker.setChecked("19:missing@thread.v2", false)
        precondition(picker.selected.count == 99)
    }

    static let queued = Data(#"{"server":"active","state":"ready","pending_messages":2,"last_verified_at":1797424200}"#.utf8)
    static let sampleMessage = Data(#"""
        {
          "operation_id":"proposal-1", "proof":"synthetic-proof", "expires":"2026-12-17T08:31:00.123456789Z",
          "target":{"organization":"Example Studio", "account":{"user_id":"user-a","tenant_id":"org"},
            "destination":{"conversation_id":"19:demo@thread.v2","chat_type":"oneOnOne","message_id":"m1","sender":"Alex Lee",
              "sender_id":"user-b","version":"123","excerpt":"Is the new build ready for testing?",
              "recipients":{"user-a":"Sam Green","user-b":"Alex Lee"}}},
          "request":{"tool":"reply_to_message","text":"Yes, the new build is ready. Could you try the sign-in flow on your Mac?"}
        }
        """#.utf8)

    @MainActor static func testReview() async throws {
        var requests: [String] = []
        var preview = sampleMessage
        var result = "succeeded"
        var decisions: [[String: Any]] = []
        let model = MenuModel { args, input in
            requests.append(args.joined(separator: " "))
            switch args {
            case ["status"]: return queued
            case ["menu-review"]:
                precondition(input == nil)
                return preview
            case ["menu-decision"]:
                let decision = try JSONSerialization.jsonObject(with: input!) as! [String: Any]
                decisions.append(decision)
                if result.isEmpty { throw CocoaError(.fileReadUnknown) }
                return try JSONSerialization.data(withJSONObject: ["state":result])
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.prepareForDisplay()
        precondition(model.current.pendingMessages == 2 && requests == ["status"])
        let page = MessageReviewPage()
        await page.load(model)
        guard let first = page.preview else {
            preconditionFailure("Expected a message preview with fractional seconds. \(page.outcome)")
        }
        precondition(first.recipient == .init(kind: .person, name: "Alex Lee"))
        precondition(String(first.message.characters) == first.request.text)
        precondition(abs(first.expires.timeIntervalSince1970 - 1_797_496_260.123456789) < 0.001)
        page.expanded = true
        page.close()
        precondition(!page.expanded)
        await page.decide(first, approve: true, model: model)
        precondition(!page.open && page.preview == nil && decisions.isEmpty)
        await page.load(model)
        page.expanded = true
        await page.decide(first, approve: true, model: model)
        precondition(!page.expanded)
        await page.decide(first, approve: true, model: model)
        precondition(requests == ["status", "menu-review", "menu-review", "menu-decision", "status"])
        precondition(decisions.count == 1 && decisions[0]["proof"] as? String == "synthetic-proof")
        precondition(decisions[0]["operation_id"] as? String == "proposal-1" && decisions[0]["approve"] as? Bool == true)
        precondition(page.preview == nil && page.outcome == DecisionResult.State.succeeded.explanation)
        result = "rejected"
        preview = Data(String(decoding: sampleMessage, as: UTF8.self)
            .replacingOccurrences(of: "proposal-1", with: "proposal-2")
            .replacingOccurrences(of: ".123456789Z", with: "Z").utf8)
        await page.load(model)
        precondition(page.preview?.expires.timeIntervalSince1970 == 1_797_496_260)
        await page.decide(first, approve: true, model: model)
        precondition(page.preview?.operationId == "proposal-2" && decisions.count == 1)
        await page.decide(page.preview!, approve: false, model: model)
        precondition(decisions.count == 2 && decisions[1]["approve"] as? Bool == false)
        precondition(page.outcome == DecisionResult.State.rejected.explanation)
        for state in [DecisionResult.State.expired, .changed, .unknown, .failed] {
            result = state.rawValue
            await page.load(model)
            await page.decide(page.preview!, approve: true, model: model)
            precondition(page.preview == nil && page.outcome == state.explanation)
        }
        result = ""
        await page.load(model)
        await page.decide(page.preview!, approve: true, model: model)
        precondition(page.outcome == DecisionResult.State.unknown.explanation)
        preview = Data("null".utf8)
        await page.load(model)
        precondition(page.preview == nil && model.current.pendingMessages == nil)
        let sample = String(decoding: sampleMessage, as: UTF8.self)
        for invalid in ["{}", "malformed",
                        sample.replacingOccurrences(of: "2026-12-17T08:31:00.123456789Z", with: "08:31:00.123456789"),
                        sample.replacingOccurrences(of: "reply_to_message", with: "delete_message")] {
            preview = Data(invalid.utf8)
            await page.load(model)
            precondition(page.preview == nil && !page.outcome.isEmpty)
        }
        preview = try channelPreview()
        await page.load(model)
        precondition(page.preview?.target.destination.imagePreviews?.first?.image.width == 2)
        precondition(page.preview?.recipient == .init(kind: .channel, name: "Design › Product"))
        precondition(String(page.preview!.message.characters) == "Update\nPlease review the new colours.")
        page.close()
        preview = try groupPreview()
        await page.load(model)
        precondition(page.preview?.recipient == .init(kind: .group, name: "Product design"))
        page.expanded = true
        let full = String(page.preview!.message.characters)
        precondition(full == groupText)
        page.expanded = false
        precondition(String(page.preview!.message.characters) == full)
        page.close()
        preview = try groupPreview(topic: "")
        await page.load(model)
        precondition(page.preview?.recipient == .init(kind: .group, name: "Alex Lee"))
        page.close()
        preview = try channelPreview(rgb: "AQI=")
        await page.load(model)
        precondition(page.preview == nil)
        preview = try channelPreview(omitPreview: true)
        await page.load(model)
        precondition(page.preview == nil)
    }

    static let groupText = """
        Thanks for the feedback on the new layout. I’ve updated the navigation so you can switch between chats without losing your place.

        Could you try the latest build on your Mac and let me know if you can see the full message when you expand it?
        """

    static func groupPreview(topic: String = "Product design") throws -> Data {
        // A named group can have only one other member.
        let destination: [String: Any] = ["conversation_id":"19:group@thread.v2", "chat_type":"group",
            "topic":topic, "recipients":["user-a":"Sam Green", "user-b":"Alex Lee"]]
        let target: [String: Any] = ["organization":"Example Studio", "account":["user_id":"user-a","tenant_id":"org"],
                                     "destination":destination]
        return try JSONSerialization.data(withJSONObject: ["operation_id":"group","proof":"test",
            "expires":"2026-12-17T08:31:00Z","target":target,"request":["tool":"write_message","text":groupText]])
    }

    static func channelPreview(rgb: String = "/wAAAP8A", omitPreview: Bool = false, long: Bool = false) throws -> Data {
        var dest: [String: Any] = ["conversation_id":"19:demo@thread.tacv2","team":"Design","channel":"Product",
                                   "recipients":["user-a":"Sam Green","user-b":"Alex Lee","user-c":NSNull()]]
        if !omitPreview {
            dest["image_previews"] = [["width":2,"height":1,"rgb":rgb,"sha256":String(repeating:"a", count:64)]]
        }
        let target: [String:Any] = ["organization":"Example Studio","account":["user_id":"user-a","tenant_id":"org"],
                                     "destination":dest]
        let request: [String:Any] = ["tool":"post_to_channel","subject":"Update","images":[["mime_type":"image/png"]],
                                      "text": long ? String(repeating:"Long text\n", count:80) : "Please review the new colours.",
                                      "mentions":[["user_id":"user-b","name":"Alex Lee"]]]
        return try JSONSerialization.data(withJSONObject: ["operation_id":"post","proof":"test",
            "expires":"2026-12-17T08:31:00Z","target":target,"request":request])
    }

    @MainActor static func testSessionChecks() async {
        let cases: [(String, String, String, Action?)] = [
            ("degraded", "offline", "Some Teams features are unavailable", .verify),
            ("identity_unverified", "identity_unverified", "Couldn’t verify your Teams account", .verify),
            ("offline", "request_timeout", "Teams is temporarily unreachable", .verify),
            ("login_required", "login_required", "Sign-in required", .login),
            ("identity_mismatch", "identity_mismatch", "Account mismatch", nil)
        ]
        for server in ["active", "inactive"] {
            for (state, reason, message, action) in cases {
                let model = MenuModel { arguments, _ in
                    if arguments == ["status"] {
                        return Data(#"{"server":"\#(server)","state":"unverified","last_verified_at":1797424200}"#.utf8)
                    }
                    precondition(arguments == ["verify", "--menu"])
                    return Data(#"{"server":"\#(server)","state":"\#(state)","last_error":"\#(reason)"}"#.utf8)
                }
                await model.prepareForDisplay()
                precondition(model.sessionPresentation.0 == "Unverified" && model.current.action == .verify)
                await model.performAction(.verify)
                let shown = model.sessionPresentation
                precondition(shown.0 == message || shown.2 == message)
                precondition(model.current.lastError == reason && model.current.action == action)
            }
        }
    }

    @MainActor static func main() async throws {
        await testSessionChecks()
        try testClientSetup()
        try await testPicker()
        try await testReview()
        let active = Data(#"{"server":"active","state":"ready","last_verified_at":1797424200}"#.utf8)
        let first = Data(#"{"server":"active","state":"login_required","last_verified_at":null}"#.utf8)
        let inactive = Data(#"{"server":"inactive","state":"login_required"}"#.utf8)
        let unverified = Data(#"{"server":"inactive","state":"unverified"}"#.utf8)
        let verified = Data(#"{"server":"inactive","state":"unverified","last_verified_at":1797424200}"#.utf8)
        var calls: [String] = []
        var reply = active
        var fail = false
        let model = MenuModel { arguments, _ in
            let command = arguments.joined(separator: " ")
            calls.append(command)
            if fail && command != "status" { throw CocoaError(.executableLoad) }
            return reply
        }
        await model.prepareForDisplay()
        precondition(calls == ["status"])
        precondition(model.current.server == .active && model.current.action == .verify)
        precondition(model.current.lastVerifiedAt?.timeIntervalSince1970 == 1797424200)
        await model.performAction(.start)
        await model.performAction(.login)
        await model.performAction(.verify)
        try await model.stopServer()
        precondition(calls == ["status", "verify --menu", "stop"])
        reply = unverified
        await model.prepareForDisplay()
        precondition(model.current.lastVerifiedAt == nil)
        reply = verified
        await model.performAction(.verify)
        let checked = model.current
        precondition(checked.lastVerifiedAt?.timeIntervalSince1970 == 1797424200)
        await model.prepareForDisplay()
        precondition(model.current == checked)
        let restarted = MenuModel { _, _ in verified }
        await restarted.prepareForDisplay()
        precondition(restarted.current == checked)
        var pending: CheckedContinuation<Data, Never>?
        let slow = MenuModel { _, _ in
            precondition(pending == nil)
            return await withCheckedContinuation { pending = $0 }
        }
        let refresh = Task { await slow.refresh() }
        while pending == nil { await Task.yield() }
        Task { pending?.resume(returning: verified) }
        await slow.prepareForDisplay()
        precondition(slow.current == checked && !slow.refreshing)
        await refresh.value
        // The CLI can log out and change accounts between two openings.
        reply = unverified
        await model.prepareForDisplay()
        precondition(model.current.state == .unverified && model.current.lastVerifiedAt == nil)
        fail = true
        await model.performAction(.verify)
        await model.refresh()
        precondition(model.current.lastVerifiedAt == nil)
        precondition(model.current.action == .verify && model.failedAction == .verify)
        do {
            try await model.stopServer()
            preconditionFailure("An unconfirmed shutdown must reach the menu")
        } catch {
            precondition(!model.stopping)
        }
        await model.prepareForDisplay()
        precondition(model.failedAction == nil)
        await model.performAction(.verify)
        precondition(model.current.action == .verify)
        let count = calls.count
        await model.performAction(.login)
        precondition(calls.count == count)
        fail = false
        reply = verified
        await model.performAction(.verify)
        precondition(calls.last == "verify --menu")
        precondition(model.current.lastVerifiedAt != nil)
        fail = true
        await model.performAction(.start)
        precondition(model.failedAction == .start && model.current == checked)
        fail = false
        reply = first
        await model.performAction(.start)
        precondition(calls.suffix(2) == ["menu-server", "status"])
        precondition(model.failedAction == nil && model.current.server == .active)
        precondition(model.current.action == .login && model.current.lastVerifiedAt == nil)
        await model.performAction(.login)
        precondition(calls.suffix(2) == ["login", "status"])
        reply = inactive
        await model.refresh()
        precondition(model.current.server == .inactive && model.current.action == .login)
        try await model.stopServer()
        precondition(calls.last == "stop")
        for invalid in ["[]", "malformed"] {
            reply = active
            await model.refresh()
            reply = Data(invalid.utf8)
            await model.refresh()
            precondition(model.current == .unavailable && model.current.action == nil)
        }
        let failedProbe = MenuModel { _, _ in throw CocoaError(.fileReadUnknown) }
        await failedProbe.refresh()
        precondition(failedProbe.current == .unavailable)
        for state in [Session.identityMismatch, .authenticating] {
            let item = SessionStatus(server: .active, state: state, lastVerifiedAt: nil)
            precondition(item.action == nil)
        }
        if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--helper" {
            let home = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            defer { try? FileManager.default.removeItem(at: home) }
            let result = setenv("TEAMS_MCP_HOME", home.path, 1)
            precondition(result == 0)
            let helper = Helper(executable: URL(fileURLWithPath: CommandLine.arguments[2]))
            let panel = MenuModel(request: helper.run)
            await panel.prepareForDisplay()
            precondition(panel.current.server == .inactive)
            let stopped = try SessionStatus.decode(await helper.run(["verify", "--menu"], input: nil))
            precondition(stopped.state == .loginRequired && stopped.lastError == "login_required")
            for _ in 0..<2 {
                await panel.performAction(.start)
                precondition(panel.current.server == .active && panel.current.state == .loginRequired)
                await panel.prepareForDisplay()
                let live = try SessionStatus.decode(await helper.run(["verify", "--menu"], input: nil))
                precondition(live.server == .active && live.action == .login)
                precondition(panel.current.server == .active)
                try await panel.stopServer()
                await panel.refresh()
                precondition(panel.current.server == .inactive)
            }
            await testHTTP(panel, binary: helper.executable)
            try await testPermissions(panel, home: home)
            // Block launch in the disposable profile even on a Mac with Chrome.
            let browser = home.appendingPathComponent("p-work.browser")
            try FileManager.default.createDirectory(at: browser, withIntermediateDirectories: false,
                                                    attributes: [.posixPermissions: 0o700])
            try FileManager.default.createSymbolicLink(atPath: browser.appendingPathComponent("SingletonLock").path,
                                                       withDestinationPath: "synthetic-lock")
            for server in [Server.inactive, .active] {
                if server == .active { await panel.performAction(.start) }
                await panel.refresh()
                precondition(panel.current.state == .unverified)
                await panel.performAction(.verify)
                precondition(panel.current.server == server && panel.current.state == .offline)
                precondition(["browser_in_use", "browser_unavailable"].contains(panel.current.lastError ?? ""))
                precondition(panel.sessionPresentation.2 == "Teams is temporarily unreachable")
                precondition(panel.current.action == .verify)
            }
            await panel.performAction(.stop)
        }
        if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--demo" {
            let folder = URL(fileURLWithPath: CommandLine.arguments[2])
            _ = NSApplication.shared
            NSApp.setActivationPolicy(.accessory)
            let binary = URL(fileURLWithPath: "/Applications/Teams MCP.app/Contents/MacOS/teams-mcp")
            var reviewHeights: [String: CGFloat] = [:]
            for (name, data, expanded) in [
                ("queued", queued, false), ("review", queued, false), ("review-long", queued, false),
                ("review-long-expanded", queued, false), ("review-image", queued, false),
                ("review-group", queued, false), ("review-group-expanded", queued, false),
                ("permissions-picker", active, false),
                ("permissions-review", active, false), ("permissions", active, false), ("permissions-custom", active, false),
                ("permissions-enable", active, false), ("permissions-empty", active, false),
                ("login", first, false), ("inactive", inactive, false),
                ("unverified", unverified, false), ("verified", verified, false),
                ("mismatch", Data(#"{"server":"active","state":"identity_mismatch"}"#.utf8), false),
                ("active", active, false), ("setup", verified, true), ("setup-active", active, true),
                ("http", Data(#"{"server":"active","http_port":40615,"state":"ready","last_verified_at":1797424200}"#.utf8), true),
                ("http-start", Data(#"{"server":"inactive","http_port":40615,"state":"unverified","last_verified_at":1797424200}"#.utf8), true),
                ("setup-unavailable", Data(#"{"server":"unavailable"}"#.utf8), true)
            ] {
                reply = data
                await model.refresh()
                let setup = ClientSetup(executable: binary, status: model.current)
                setup.isExpanded = expanded
                let page = PermissionPage()
                if name.hasPrefix("permissions") {
                    let state = switch name {
                    case "permissions-picker":
                        #"{"chats":"selected","selected_chats":["19:alpha@thread.v2","19:design@thread.v2"],"channels":"none","activity":"none","saved":false,"send":"off","revision":"demo"}"#
                    case "permissions-custom":
                        #"{"chats":"selected","selected_chats":["48:notes"],"channels":"selected","selected_channels":["19:s@thread.tacv2"],"activity":"including_general","saved":false,"send":"custom","revision":"demo"}"#
                    case "permissions-empty":
                        #"{"chats":"none","channels":"none","activity":"none","saved":false,"send":"off","revision":"demo"}"#
                    default:
                        #"{"chats":"all","channels":"all","activity":"scoped","saved":false,"send":"off","revision":"demo"}"#
                    }
                    reply = Data(state.utf8)
                    await page.load(model)
                    if name == "permissions-picker" {
                        page.picker = ConversationSelection(directory: .chats, selected: page.draft.selectedChats!)
                        page.picker?.append(sampleChats)
                    }
                    if name == "permissions-review" { page.draft.send = .review }
                    if name == "permissions-enable" { page.draft.send = .direct }
                }
                let review = MessageReviewPage()
                if name.hasPrefix("review") {
                    if name.hasPrefix("review-group") {
                        reply = try groupPreview()
                    } else if name == "review" {
                        reply = sampleMessage
                    } else {
                        reply = try channelPreview(long: name.hasPrefix("review-long"))
                    }
                    await review.load(model)
                    precondition(review.preview != nil)
                    review.expanded = name.hasSuffix("-expanded")
                }
                let panel = Panel(model: model, setup: setup, permissions: page, review: review, quit: {})
                if review.open {
                    reviewHeights[name] = NSHostingView(rootView: panel).fittingSize.height
                }
                try save(panel, at: folder.appendingPathComponent(name + ".png"), appearance: .aqua)
                try save(panel, at: folder.appendingPathComponent(name + "-dark.png"), appearance: .darkAqua)
            }
            precondition(reviewHeights["review"]! < reviewHeights["review-group"]!)
            for name in ["review-group", "review-long"] {
                let expanded = reviewHeights[name + "-expanded"]!
                precondition(reviewHeights[name]! < expanded && expanded < 500)
            }
        }
        print("Menu bar tests passed")
    }

    /// Render only the native panel with synthetic states, never the desktop or a real account.
    @MainActor static func save(_ panel: Panel, at url: URL, appearance: NSAppearance.Name) throws {
        let style: ColorScheme = appearance == .darkAqua ? .dark : .light
        let view = NSHostingView(rootView: panel
            .fixedSize()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(\.controlActiveState, .key)
            .environment(\.colorScheme, style))
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: view.fittingSize),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: appearance)
        window.contentView = view
        view.layoutSubtreeIfNeeded()
        let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
        view.cacheDisplay(in: view.bounds, to: bitmap)
        try bitmap.representation(using: .png, properties: [:])!.write(to: url)
    }
}
