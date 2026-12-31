import AppKit
import Combine
import SwiftUI

@main
enum MenuTests {
    #if NIGHTLY
    static let expectedPort: UInt16 = 40616
    #else
    static let expectedPort: UInt16 = 40615
    #endif

    @MainActor static func testClientSetup() throws {
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let setup = ClientSetup()
        precondition(!setup.isExpanded)
        precondition(setup.url == "http://127.0.0.1:\(expectedPort)/mcp")
        for value in ["", "0", "65536", "1234.5", "+123", "-123", "80 ", "localhost:80"] {
            setup.portText = value
            precondition(setup.url == nil)
        }
        setup.portText = "65535"
        setup.copyURL(to: board)
        precondition(board.string(forType: .string) == "http://127.0.0.1:65535/mcp")
        setup.isExpanded = true
        setup.sync(from: .unavailable, to: .unavailable)
        precondition(!setup.isExpanded && setup.port == expectedPort)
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

    @MainActor static func testHTTP(_ panel: MenuModel) async {
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let (socket, port) = reservePort()
        let initial = panel.current
        let editing = ClientSetup(status: initial)
        editing.isExpanded = true
        editing.portText = String(port)
        await editing.token(.copy, model: panel, to: board)
        let first = board.string(forType: .string)
        await panel.performAction(.http, port: editing.port)
        editing.sync(from: initial, to: panel.current)
        await panel.prepareForDisplay()
        precondition(panel.startup == .failed && panel.startError == .portInUse && panel.attemptedPort == port)
        precondition(panel.current.httpPort == expectedPort && editing.port == port)
        precondition(panel.current.startOnLaunch != true)
        let reopened = ClientSetup(model: panel)
        precondition(reopened.port == port)
        Darwin.close(socket)
        await panel.performAction(.http, port: editing.port)
        precondition(panel.current.server == .active && panel.current.httpPort == port && panel.urlChanged)
        let setup = ClientSetup(status: panel.current)
        precondition(setup.port == port && panel.current.startOnLaunch == true)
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
        precondition(panel.current.server == .inactive && panel.current.httpPort == port && panel.current.startOnLaunch != true)
        await setup.token(.copy, model: panel, to: board)
        precondition(board.string(forType: .string) == replacement)
    }

    static let sampleChats = ConversationBatch(items: [
        .init(id: "19:alpha@thread.v2", title: "Platform planning", team: nil, kind: "group"),
        .init(id: "19:ada@unq.gbl.spaces", title: "Ada Example", team: nil, kind: "oneOnOne"),
        .init(id: "19:design@thread.v2", title: "Design review", team: nil, kind: "meeting"),
        .init(id: "19:beta@thread.v2", title: "Release coordination", team: nil, kind: "group"),
        .init(id: "48:notes", title: "Notes", team: nil, kind: "notes"),
        .init(id: "19:ops@thread.v2", title: "Operations", team: nil, kind: "group")
    ], cursor: "more", partial: true)

    static func testPermissionWarnings() throws {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let snapshot = Data(#"""
        {"revision":"1","chats":"all","channels":"all","send_chats":"none","send_channels":"none",
         "activity":"none","saved":false,
         "grants":[{"permission":"forward","conversation_id":"19:alpha@thread.v2"},
                   {"permission":"schedule","conversation_id":"19:alpha@thread.v2"}],
         "review_exceptions":["add_reaction","reply","new_channel_post","forward","upload","schedule","create_chat"],
         "active_review_groups":["schedule"]}
        """#.utf8)
        let menu = try decoder.decode(MenuPermissions.self, from: snapshot)
        let chat = "19:alpha@thread.v2"
        let other = "19:other@thread.v2"
        precondition(menu.automaticActions(for: .init(permission: "react", conversationId: chat)) == ["Add reactions"])
        precondition(menu.automaticActions(for: .init(permission: "delete", conversationId: chat)).isEmpty)
        precondition(menu.automaticActions(for: .init(permission: "upload", conversationId: chat)).isEmpty)
        precondition(menu.automaticActions(for: .init(permission: "create_chat")) == ["Create chats"])
        precondition(menu.automaticActions(for: .init(permission: "schedule", conversationId: other)) == ["Cancel scheduled messages"])
        let newlyAllowed = ["Chat replies", "Forward messages", "Create and edit scheduled messages"]
        precondition(menu.automaticWithSend(in: .chats, id: chat) == newlyAllowed)
        precondition(menu.automaticWithSend(in: .chats) == newlyAllowed)
        precondition(menu.automaticWithSend(in: .chats, id: other) == ["Chat replies"])
        precondition(menu.automaticWithSend(in: .channels) == ["New channel posts", "Channel replies"])
    }

    @MainActor static func testPicker() async throws {
        var stored: [String: Any] = ["revision": "1", "chats": "all", "send_chats": "none",
            "channels": "none", "send_channels": "none", "activity": "none", "grants": [],
            "saved": false, "review_exceptions": [], "active_review_groups": []]
        var edits = 0
        var fail = false
        let model = MenuModel { arguments, data in
            switch arguments.first {
            case "menu-status": return Data(#"{"server":"active","state":"degraded","verified":true}"#.utf8)
            case "menu-permissions":
                let update = try JSONSerialization.jsonObject(with: data!) as! [String: Any]
                if let revision = update["revision"] as? String {
                    precondition(revision == stored["revision"] as! String)
                    if fail { throw CocoaError(.fileWriteUnknown) }
                    edits += 1
                    stored.merge(update) { _, value in value }
                    stored["revision"] = String(edits + 1)
                }
                return try JSONSerialization.data(withJSONObject: stored)
            case "menu-directory":
                let request = try JSONSerialization.jsonObject(with: data!) as! [String: Any]
                precondition(request["directory"] as? String == "chats")
                return Data(#"{"items":[{"id":"19:alpha@thread.v2","kind":"group","title":"Alpha"}],"partial":false}"#.utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        precondition(model.current.canEdit)
        let page = PermissionPage()
        await page.load(model)
        precondition(page.original?.revision == "1", "Load the verified owner's review choices")
        await page.choose(.chats, model: model)
        precondition(page.original?.chats == .all && edits == 0)
        let id = "19:alpha@thread.v2"
        page.picker?.search = "https://teams.microsoft.com/l/message/19%3Aalpha%40thread.v2/123"
        precondition(page.picker?.results.first?.id == id)
        await page.check(id, true, model: model)
        precondition(page.original?.chats == .selected([id]) && edits == 1)
        await page.check(id, false, model: model)
        precondition(page.original?.chats == .off && edits == 2)
        page.cancelPicker()
        precondition(page.original?.reviewExceptions.isEmpty == true && edits == 2)
        await page.apply(page.original!.changing(.addReaction, enabled: true), model: model)
        precondition(page.original?.reviewExceptions == [.addReaction] && edits == 3)
        precondition(stored["review_exceptions"] as? [String] == ["add_reaction"])
        precondition(stored["confirmed"] == nil && stored["skip_review"] == nil)
        fail = true
        await page.apply(page.original!.changing(.removeReaction, enabled: true), model: model)
        precondition(page.failed && page.original?.reviewExceptions == [.addReaction] && edits == 3)
        fail = false
        await page.apply(.init(reviewExceptions: []), model: model)
        precondition(page.original?.reviewExceptions.isEmpty == true && edits == 4)
        let ids = Set((0..<145).map { "19:\($0)@thread.v2" })
        let picker = ConversationSelection(directory: .chats, selected: ids)
        precondition(picker.results.count == 145)
        precondition(ConversationSelection.linkID("https://evil.example/l/chat/foo") == nil)
    }

    static let unverifiedSignIn = Data(#"{"server":"active","state":"unverified","last_verified_at":1797424200}"#.utf8)
    static let emptyQueue = Data(#"{"server":"active","state":"ready","verified":true}"#.utf8)
    static let onePendingRequest = Data(#"{"server":"active","state":"ready","verified":true,"pending_messages":1}"#.utf8)
    static let queued = Data(#"{"server":"active","state":"ready","verified":true,"pending_messages":2,"last_verified_at":1797424200}"#.utf8)

    @MainActor static func checkIcon(_ button: NSButton, ready: Bool, pending: Bool) {
        let detail = button.toolTip ?? "Missing status tooltip"
        guard let icon = button.image, icon.isTemplate else { preconditionFailure(detail) }

        // Sample the template's opacity, independent of the menu bar tint.
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 22, pixelsHigh: 20,
                                      bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                      colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        icon.draw(in: NSRect(x: 0, y: 0, width: 22, height: 20))
        NSGraphicsContext.restoreGraphicsState()
        func ink(_ x: Int, _ y: Int) -> Bool {
            bitmap.colorAt(x: x, y: y)!.alphaComponent > 0.5
        }
        precondition(ink(14, 11) == ready, "Front bubble fill — \(detail)")
        precondition(ink(17, 3) == pending, "Pending dot — \(detail)")
        if pending {
            precondition(!ink(17, 8), "The dot needs a gap around it")
        }
        // Nightly reverses the rear bubble's tint inside the crescent.
        #if NIGHTLY
        precondition(ink(3, 6) != ready, "Nightly crescent — \(detail)")
        #else
        precondition(ink(3, 6) == ready, "Plain rear bubble — \(detail)")
        #endif
    }

    @MainActor static func testMenuIndicator() throws {
        let button = NSButton()
        func check(_ input: Data, ready: Bool, pending: Bool, _ detail: String) throws {
            MenuIndicator(try SessionStatus.decode(input)).display(on: button)
            precondition(button.toolTip == "\(Installation.name) — \(detail)", detail)
            precondition(button.accessibilityLabel() == button.toolTip)
            checkIcon(button, ready: ready, pending: pending)
        }
        try check(queued, ready: true, pending: true, "Ready, 2 pending requests")
        try check(Data(#"{"server":"unavailable"}"#.utf8),
                  ready: false, pending: false, "Local status unavailable")
        try check(Data(#"{"server":"inactive","state":"login_required"}"#.utf8),
                  ready: false, pending: false, "Server stopped, no pending requests")
        try check(Data(#"{"server":"active","owner_only":true,"state":"ready","verified":true}"#.utf8),
                  ready: false, pending: false, "Server stopped, no pending requests")
        try check(unverifiedSignIn, ready: false, pending: false, "Not ready, no pending requests. Choose Retry.")
        try check(Data(#"{"server":"active","state":"offline","resuming":true}"#.utf8),
                  ready: false, pending: false, "Not ready, no pending requests. Connecting.")
        try check(Data(#"{"server":"active","state":"degraded","pending_messages":1}"#.utf8),
                  ready: false, pending: true, "Not ready, 1 pending request. Choose Retry.")
        try check(Data(#"{"server":"active","state":"degraded","verified":true}"#.utf8),
                  ready: true, pending: false, "Ready, no pending requests")
        try check(onePendingRequest, ready: true, pending: true, "Ready, 1 pending request")
    }

    @MainActor static func waitFor(_ condition: () -> Bool, line: UInt = #line) async {
        let deadline = ContinuousClock.now + .seconds(2)
        while !condition() {
            precondition(ContinuousClock.now < deadline, "Menu update timed out", line: line)
            await Task.yield()
        }
    }

    @MainActor static func testAutomaticStatus() async {
        let button = NSButton()
        let workspace = NotificationCenter()
        var interval: TimeInterval = 0
        let ticks = PassthroughSubject<Void, Never>()
        let stopped = Data(#"{"server":"inactive","state":"login_required"}"#.utf8)
        var reply = stopped
        let model = MenuModel { arguments, input in
            precondition(arguments == ["menu-status"] && input == nil)
            return reply
        }
        let monitor = MenuStatusMonitor(model: model, button: button, workspace: workspace,
                                        network: Empty().eraseToAnyPublisher()) { seconds in
            interval = seconds
            return ticks.eraseToAnyPublisher()
        }
        await waitFor { interval == 15 && button.toolTip?.contains("Server stopped") == true }
        checkIcon(button, ready: false, pending: false)
        reply = unverifiedSignIn
        ticks.send()
        await waitFor { interval == 5 && button.toolTip?.contains("Retry") == true }
        checkIcon(button, ready: false, pending: false)
        precondition(!model.canReview)
        reply = queued
        workspace.post(name: NSWorkspace.didWakeNotification, object: nil)
        await waitFor { button.toolTip?.contains("2 pending requests") == true }
        checkIcon(button, ready: true, pending: true)
        precondition(interval == 5 && model.current.pendingMessages == 2)
        reply = onePendingRequest
        ticks.send()
        await waitFor { button.toolTip?.contains("1 pending request") == true }
        checkIcon(button, ready: true, pending: true)
        monitor.panelOpen = true
        precondition(interval == 2 && model.current.pendingMessages == 1)
        reply = Data(#"{"server":"active","state":"identity_unverified","pending_messages":1}"#.utf8)
        ticks.send()
        await waitFor { button.toolTip?.contains("1 pending request. Choose Retry.") == true }
        precondition(!model.canReview)
        reply = queued
        ticks.send()
        await waitFor { button.toolTip?.contains("Ready, 2 pending requests") == true }
        precondition(model.canReview)
        monitor.panelOpen = false
        precondition(interval == 5)
        reply = Data("invalid".utf8)
        ticks.send()
        await waitFor { button.toolTip == "\(Installation.name) — Local status unavailable" }
        checkIcon(button, ready: false, pending: false)
        precondition(model.current.pendingMessages == nil && interval == 5)
        reply = queued
        ticks.send()
        await waitFor { button.toolTip?.contains("2 pending requests") == true }
        reply = emptyQueue
        ticks.send()
        await waitFor { button.toolTip == "\(Installation.name) — Ready, no pending requests" }
        checkIcon(button, ready: true, pending: false)
        reply = stopped
        ticks.send()
        await waitFor { interval == 15 }
        withExtendedLifetime(monitor) {}
    }

    @MainActor static func testSilentResume() async {
        let workspace = NotificationCenter()
        let network = PassthroughSubject<Bool, Never>()
        let ticks = PassthroughSubject<Void, Never>()
        var snapshot = #"{"server":"inactive","state":"unverified"}"#
        var attempts = 0, setups = 0, probes = 0
        var pending: CheckedContinuation<Data, Never>?
        let model = MenuModel { arguments, _ in
            switch arguments {
            case ["menu-status"]:
                probes += 1
                return Data(snapshot.utf8)
            case ["menu-setup"]:
                setups += 1
                snapshot = #"{"server":"active","owner_only":true,"state":"unverified"}"#
                return Data()
            case ["menu-stop"]:
                return await withCheckedContinuation { pending = $0 }
            case ["menu-resume"]:
                attempts += 1
                return await withCheckedContinuation { pending = $0 }
            default: preconditionFailure("Unexpected command during silent resume")
            }
        }
        let monitor = MenuStatusMonitor(model: model, button: NSButton(), workspace: workspace,
                                        network: network.eraseToAnyPublisher()) { _ in ticks.eraseToAnyPublisher() }
        await waitFor { pending != nil }
        precondition(!monitor.panelOpen && setups == 1 && attempts == 1)
        monitor.panelOpen = true
        await model.prepareForDisplay()
        precondition(model.busy == .verify && model.current.server == .inactive)
        precondition(model.sessionPresentation.0 == "Connecting…")
        network.send(true)
        network.send(false)
        network.send(true)
        snapshot = #"{"server":"active","owner_only":true,"state":"offline","last_error":"request_timeout"}"#
        pending?.resume(returning: Data())
        pending = nil
        // Connectivity returned after this attempt began. Retry once after its timeout.
        await waitFor { pending != nil && attempts == 2 }
        network.send(true)
        // A second transition does not justify another attempt once offline again.
        network.send(false)
        network.send(true)
        network.send(false)
        pending?.resume(returning: Data())
        pending = nil
        await waitFor { model.busy == nil }
        await model.prepareForDisplay()
        await model.refresh()
        let before = probes
        ticks.send()
        await waitFor { probes > before && !model.refreshing }
        workspace.post(name: NSWorkspace.didWakeNotification, object: nil)
        await waitFor { probes > before + 1 && !model.refreshing }
        precondition(model.current.action == .verify && attempts == 2)
        precondition(model.sessionPresentation.0 == "Couldn't connect")

        // An offline server can be stopped just as the network comes back.
        snapshot = #"{"server":"active","http_port":40615,"state":"offline","last_error":"offline"}"#
        await model.refresh()
        let stop = Task { await model.performAction(.stop) }
        await waitFor { pending != nil }
        network.send(true)
        network.send(true)
        snapshot = #"{"server":"active","owner_only":true,"state":"offline","last_error":"offline"}"#
        pending?.resume(returning: Data())
        pending = nil
        await stop.value
        await waitFor { pending != nil }
        // Successful verification consumes the pending recovery.
        network.send(false)
        network.send(true)
        snapshot = #"{"server":"active","owner_only":true,"state":"ready","verified":true}"#
        pending?.resume(returning: Data())
        pending = nil
        await waitFor { model.busy == nil && model.current.canEdit }
        await model.refresh()
        precondition(attempts == 3 && pending == nil)
        precondition(model.current.server == .inactive && !model.current.isReady)
        precondition(model.sessionPresentation.0 == "Signed in" && model.current.action == nil)
        // A client may already be rechecking a verified session. The last
        // successful result stays visible until this check actually fails.
        snapshot = #"{"server":"active","http_port":40615,"state":"ready","verified":true,"resuming":true}"#
        let beforeRecovery = probes
        network.send(false)
        network.send(true)
        await waitFor { probes > beforeRecovery && !model.refreshing }
        precondition(model.sessionPresentation.0 == "Signed in" && model.current.isReady)
        precondition(model.current.action == nil && attempts == 3)
        // A client-owned attempt failed after the network returned. The next
        // local snapshot completes the pending retry without a new path event.
        snapshot = #"{"server":"active","http_port":40615,"state":"offline","last_error":"offline"}"#
        ticks.send()
        await waitFor { pending != nil }
        snapshot = #"{"server":"active","http_port":40615,"state":"login_required"}"#
        pending?.resume(returning: Data())
        pending = nil
        await waitFor { model.busy == nil && model.current.action == .login }
        let last = probes
        network.send(false)
        network.send(true)
        await waitFor { probes > last && !model.refreshing }
        precondition(attempts == 4 && setups == 1 && model.current.server == .active)
        precondition(model.sessionPresentation.0 == "Sign-in required")
        for error in ["browser_in_use", "browser_unavailable"] {
            snapshot = #"{"server":"active","http_port":40615,"state":"offline","last_error":"\#(error)"}"#
            let before = probes
            network.send(false)
            network.send(true)
            await waitFor { probes > before && !model.refreshing }
            await Task.yield()
            precondition(attempts == 4 && model.current.action == .verify,
                         "Local browser errors require a manual retry")
        }
        withExtendedLifetime(monitor) {}
    }

    @MainActor static func testNetworkRecoveryIgnoresAnOlderStatusRead(fromRecovery: Bool) async {
        var oldProbe: CheckedContinuation<Data, Never>?
        var snapshot: String?
        var attempts = 0
        let model = MenuModel { args, _ in
            if args == ["menu-status"] {
                if let snapshot { return Data(snapshot.utf8) }
                return await withCheckedContinuation { oldProbe = $0 }
            }
            precondition(args == ["menu-resume"])
            attempts += 1
            return Data()
        }
        let poll = Task {
            if fromRecovery { model.networkChanged(online: true) }
            else { await model.refresh() }
        }
        await waitFor { oldProbe != nil }
        snapshot = #"{"server":"active","state":"ready","verified":true,"resuming":true}"#
        model.networkChanged(online: false)
        model.networkChanged(online: true)
        await Task.yield()
        oldProbe?.resume(returning: Data(#"{"server":"active","state":"ready","verified":true}"#.utf8))
        await poll.value
        await waitFor { model.current.resuming == true && !model.refreshing }
        precondition(attempts == 0)
        snapshot = #"{"server":"active","state":"offline","last_error":"offline"}"#
        await model.refresh()
        await waitFor { attempts == 1 && model.busy == nil }
    }

    @MainActor static func testNetworkLossBeforeDeferredRetry() async {
        let offline = Data(#"{"server":"active","state":"offline","last_error":"offline"}"#.utf8)
        var snapshot = Data(#"{"server":"active","state":"ready","verified":true,"resuming":true}"#.utf8)
        var waiting: CheckedContinuation<Data, Never>?
        var online = true, attempted = false
        let model = MenuModel { args, _ in
            if args == ["menu-status"] {
                if snapshot == offline && !attempted && online {
                    return await withCheckedContinuation { waiting = $0 }
                }
                return snapshot
            }
            precondition(args == ["menu-resume"] && online, "Network lost before starting Retry")
            attempted = true
            return Data()
        }
        await model.refresh()
        snapshot = offline
        model.networkChanged(online: true)
        await waitFor { waiting != nil }
        waiting?.resume(returning: offline)
        waiting = nil
        // A follow-up status check can still be in flight as the client finishes.
        await waitFor { waiting != nil || attempted }
        if let waiting {
            online = false
            model.networkChanged(online: false)
            waiting.resume(returning: offline)
        }
        await model.refresh()
        await Task.yield()
        precondition(online == attempted)
    }

    @MainActor static func testClientStartsBetweenProbeAndNetworkRetry() async {
        let offline = #"{"server":"active","state":"offline","last_error":"offline"}"#
        var snapshot = offline
        var requests = 0
        let model = MenuModel { args, _ in
            if args == ["menu-status"] { return Data(snapshot.utf8) }
            precondition(args == ["menu-resume"])
            requests += 1
            if requests == 1 {
                snapshot = #"{"server":"active","state":"offline","resuming":true}"#
                throw HelperError.loginInProgress
            }
            precondition(requests == 2, "Only one retry can run")
            return Data()
        }
        await model.refresh()
        model.networkChanged(online: true)
        await waitFor { requests == 1 && model.busy == nil && model.current.resuming == true }
        precondition(model.sessionPresentation.0 == "Connecting…")
        snapshot = offline
        await model.refresh()
        await waitFor { requests == 2 && model.busy == nil }
        precondition(model.sessionPresentation.0 == "Couldn't connect")
    }

    static let sampleMessage = Data(#"""
        {
          "recipient":{"kind":"person","name":"Alex Lee"},
          "operation_id":"proposal-1", "proof":"synthetic-proof", "expires":"2026-12-17T08:31:00.123456789Z",
          "target":{"organization":"Example Studio", "account":{"user_id":"user-a","tenant_id":"org"},
            "destination":{"conversation_id":"19:demo@thread.v2","chat_type":"oneOnOne","message_id":"m1","sender":"Alex Lee",
              "sender_id":"user-b","version":"123","excerpt":"Is the new build ready for testing?",
              "recipients":{"user-a":"Sam Green","user-b":"Alex Lee"}}},
          "request":{"tool":"reply_to_message","text":"Yes, the new build is ready. Could you try the sign-in flow on your Mac?"}
        }
        """#.utf8)

    static func summaries(_ requests: [Data]) throws -> Data {
        let rows: [[String:Any]] = try requests.compactMap { data in
            guard let item = try MessagePreview.decode(data) else { return nil }
            return ["operation_id":item.operationId, "title":item.recipient.name,
                    "kind":item.recipient.kind.rawValue, "tool":item.request.tool.rawValue,
                    "reply":item.request.tool.isMessage && item.target.destination.messageId != nil,
                    "context":item.request.subject ?? item.request.text,
                    "expires":item.expires.ISO8601Format()]
        }
        return try JSONSerialization.data(withJSONObject: ["rows": rows])
    }

    @MainActor static func testArrivalDuringDecision() async throws {
        var items = try [groupPreview(), sampleMessage]
        let model = MenuModel { args, input in
            switch args {
            case ["menu-status"]: return items.count == 1 ? onePendingRequest : queued
            case ["menu-review"]: return try summaries(items)
            case ["menu-preview"]: return items[0]
            case ["menu-decision"]:
                if items[0] == sampleMessage {
                    // The post expired and a group request arrived while we declined the reply.
                    items = try [groupPreview()]
                    return Data(#"{"state":"rejected","operation_id":"proposal-1"}"#.utf8)
                }
                items = try [sampleMessage, channelPreview()]
                return Data(#"{"state":"queued","operation_id":"group"}"#.utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        await page.decide(page.preview!, approve: true, model: model)
        precondition(page.rows.map(\.id) == ["proposal-1", "post"] && page.preview == nil)
        await page.select("proposal-1", model: model)
        await page.decide(page.preview!, approve: false, model: model)
        precondition(page.rows.map(\.id) == ["group"] && page.preview == nil)
        items = try [sampleMessage, channelPreview()]
        await page.load(model)
        items.removeLast()
        await page.refresh(model)
        precondition(page.preview?.operationId == "proposal-1")
        items = try [groupPreview()]
        await page.refresh(model)
        precondition(page.preview == nil && page.outcome == MessageReviewPage.unavailable)
    }

    @MainActor static func testArrivalWhileOpeningPreview() async throws {
        let group = try groupPreview()
        var items = [group, sampleMessage]
        var status: CheckedContinuation<Data, Never>?
        var preview: CheckedContinuation<Data, Never>?
        let model = MenuModel { arguments, input in
            switch arguments {
            case ["menu-status"]:
                if items.count == 2 { return queued }
                return await withCheckedContinuation { status = $0 }
            case ["menu-review"]: return try summaries(items)
            case ["menu-preview"]:
                if try JSONDecoder().decode(String.self, from: input!) == "group" { return group }
                return await withCheckedContinuation { preview = $0 }
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        let setup = ClientSetup(status: model.current)
        let panel = Panel(model: model, setup: setup, permissions: PermissionPage(), review: page, quit: {})
        await page.load(model)
        let previous = model.current
        items.append(try channelPreview())
        let poll = Task { await model.refresh() }
        await waitFor { status != nil }
        let selection = Task { await page.select("proposal-1", model: model) }
        await waitFor { !model.canReview }
        status?.resume(returning: Data(#"{"server":"active","state":"ready","verified":true,"pending_messages":3}"#.utf8))
        await poll.value
        await waitFor { preview != nil }
        panel.statusChanged(from: previous, to: model.current)
        preview?.resume(returning: sampleMessage)
        await selection.value
        await waitFor { page.rows.count == 3 }
        precondition(page.rows.map(\.id) == ["group", "proposal-1", "post"] && page.preview?.operationId == "proposal-1")
    }

    @MainActor static func testArrivalAfterLastRequestExpires() async throws {
        var items = [sampleMessage]
        let model = MenuModel { arguments, _ in
            switch arguments {
            case ["menu-status"]: return onePendingRequest
            case ["menu-review"]: return try summaries(items)
            case ["menu-preview"]: return sampleMessage
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        let setup = ClientSetup(status: model.current)
        let panel = Panel(model: model, setup: setup, permissions: PermissionPage(), review: page, quit: {})
        await page.load(model)
        items = []
        await page.refresh(model)
        precondition(page.outcome == MessageReviewPage.unavailable && page.rows.isEmpty)
        let empty = model.current
        items = [try channelPreview()]
        await model.refresh()
        panel.statusChanged(from: empty, to: model.current)
        await waitFor { page.rows.map(\.id) == ["post"] }
        precondition(page.preview == nil && page.outcome == MessageReviewPage.unavailable)
    }

    @MainActor static func testMissingPreviewWithUnchangedCount() async throws {
        var items = [sampleMessage]
        let model = MenuModel { arguments, input in
            switch arguments {
            case ["menu-status"]: return onePendingRequest
            case ["menu-review"]: return try summaries(items)
            case ["menu-preview"]:
                let id = try JSONDecoder().decode(String.self, from: input!)
                precondition(id == "proposal-1")
                items = [try channelPreview()]
                return Data("null".utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        precondition(page.outcome == MessageReviewPage.unavailable && page.preview == nil)
        precondition(page.rows.map(\.id) == ["post"])
    }

    @MainActor static func testExpiryWhileOpeningPreview() async throws {
        var items = try [groupPreview(), sampleMessage]
        var pending: CheckedContinuation<Data, Never>?
        let model = MenuModel { args, input in
            switch args {
            case ["menu-status"]: return queued
            case ["menu-review"]: return try summaries(items)
            case ["menu-preview"]:
                if try JSONDecoder().decode(String.self, from: input!) == "group" { return items[0] }
                return await withCheckedContinuation { pending = $0 }
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let selection = Task { await page.select("proposal-1", model: model) }
        await waitFor { pending != nil }
        items = try [sampleMessage, channelPreview()]
        await page.refresh(model)
        pending?.resume(returning: sampleMessage)
        await selection.value
        precondition(page.rows.map(\.id) == ["proposal-1", "post"] && page.preview?.operationId == "proposal-1")
    }

    @MainActor static func testFeedbackDrafts() async throws {
        var items = try [sampleMessage, groupPreview()]
        var decisions: [[String:Any]] = []
        let model = MenuModel { args, input in
            switch args {
            case ["menu-status"]: return queued
            case ["menu-review"]: return try summaries(items)
            case ["menu-preview"]:
                let id = try JSONDecoder().decode(String.self, from: input!)
                return try items.first { try MessagePreview.decode($0)?.operationId == id }!
            case ["menu-decision"]:
                let decision = try JSONSerialization.jsonObject(with: input!) as! [String:Any]
                decisions.append(decision)
                items.removeFirst()
                return Data(#"{"state":"rejected","operation_id":"proposal-1"}"#.utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let first = page.preview!
        precondition(page.feedback(for: first) == nil)
        page.addFeedback(for: first)
        let limit = String(repeating: "🦀", count: 500)
        page.feedback(for: first)!.wrappedValue = limit + "x"
        await page.select("group", model: model)
        let other = page.preview!
        precondition(page.feedback(for: other) == nil)
        page.addFeedback(for: other)
        page.feedback(for: other)!.wrappedValue = "Second"
        await page.select(first.operationId, model: model)
        precondition(page.feedback(for: first)?.wrappedValue == limit + "x")
        await page.decide(first, approve: true, model: model)
        await page.decide(first, approve: false, model: model)
        precondition(decisions.isEmpty)
        page.feedback(for: first)!.wrappedValue = limit
        await page.decide(first, approve: false, model: model)
        precondition(decisions.count == 1 && decisions[0]["feedback"] as? String == limit)
        precondition(decisions[0]["approve"] as? Bool == false && page.feedback(for: first) == nil)
        await page.select(other.operationId, model: model)
        precondition(page.feedback(for: other)?.wrappedValue == "Second")
        page.close()
        await page.load(model)
        precondition(page.feedback(for: other) == nil)
    }

    @MainActor static func testEnterApprovesOnlyTheSelectedDelete() async throws {
        let deletion = Data(String(decoding: sampleMessage, as: UTF8.self)
            .replacingOccurrences(of: "reply_to_message", with: "delete_message").utf8)
        var decisions: [[String:Any]] = []
        let model = MenuModel { args, input in
            switch args {
            case ["menu-status"]: return decisions.isEmpty ? queued : emptyQueue
            case ["menu-review"]: return try summaries(decisions.isEmpty ? [deletion] : [])
            case ["menu-preview"]: return deletion
            case ["menu-decision"]:
                decisions.append(try JSONSerialization.jsonObject(with: input!) as! [String:Any])
                return Data(#"{"state":"queued","operation_id":"proposal-1"}"#.utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let item = page.preview!
        precondition(item.request.tool.labels.confirm == "Delete")
        await page.submitFeedback(item, repeating: false, model: model)
        page.addFeedback(for: item)
        page.feedback(for: item)!.wrappedValue = "Clean up"
        await page.submitFeedback(item, repeating: true, model: model)
        precondition(decisions.isEmpty)
        await page.submitFeedback(item, repeating: false, model: model)
        await page.submitFeedback(item, repeating: false, model: model)
        precondition(decisions.count == 1 && decisions[0]["approve"] as? Bool == true)
        precondition(decisions[0]["feedback"] as? String == "Clean up")
    }

    @MainActor static func testReceiptRefreshAndExpiry() async throws {
        let expires = Date.now.addingTimeInterval(300).ISO8601Format()
        func response(_ received: Bool) throws -> Data {
            let receipt: [String:Any] = ["operation_id":"proposal-1", "received":received, "expires":expires]
            return try JSONSerialization.data(withJSONObject: ["rows":[], "receipt":receipt])
        }
        var stalled: CheckedContinuation<Data, Never>?
        var delay = false
        var fail = false
        var received = false
        let model = MenuModel { args, _ in
            if args == ["menu-status"] { return emptyQueue }
            precondition(args == ["menu-review"])
            if delay { return await withCheckedContinuation { stalled = $0 } }
            if fail { throw CocoaError(.fileReadUnknown) }
            return try response(received)
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        precondition(page.receipt?.received == false && page.rows.isEmpty)
        delay = true
        let earlier = Task { await page.refreshReceipt(model) }
        await waitFor { stalled != nil }
        delay = false
        received = true
        await page.refresh(model)
        stalled?.resume(returning: try response(false))
        await earlier.value
        precondition(page.receipt?.received == true)
        page.close()
        precondition(page.receipt == nil)
        await page.load(model)
        precondition(page.receipt?.received == true)
        fail = true
        await page.refreshReceipt(model)
        precondition(page.receipt == nil)
        fail = false
        await page.refreshReceipt(model)
        precondition(page.receipt?.received == true)
        page.lock(during: nil)
        precondition(page.receipt == nil)
    }

    @MainActor static func testReceiptExpiresDuringStalledRead() async throws {
        var waiting: CheckedContinuation<Data, Never>?
        var count = 0
        let date = Date.now.addingTimeInterval(0.35).ISO8601Format(.init(includingFractionalSeconds: true))
        let receipt: [String:Any] = ["operation_id":"proposal-1", "received":false, "expires":date]
        let payload = try JSONSerialization.data(withJSONObject: ["rows":[], "receipt":receipt])
        let model = MenuModel { args, _ in
            if args == ["menu-status"] { return emptyQueue }
            count += 1
            if count == 2 { return await withCheckedContinuation { waiting = $0 } }
            return payload
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        precondition(page.receipt?.received == false)
        let delayed = Task { await page.refreshReceipt(model) }
        await waitFor { waiting != nil }
        await waitFor { page.receipt == nil }
        waiting?.resume(returning: payload)
        await delayed.value
        precondition(page.receipt == nil)
    }

    @MainActor static func testOldReceiptCannotConfirmANewComment() async throws {
        var decided = false
        var unavailable = true
        let model = MenuModel { args, _ in
            switch args {
            case ["menu-status"]: return decided ? emptyQueue : onePendingRequest
            case ["menu-review"]:
                if decided && unavailable { throw CocoaError(.fileReadUnknown) }
                let rows = try summaries(decided ? [] : [sampleMessage])
                var snapshot = try JSONSerialization.jsonObject(with: rows) as! [String:Any]
                snapshot["receipt"] = ["operation_id": decided ? "proposal-1" : "previous", "received": !decided, "expires": Date.now.addingTimeInterval(300).ISO8601Format()]
                return try JSONSerialization.data(withJSONObject: snapshot)
            case ["menu-preview"]: return sampleMessage
            case ["menu-decision"]:
                decided = true
                return Data(#"{"state":"rejected","operation_id":"proposal-1"}"#.utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        precondition(page.receipt?.received == true)
        let item = page.preview!
        page.addFeedback(for: item)
        page.feedback(for: item)!.wrappedValue = "Make it shorter"
        await page.decide(item, approve: false, model: model)
        precondition(page.receipt == nil)
        unavailable = false
        await page.refreshReceipt(model)
        precondition(page.receipt?.received == false)
    }

    @MainActor static func testUnrecordedCommentCannotInheritReceipt() async throws {
        for expired in [true, false] {
            var attempted = false
            let expires = Date.now.addingTimeInterval(300).ISO8601Format()
            let model = MenuModel { args, _ in
                switch args {
                case ["menu-status"]: return attempted && expired ? emptyQueue : onePendingRequest
                case ["menu-review"]:
                    let rows = try summaries(attempted && expired ? [] : [sampleMessage])
                    var snapshot = try JSONSerialization.jsonObject(with: rows) as! [String:Any]
                    snapshot["receipt"] = ["operation_id":"previous", "received":true, "expires":expires]
                    return try JSONSerialization.data(withJSONObject: snapshot)
                case ["menu-preview"]: return sampleMessage
                case ["menu-decision"]:
                    attempted = true
                    if expired { return Data(#"{"state":"expired"}"#.utf8) }
                    throw CocoaError(.fileReadUnknown)
                default: preconditionFailure("Unexpected helper")
                }
            }
            await model.refresh()
            let page = MessageReviewPage()
            await page.load(model)
            precondition(page.receipt?.received == true)
            let item = page.preview!
            page.addFeedback(for: item)
            page.feedback(for: item)!.wrappedValue = "Make it shorter"
            await page.decide(item, approve: false, model: model)
            await page.refreshReceipt(model)
            precondition(page.receipt == nil, "Old receipt returned after unsuccessful decision")
            await page.refresh(model)
            precondition(page.receipt == nil && model.hasUnconfirmedDecision == !expired)
            page.close()
            await page.load(model)
            precondition(page.receipt?.received == true && model.hasUnconfirmedDecision == !expired)
        }
    }

    @MainActor static func testQueueCannotUndoReceipt() async throws {
        let expires = Date.now.addingTimeInterval(300).ISO8601Format()
        func response(_ received: Bool) throws -> Data {
            let receipt: [String:Any] = ["operation_id":"comment", "received":received, "expires":expires]
            return try JSONSerialization.data(withJSONObject: ["rows":[], "receipt":receipt])
        }
        var poll: CheckedContinuation<Data, Never>?
        var list: CheckedContinuation<Data, Never>?
        var reads = 0
        var acknowledged = false
        let model = MenuModel { args, _ in
            if args == ["menu-status"] { return emptyQueue }
            precondition(args == ["menu-review"])
            reads += 1
            if reads == 2 { return await withCheckedContinuation { poll = $0 } }
            if reads == 3 && !acknowledged { return await withCheckedContinuation { list = $0 } }
            return try response(acknowledged)
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let polling = Task { await page.refreshReceipt(model) }
        await waitFor { poll != nil }
        var refreshed = false
        let refresh = Task { await page.refresh(model); refreshed = true }
        await waitFor { list != nil || refreshed }
        acknowledged = true
        poll?.resume(returning: try response(true))
        await polling.value
        precondition(page.receipt?.received == true)
        list?.resume(returning: try response(false))
        await refresh.value
        precondition(page.receipt?.received == true, "The queue replaced a confirmed receipt")
    }

    @MainActor static func testLostDecisionReconcilesDraftsAtSameCount() async throws {
        var recorded = false
        let model = MenuModel { args, _ in
            switch args {
            case ["menu-status"]: return onePendingRequest
            case ["menu-preview"]: return sampleMessage
            case ["menu-review"]:
                if !recorded { return try summaries([sampleMessage]) }
                let rows = try summaries([groupPreview()])
                var snapshot = try JSONSerialization.jsonObject(with: rows) as! [String:Any]
                snapshot["receipt"] = ["operation_id":"proposal-1", "received":true,
                                       "expires":Date.now.addingTimeInterval(300).ISO8601Format()]
                return try JSONSerialization.data(withJSONObject: snapshot)
            case ["menu-decision"]:
                precondition(!recorded)
                recorded = true
                throw CocoaError(.fileReadUnknown)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let first = page.preview!
        page.addFeedback(for: first)
        page.feedback(for: first)!.wrappedValue = "Make it shorter"
        await page.decide(first, approve: false, model: model)
        await page.refreshReceipt(model)
        precondition(page.feedback(for: first) == nil, "The removed proposal still has a private draft")
        precondition(page.receipt?.received == true && model.hasUnconfirmedDecision)
        precondition(page.rows.map(\.id) == ["group"] && page.preview == nil)
    }

    @MainActor static func testInitialReceiptReadRecoversWithNoProposals() async throws {
        var unavailable = true
        let model = MenuModel { args, _ in
            if args == ["menu-status"] { return emptyQueue }
            precondition(args == ["menu-review"])
            if unavailable { throw CocoaError(.fileReadUnknown) }
            let receipt: [String:Any] = ["operation_id":"previous", "received":true,
                                        "expires":Date.now.addingTimeInterval(300).ISO8601Format()]
            return try JSONSerialization.data(withJSONObject: ["rows":[], "receipt":receipt])
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        precondition(page.receipt == nil && !page.outcome.isEmpty)
        unavailable = false
        await page.refreshReceipt(model)
        precondition(page.receipt?.received == true && page.rows.isEmpty && page.outcome.isEmpty)
    }

    @MainActor static func testArrivalKeepsFeedbackEditor() async throws {
        _ = NSApplication.shared
        func pending(_ data: Data) throws -> Data {
            var proposal = try JSONSerialization.jsonObject(with: data) as! [String:Any]
            proposal["expires"] = Date.now.addingTimeInterval(300).ISO8601Format()
            return try JSONSerialization.data(withJSONObject: proposal)
        }
        let message = try pending(sampleMessage)
        var items = [message]
        var decisions: [[String:Any]] = []
        var stalled: CheckedContinuation<Data, Never>?
        let model = MenuModel { args, input in
            switch args {
            case ["menu-status"]:
                return try JSONSerialization.data(withJSONObject: ["server":"active", "state":"ready",
                    "verified":true, "pending_messages":items.count])
            case ["menu-preview"]: return message
            case ["menu-review"]:
                if items.count == 1 || !decisions.isEmpty { return try summaries(items) }
                return await withCheckedContinuation { stalled = $0 }
            case ["menu-decision"]:
                let decision = try JSONSerialization.jsonObject(with: input!) as! [String:Any]
                decisions.append(decision)
                items.removeFirst()
                return Data(#"{"operation_id":"proposal-1","state":"queued"}"#.utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let item = page.preview!
        page.addFeedback(for: item)
        let panel = Panel(model: model, setup: ClientSetup(status: model.current), permissions: PermissionPage(),
                          review: page, quit: {})
        let view = NSHostingView(rootView: panel)
        let window = NSWindow(contentRect: NSRect(origin: NSPoint(x: -20000, y: -20000), size: view.fittingSize),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = view
        window.makeKeyAndOrderFront(nil)
        defer { window.orderOut(nil) }
        func field(_ view: NSView) -> NSTextField? {
            if let text = view as? NSTextField, text.isEditable { return text }
            for child in view.subviews {
                if let text = field(child) { return text }
            }
            return nil
        }
        view.layoutSubtreeIfNeeded()
        await waitFor { field(view) != nil }
        let input = field(view)!
        precondition(window.makeFirstResponder(input))
        let editor = input.currentEditor() as! NSTextView
        editor.insertText("Please shor", replacementRange: editor.selectedRange())
        await waitFor { page.feedback(for: item)?.wrappedValue == "Please shor" }
        for index in 1...6 {
            var group = try JSONSerialization.jsonObject(with: groupPreview()) as! [String:Any]
            group["operation_id"] = "group-\(index)"
            items.append(try pending(JSONSerialization.data(withJSONObject: group)))
        }
        await model.refresh()
        await waitFor { stalled != nil }
        view.layoutSubtreeIfNeeded()
        precondition(input.currentEditor() === editor, "Background refresh ended editing")
        func pressReturn(repeating: Bool) {
            let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: repeating, keyCode: 36)!
            window.sendEvent(event)
        }
        editor.setMarkedText("ten", selectedRange: NSRange(location: 3, length: 0),
                             replacementRange: editor.selectedRange())
        precondition(editor.hasMarkedText())
        pressReturn(repeating: false)
        await Task.yield()
        precondition(decisions.isEmpty && page.preview?.operationId == item.operationId,
                     "Return during composition must not approve a change")
        precondition(!editor.hasMarkedText(), "Return should finish the composition")
        pressReturn(repeating: true)
        await Task.yield()
        precondition(decisions.isEmpty, "A held Return must not submit feedback")
        stalled?.resume(returning: try summaries(items))
        await waitFor { page.rows.count == items.count }
        view.layoutSubtreeIfNeeded()
        precondition(input.currentEditor() === editor && !input.isHiddenOrHasHiddenAncestor,
                     "Scrolling replaced the editor")
        precondition(editor.selectedRange() == NSRange(location: 14, length: 0))
        precondition(page.feedback(for: item)?.wrappedValue == "Please shorten" && decisions.isEmpty)
        pressReturn(repeating: false)
        await waitFor { page.rows.count == 6 && page.preview == nil }
        pressReturn(repeating: true)
        await Task.yield()
        precondition(decisions.count == 1 && decisions[0]["operation_id"] as? String == item.operationId)
        precondition(decisions[0]["feedback"] as? String == "Please shorten")
        precondition(page.rows.first?.id == "group-1")
    }

    @MainActor static func testReplacementWhileSelectingAnotherProposal() async throws {
        let group = try groupPreview()
        var items = [sampleMessage, group]
        var stalled: CheckedContinuation<Data, Never>?
        var delay = false
        let model = MenuModel { args, input in
            switch args {
            case ["menu-status"]: return queued
            case ["menu-preview"]:
                return try JSONDecoder().decode(String.self, from: input!) == "group" ? group : sampleMessage
            case ["menu-review"]:
                if delay { return await withCheckedContinuation { stalled = $0 } }
                return try summaries(items)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let first = page.preview!
        page.addFeedback(for: first)
        page.feedback(for: first)!.wrappedValue = "Discard on expiry"
        items = try [group, channelPreview()]
        delay = true
        let arrival = Task { await page.refresh(model, background: true) }
        await waitFor { stalled != nil }
        await page.select("group", model: model)
        delay = false
        stalled?.resume(returning: try summaries(items))
        await arrival.value
        await page.refreshReceipt(model)
        precondition(page.rows.map(\.id) == ["group", "post"], "Lost arrival while changing selection")
        precondition(page.preview?.operationId == "group" && page.feedback(for: first) == nil)
    }

    @MainActor static func testReopeningBeforeOldQueueReadFinishes() async throws {
        var stalled: CheckedContinuation<Data, Error>?
        var delay = false
        let model = MenuModel { args, _ in
            switch args {
            case ["menu-status"]: return onePendingRequest
            case ["menu-review"]:
                if delay { return try await withCheckedThrowingContinuation { stalled = $0 } }
                return try summaries([sampleMessage])
            case ["menu-preview"]: return sampleMessage
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        delay = true
        let old = Task { await page.refresh(model, background: true) }
        await waitFor { stalled != nil }
        page.close()
        delay = false
        await page.load(model)
        stalled?.resume(throwing: CocoaError(.fileReadUnknown))
        await old.value
        precondition(page.preview?.operationId == "proposal-1" && page.outcome.isEmpty,
                     "Reopening must expand the oldest proposal even if an old read fails")
    }

    @MainActor static func testDecisionWithoutFeedbackSurvivesEarlierReadFailure() async throws {
        var items = [sampleMessage]
        var stalled: CheckedContinuation<Data, Error>?
        var delay = false
        let model = MenuModel { args, _ in
            switch args {
            case ["menu-status"]: return onePendingRequest
            case ["menu-preview"]: return sampleMessage
            case ["menu-review"]:
                if delay { return try await withCheckedThrowingContinuation { stalled = $0 } }
                return try summaries(items)
            case ["menu-decision"]:
                items.removeFirst()
                return Data(#"{"state":"rejected","operation_id":"proposal-1"}"#.utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        items.append(try groupPreview())
        delay = true
        let arrival = Task { await page.refresh(model, background: true) }
        await waitFor { stalled != nil }
        delay = false
        await page.decide(page.preview!, approve: false, model: model)
        stalled?.resume(throwing: CocoaError(.fileReadUnknown))
        await arrival.value
        await page.refreshReceipt(model)
        precondition(page.rows.map(\.id) == ["group"], "An old error discarded the post-decision refresh")
        precondition(page.preview == nil && !model.hasUnconfirmedDecision)
    }

    @MainActor static func testReviewQueue(approveMiddle: Bool) async throws {
        var items = try [groupPreview(), sampleMessage, channelPreview()]
        var decisions: [String] = []
        var missing = false
        let model = MenuModel { args, input in
            switch args {
            case ["menu-status"]: return queued
            case ["menu-review"]: return try summaries(items)
            case ["menu-preview"]:
                let id = try JSONDecoder().decode(String.self, from: input!)
                if missing { return Data("null".utf8) }
                return try items.first { try MessagePreview.decode($0)?.operationId == id }!
            case ["menu-decision"]:
                let decision = try JSONSerialization.jsonObject(with: input!) as! [String:Any]
                let id = decision["operation_id"] as! String
                if id == "proposal-1" { precondition(decision["approve"] as? Bool == approveMiddle) }
                decisions.append(id)
                try items.removeAll { try MessagePreview.decode($0)?.operationId == id }
                let state = (decision["approve"] as! Bool) ? "queued" : "rejected"
                return try JSONSerialization.data(withJSONObject: ["state":state, "operation_id":id])
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let order = page.rows.map(\.operationId)
        precondition(order.count == 3 && page.preview?.operationId == order[0])
        let first = page.preview!
        await page.select(order[1], model: model)
        precondition(page.rows.map(\.operationId) == order && page.preview?.operationId == order[1])
        precondition(!page.showDetails)
        await page.decide(first, approve: true, model: model)
        precondition(decisions.isEmpty)
        let middle = page.preview!
        await page.decide(middle, approve: approveMiddle, model: model)
        await page.decide(middle, approve: approveMiddle, model: model)
        precondition(page.rows.map(\.operationId) == [order[0],order[2]] && page.preview == nil)
        await page.select(order[2], model: model)
        await page.decide(page.preview!, approve: false, model: model)
        precondition(decisions == [order[1],order[2]] && page.preview == nil && page.rows.count == 1)
        page.close()
        precondition(page.rows.isEmpty)
        await page.load(model)
        precondition(page.preview?.operationId == order[0])
        await page.select(order[0], model: model)
        missing = true
        await page.select(order[0], model: model)
        precondition(page.preview == nil && !page.outcome.isEmpty && decisions.count == 2)
        page.lock(during: nil)
        precondition(!page.open && page.rows.isEmpty)
    }

    @MainActor static func testReviewDuringRefresh() async throws {
        var pending: CheckedContinuation<Data, Never>?
        var reply: Data? = queued
        let model = MenuModel { arguments, input in
            switch arguments {
            case ["menu-status"]:
                if let reply { return reply }
                return await withCheckedContinuation { pending = $0 }
            case ["menu-review"]: return try summaries([sampleMessage])
            case ["menu-preview"]: return sampleMessage
            case ["menu-decision"]:
                let decision = try JSONSerialization.jsonObject(with: input!) as! [String: Any]
                precondition(decision["operation_id"] as? String == "proposal-1")
                precondition(decision["approve"] as? Bool == false, "A failed refresh must block approval")
                reply = emptyQueue
                return Data(#"{"operation_id":"proposal-1","state":"rejected"}"#.utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        let message = page.preview!
        page.expanded = true
        reply = onePendingRequest
        await model.refresh()
        precondition(page.preview?.operationId == "proposal-1" && page.expanded)
        reply = nil
        let refresh = Task { await model.refresh() }
        await waitFor { pending != nil }
        precondition(model.canReview)
        Task {
            // A second click cannot queue a conflicting decision behind the same probe.
            precondition(!model.canReview)
            pending?.resume(returning: queued)
        }
        await page.decide(message, approve: false, model: model)
        await refresh.value
        precondition(page.rows.isEmpty && page.outcome.isEmpty)
        precondition(model.current.pendingMessages == nil)

        reply = queued
        await model.refresh()
        await page.load(model)
        pending = nil
        reply = nil
        let interrupted = Task { await model.refresh() }
        await waitFor { pending != nil }
        Task { pending?.resume(returning: Data()) }
        await page.decide(page.preview!, approve: true, model: model)
        await interrupted.value
        precondition(model.current == .unavailable && page.preview == nil)
        reply = queued
        await model.refresh()
        precondition(page.open && page.outcome == "Decision not submitted. Review the request again.")
    }

    // Exercise the real CLI and private pipes with a synthetic owner on a short Unix socket path.
    @MainActor static func testReviewHelper(_ helper: Helper, dropReceipt: Bool) async throws {
        let home = URL(fileURLWithPath: "/private/tmp").appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: false,
                                                attributes: [.posixPermissions: 0o700])
        defer { try? FileManager.default.removeItem(at: home) }
        try Data().write(to: home.appendingPathComponent("p-work.lock"))
        precondition(setenv("TEAMS_MCP_HOME", home.path, 1) == 0)
        let listener = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        precondition(listener >= 0)
        defer { Darwin.close(listener) }
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let path = Array(home.appendingPathComponent("p-work.sock").path.utf8) + [0]
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path) }
        let size = socklen_t(MemoryLayout.size(ofValue: address))
        withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                precondition(bind(listener, $0, size) == 0 && listen(listener, 1) == 0)
            }
        }
        let owner = Task.detached {
            func respond(to command: Any, with response: Any?) throws {
                var descriptor = pollfd(fd: listener, events: Int16(POLLIN), revents: 0)
                precondition(poll(&descriptor, 1, 5000) == 1, "Missing owner command")
                let client = accept(listener, nil, nil)
                precondition(client >= 0)
                _ = fcntl(client, F_SETNOSIGPIPE, 1)
                let connection = FileHandle(fileDescriptor: client, closeOnDealloc: true)
                defer { try? connection.close() }
                var data = Data()
                while data.last != 10 {
                    let part = connection.availableData
                    guard !part.isEmpty else {
                        throw CocoaError(.fileReadCorruptFile)
                    }
                    data.append(part)
                }
                let envelope = try JSONSerialization.jsonObject(with: data) as! [Any]
                precondition((envelope[1] as! NSObject).isEqual(command))
                if let response {
                    try connection.write(contentsOf: JSONSerialization.data(withJSONObject: response) + Data([10]))
                }
            }
            let ready: [String: Any] = ["state":"ready", "verified":true, "pending_messages":1]
            try respond(to: "status", with: ready)
            let rows = try JSONSerialization.jsonObject(with: summaries([sampleMessage]))
            try respond(to: "review_page", with: ["Ok":rows])
            let preview = try JSONSerialization.jsonObject(with: sampleMessage)
            try respond(to: ["preview":"proposal-1"], with: ["Ok":preview])
            let decision: [String: Any] = ["operation_id":"proposal-1", "proof":"synthetic-proof", "approve":true,
                "feedback":String(repeating: "🦀", count: 500)]
            let receipt = ["Ok":["operation_id":"proposal-1", "state":"queued"]]
            try respond(to: ["record_decision":decision], with: dropReceipt ? nil : receipt)
            try respond(to: "status", with: dropReceipt ? nil : ["state":"ready", "verified":true])
            if !dropReceipt {
                let expires = Date.now.addingTimeInterval(300).ISO8601Format()
                for received in [false, true] {
                    let status: [String:Any] = ["operation_id":"proposal-1", "received":received, "expires":expires]
                    try respond(to: "review_page", with: ["Ok":["rows":[], "receipt":status]])
                }
            }
        }
        let model = MenuModel(request: helper.run)
        await model.refresh()
        let page = MessageReviewPage()
        await page.load(model)
        precondition(page.preview?.operationId == "proposal-1")
        page.addFeedback(for: page.preview!)
        page.feedback(for: page.preview!)!.wrappedValue = String(repeating: "🦀", count: 500)
        await page.decide(page.preview!, approve: true, model: model)
        if !dropReceipt {
            precondition(page.receipt?.received == false && model.current.pendingMessages == nil)
            await page.refreshReceipt(model)
            precondition(page.receipt?.received == true && model.current.pendingMessages == nil)
        }
        try await owner.value
        precondition(page.preview == nil && page.rows.isEmpty)
        precondition(model.hasUnconfirmedDecision == dropReceipt)
        precondition(dropReceipt ? model.current == .unavailable : model.current.isReady)
    }

    @MainActor static func testLostDecisionWhileOffline() async {
        var online = true
        let model = MenuModel { arguments, _ in
            switch arguments {
            case ["menu-status"]: return online ? onePendingRequest : Data()
            case ["menu-review"]: return try summaries([sampleMessage])
            case ["menu-preview"]: return sampleMessage
            case ["menu-decision"]:
                online = false
                throw CocoaError(.fileReadUnknown)
            default: preconditionFailure("Unexpected helper")
            }
        }
        func panel() -> Panel {
            Panel(model: model, setup: ClientSetup(status: model.current),
                  permissions: PermissionPage(), review: MessageReviewPage(), quit: {})
        }
        let offlineHeight = NSHostingView(rootView: panel()).fittingSize.height
        await model.refresh()
        let open = panel()
        await open.review.load(model)
        let ready = model.current
        await open.review.decide(open.review.preview!, approve: true, model: model)
        open.statusChanged(from: ready, to: model.current)
        precondition(model.current == .unavailable && open.review.preview == nil && open.review.rows.isEmpty)
        precondition(open.reviewCount == nil)
        await model.prepareForDisplay()
        precondition(NSHostingView(rootView: panel()).fittingSize.height > offlineHeight,
                     "Reopening the offline dashboard must still show the decision warning")
        online = true
        await model.refresh()
        precondition(model.hasUnconfirmedDecision)
        model.hasUnconfirmedDecision = false
        await model.refresh()
        precondition(!model.hasUnconfirmedDecision)
    }

    @MainActor static func testCountDuringDecision(interrupted: Bool) async {
        var delivery: CheckedContinuation<Data, Never>?
        var status = onePendingRequest
        let model = MenuModel { arguments, _ in
            switch arguments {
            case ["menu-status"]: return status
            case ["menu-review"]:
                if status == queued { return try summaries([groupPreview(), channelPreview()]) }
                return try summaries([sampleMessage])
            case ["menu-preview"]: return status == queued ? try groupPreview() : sampleMessage
            case ["menu-decision"]: return await withCheckedContinuation { delivery = $0 }
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        let setup = ClientSetup(status: model.current)
        let panel = Panel(model: model, setup: setup, permissions: PermissionPage(), review: page, quit: {})
        func refresh(_ data: Data) async {
            let previous = model.current
            status = data
            await model.refresh()
            panel.statusChanged(from: previous, to: model.current)
        }
        await page.load(model)
        let approval = Task { await page.decide(page.preview!, approve: true, model: model) }
        await waitFor { delivery != nil }
        status = emptyQueue
        await model.prepareForDisplay()
        precondition(model.current.pendingMessages == nil && !model.canReview)
        precondition(page.outcome.isEmpty && page.preview != nil)
        if interrupted {
            await refresh(Data())
            precondition(model.current == .unavailable && !model.canReview && page.preview == nil)
            await refresh(queued)
        }
        status = queued
        let reply = interrupted ? "{}" : #"{"state":"queued","operation_id":"proposal-1"}"#
        delivery?.resume(returning: Data(reply.utf8))
        await approval.value
        precondition(model.current.pendingMessages == 2)
        precondition(page.open && page.preview == nil)
        precondition(model.hasUnconfirmedDecision == interrupted)
        precondition(page.rows.count == (interrupted ? 0 : 2))
        precondition(panel.reviewCount?.value == 2 && panel.reviewCount?.label == "2 pending requests")
        page.close()
        await page.load(model)
        precondition(page.preview != nil)
        await refresh(Data())
        precondition(!page.open && page.preview == nil)
    }

    @MainActor static func testStopWhileConnecting() async {
        for action in [Action.verify, .login] {
            let state = action == .login ? "login_required" : "offline"
            var snapshot = #"{"server":"active","http_port":40615,"state":"\#(state)"}"#
            var connecting: CheckedContinuation<Data, Never>?
            let model = MenuModel { arguments, _ in
                switch arguments.first {
                case "menu-status": return Data(snapshot.utf8)
                case action.rawValue:
                    return await withCheckedContinuation { connecting = $0 }
                case "menu-stop":
                    snapshot = #"{"server":"active","owner_only":true,"state":"\#(state)"}"#
                    return Data()
                default: preconditionFailure("Unexpected owner action")
                }
            }
            await model.refresh()
            let attempt = Task { await model.performAction(action) }
            await waitFor { connecting != nil }
            await model.performAction(.stop)
            precondition(model.current.server == .inactive && model.connecting)
            snapshot = #"{"server":"active","owner_only":true,"state":"ready","verified":true}"#
            connecting?.resume(returning: Data())
            await attempt.value
            precondition(model.current.canEdit && !model.current.isReady && !model.connecting)
        }
    }

    @MainActor static func testFailedStopWhileConnecting() async {
        for stopFirst in [true, false] {
            var snapshot = #"{"server":"active","http_port":40615,"state":"login_required"}"#
            var login: CheckedContinuation<Data, Never>?
            var stop: CheckedContinuation<Void, Never>?
            let model = MenuModel { arguments, _ in
                switch arguments.first {
                case "menu-status": return Data(snapshot.utf8)
                case "menu-login": return await withCheckedContinuation { login = $0 }
                case "menu-stop":
                    precondition(stop == nil, "Duplicate Stop")
                    await withCheckedContinuation { stop = $0 }
                    throw CocoaError(.executableLoad)
                default: preconditionFailure("Unexpected owner action")
                }
            }
            await model.refresh()
            let attempt = Task { await model.performAction(.login) }
            await waitFor { login != nil }
            precondition(model.canStop)
            let disconnect = Task { await model.performAction(.stop) }
            await waitFor { stop != nil }
            precondition(!model.canStop)
            await model.performAction(.stop)
            if stopFirst {
                stop?.resume()
                await disconnect.value
                precondition(model.connecting && model.canStop)
            }
            snapshot = #"{"server":"active","http_port":40615,"state":"ready","verified":true}"#
            login?.resume(returning: Data())
            await attempt.value
            if !stopFirst {
                precondition(!model.canStop && !model.connecting)
                stop?.resume()
                await disconnect.value
            }
            precondition(model.canStop && model.current.isReady && model.stopFailed,
                         "Sign-in must not hide a failed Stop")
        }
    }

    @MainActor static func testStatusDuringSlowActions() async throws {
        for command in ["menu-resume", "menu-directory", "menu-login"] {
            var pending: CheckedContinuation<Data, Never>?
            var status = command == "menu-login"
                ? Data(#"{"server":"active","state":"login_required"}"#.utf8)
                : (command == "menu-resume" ? unverifiedSignIn : queued)
            let model = MenuModel { arguments, _ in
                if arguments == ["menu-status"] { return status }
                precondition(arguments == [command])
                return await withCheckedContinuation { pending = $0 }
            }
            await model.refresh()
            let action = Task {
                if command == "menu-directory" {
                    _ = try await model.directory(.chats, revision: "demo", cursor: nil)
                } else {
                    await model.performAction(command == "menu-login" ? .login : .verify)
                }
            }
            await waitFor { pending != nil }
            status = emptyQueue
            await model.prepareForDisplay()
            precondition(model.current.isReady && model.current.pendingMessages == nil,
                         "Opening the panel must refresh status during " + command)
            precondition(model.busy != nil && !model.canReview)
            status = queued
            pending?.resume(returning: Data(#"{"items":[],"partial":false}"#.utf8))
            try await action.value
            if command != "menu-directory" { precondition(model.current.pendingMessages == 2) }
        }
    }

    @MainActor static func testCountDuringClientSetup() async throws {
        let empty = Data(#"{"server":"active","state":"ready","verified":true,"http_port":40615}"#.utf8)
        var status = empty
        let model = MenuModel { arguments, _ in
            switch arguments {
            case ["menu-status"]: return status
            case ["menu-token", "--regenerate"]:
                status = empty
                return Data(String(repeating: "a", count: 64).utf8)
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let initial = model.current
        let setup = ClientSetup(status: initial)
        setup.isExpanded = true
        setup.confirming = true
        status = Data(#"{"server":"active","state":"ready","verified":true,"http_port":40615,"pending_messages":1}"#.utf8)
        await model.refresh()
        setup.sync(from: initial, to: model.current)
        precondition(setup.confirming && model.current.pendingMessages == 1)
        _ = try await model.token(regenerate: true)
        precondition(model.current.pendingMessages == nil)
    }

    static func testPreviewContext() throws {
        let queue = try summaries([sampleMessage])
        var rows = (try JSONSerialization.jsonObject(with: queue) as! [String:Any])["rows"] as! [[String: Any]]
        rows[0]["kind"] = "unknown"
        let invalid = try JSONSerialization.data(withJSONObject: ["rows": rows])
        precondition((try? ReviewSnapshot.decode(invalid)) == nil)

        func preview(_ request: [String: Any], _ dest: [String: Any], activity: [String: String]? = nil) throws -> MessagePreview {
            var data: [String: Any] = [
                "operation_id":"context", "proof":"test", "expires":"2026-12-17T08:31:00Z",
                "recipient":["kind":"person","name":"Alex"],
                "target":["account":["user_id":"user-a"], "destination":dest], "request":request
            ]
            data["activity"] = activity
            return try MessagePreview.decode(JSONSerialization.data(withJSONObject: data))!
        }
        let direct = try preview(["tool":"mark_read"], ["chat_type":"oneOnOne", "conversation_id":"19:demo@thread.v2"])
        precondition(direct.recipient == .init(kind: .person, name: "Alex"))
        let time = "2026-12-17T08:20:00Z"
        let localTime = try Date(time, strategy: .iso8601).formatted()
        for (tool, label) in [("mark_read", "Through "), ("mark_unread", "From ")] {
            let change = try preview(["tool":tool], ["last_message_at":time])
            let row: [String: Any] = ["operation_id":"horizon", "title":"Team", "context":"",
                                      "kind":"group", "reply":false, "tool":tool, "expires":time, "last_message_at":time]
            let queue = try ReviewSnapshot.decode(JSONSerialization.data(withJSONObject: ["rows":[row]])).rows
            precondition(queue[0].context == label + localTime)
            precondition(String(change.message.characters) == label + localTime)
        }
        let reply = try preview(["tool":"reply_to_message","text":"Looks good"], [
            "conversation_id":"19:demo@thread.v2","message_id":"m1","sender":"Alex",
            "recipients":["user-b":"Alex"], "excerpt":"", "created_at":time
        ])
        let original = reply.target.destination
        precondition(original.sender == "Alex" && original.originalMessage?.contains(original.createdAt!.formatted()) == true)
        let notification = try preview(["tool":"mark_notification_read"], ["kind":"mention"],
                                       activity: ["time":time,"excerpt":"Ready?"])
        precondition(notification.activity?.excerpt == "Ready?" && notification.activity?.time == original.createdAt)
        let file = try preview(["tool":"upload_file","name":"test.txt"], ["file":["name":"test 1.txt"]])
        precondition(file.fileName == "test 1.txt" && file.request.name == "test.txt")

        for (includeReplies, label) in [(true, "Include replies"), (false, "Exclude replies")] {
            let alerts = try preview(["tool":"set_channel_notifications", "level":"feed",
                                      "include_replies":includeReplies], [:])
            precondition(String(alerts.message.characters) == "Activity feed · " + label)
        }

        let originalPost = ["subject":"Plan", "excerpt":"Hello @Alex"]
        let mention = ["name":"Alex", "user_id":"user-b"]
        let keep = try preview(["tool":"edit_message", "text":"Hello @Alex"],
                               ["subject":"Plan", "excerpt":"Hello @Alex", "preserved_mentions":[mention]])
        let clear = try preview(["tool":"edit_message", "text":"Hello @Alex", "subject":"", "mentions":[]], originalPost)
        precondition(keep.message == clear.message)
        precondition(keep.details.contains(#"Keep subject "Plan""#))
        precondition(keep.details.contains(#"Keep mentions "@Alex""#))
        precondition(clear.details.contains(#"Remove subject "Plan""#))
        precondition(clear.details.contains("Remove all mentions (names stay as plain text)"))
        let replace = try preview(["tool":"edit_message", "text":"Hello @Alex", "subject":"Notes", "mentions":[mention]], originalPost)
        precondition(replace.details.contains(#"Change subject from "Plan" to "Notes""#))
        precondition(replace.details.contains(#"Mentions after edit "@Alex""#))
    }

    @MainActor static func testEditMentionsStayInDetails() async throws {
        var edit = try JSONSerialization.jsonObject(with: sampleMessage) as! [String: Any]
        var request: [String: Any] = ["tool":"edit_message", "text":"Hello @Alex", "mentions":[]]
        edit["request"] = request
        let model = MenuModel { arguments, _ in
            let data = try JSONSerialization.data(withJSONObject: edit)
            switch arguments {
            case ["menu-status"]: return onePendingRequest
            case ["menu-review"]: return try summaries([data])
            case ["menu-preview"]: return data
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.refresh()
        let page = MessageReviewPage()
        let setup = ClientSetup(status: model.current)
        let panel = Panel(model: model, setup: setup, permissions: PermissionPage(), review: page, quit: {})
        await page.load(model)
        let plain = NSHostingView(rootView: panel).fittingSize.height
        request["mentions"] = [["name":"Alex", "user_id":"user-b"]]
        edit["request"] = request
        await page.load(model)
        precondition(page.preview!.details.contains(#"Mentions after edit "@Alex""#))
        precondition(NSHostingView(rootView: panel).fittingSize.height == plain)
    }

    @MainActor static func testReview() async throws {
        var requests: [String] = []
        var preview = sampleMessage
        var result = "queued"
        var decisions: [[String: Any]] = []
        let model = MenuModel { args, input in
            requests.append(args.joined(separator: " "))
            switch args {
            case ["menu-status"]: return decisions.isEmpty ? queued : emptyQueue
            case ["menu-review"]:
                precondition(input == nil)
                return try summaries([preview])
            case ["menu-preview"]:
                return preview
            case ["menu-decision"]:
                let decision = try JSONSerialization.jsonObject(with: input!) as! [String: Any]
                decisions.append(decision)
                if result.isEmpty { throw CocoaError(.fileReadUnknown) }
                return try JSONSerialization.data(withJSONObject: ["state":result, "operation_id":decision["operation_id"]!])
            default: preconditionFailure("Unexpected helper")
            }
        }
        await model.prepareForDisplay()
        precondition(model.current.pendingMessages == 2 && requests == ["menu-status"])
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
        precondition(requests == ["menu-status", "menu-review", "menu-preview", "menu-review", "menu-preview", "menu-decision", "menu-status"])
        precondition(decisions.count == 1 && decisions[0]["proof"] as? String == "synthetic-proof")
        precondition(decisions[0]["operation_id"] as? String == "proposal-1" && decisions[0]["approve"] as? Bool == true)
        precondition(page.preview == nil && page.rows.isEmpty && page.outcome.isEmpty)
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
        precondition(page.rows.isEmpty && page.outcome.isEmpty)
        for state in ["expired", "rejected", "unrecognized"] {
            model.hasUnconfirmedDecision = false
            result = state
            await page.load(model)
            await page.decide(page.preview!, approve: true, model: model)
            precondition(page.preview == nil && model.hasUnconfirmedDecision == (state != "expired"))
            if state == "expired" { precondition(page.outcome == MessageReviewPage.unavailable) }
        }
        model.hasUnconfirmedDecision = false
        result = ""
        await page.load(model)
        await page.decide(page.preview!, approve: true, model: model)
        precondition(model.hasUnconfirmedDecision)
        preview = Data("null".utf8)
        await page.load(model)
        precondition(page.preview == nil && model.current.pendingMessages == nil)
        let sample = String(decoding: sampleMessage, as: UTF8.self)
        for invalid in ["{}", "malformed",
                        sample.replacingOccurrences(of: "2026-12-17T08:31:00.123456789Z", with: "08:31:00.123456789"),
                        sample.replacingOccurrences(of: "reply_to_message", with: "unsupported_tool")] {
            preview = Data(invalid.utf8)
            await page.load(model)
            precondition(page.preview == nil && !page.outcome.isEmpty)
        }
        preview = Data(#"{"recipient":{"kind":"group","name":"Design"},"operation_id":"other","proof":"synthetic-proof","expires":"2026-12-17T08:31:00Z","target":{"account":{"user_id":"user-a"},"destination":{"conversation_id":"19:demo@thread.v2","version":"42","excerpt":"Sample"}},"request":{"tool":"add_reaction","emoji":"👍"}}"#.utf8)
        await page.load(model)
        precondition(!page.showDetails && page.preview!.request.emoji == "👍" && page.preview!.details.contains("👍") && page.preview!.details.contains("42"))
        precondition(!page.preview!.details.contains("synthetic-proof"))
        result = "queued"
        await page.decide(page.preview!, approve: true, model: model)
        precondition(decisions.last?["operation_id"] as? String == "other")
        let creation = Data(#"{"recipient":{"kind":"person","name":"Ada Example"},"operation_id":"create","proof":"never-render","expires":"2026-12-17T08:31:00Z","target":{"account":{"user_id":"user-a"},"destination":{"recipients":[{"name":"Ada Example","address":"ada@example.invalid","user_id":"b"}]}},"request":{"tool":"create_chat","user_ids":["b"]}}"#.utf8)
        let chat = try MessagePreview.decode(creation)
        precondition(chat?.recipient.name == "Ada Example" && chat!.details.contains("ada@example.invalid"))
        precondition(!chat!.details.contains("never-render"))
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
            "recipient":["kind":"group","name":topic.isEmpty ? "Alex Lee" : topic],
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
            "recipient":["kind":"channel","name":"Design › Product"],
            "expires":"2026-12-17T08:31:00Z","target":target,"request":request])
    }

    @MainActor static func testSessionChecks() async {
        let cases: [(String, String, String, Action?)] = [
            ("degraded", "offline", "Some Teams features are unavailable.", nil),
            ("identity_unverified", "identity_unverified", "We couldn't connect to Microsoft Teams. Try again later.", .verify),
            ("offline", "request_timeout", "We couldn't connect to Microsoft Teams. Try again later.", .verify),
            ("offline", "browser_unavailable", "Check that the selected browser is installed and opens, then try again.", .verify),
            ("offline", "browser_in_use", "Close the browser using the Teams MCP profile, then try again.", .verify),
            ("login_required", "login_required", "Sign-in required", .login),
            ("identity_mismatch", "identity_mismatch", "Account mismatch", nil)
        ]
        for server in ["active", "inactive"] {
            for (state, reason, message, action) in cases {
                var checked = false
                let model = MenuModel { arguments, _ in
                    if arguments == ["menu-setup"] {
                        precondition(server == "inactive")
                        return Data()
                    }
                    if arguments == ["menu-resume"] {
                        checked = true
                        return Data()
                    }
                    precondition(arguments == ["menu-status"])
                    if !checked {
                        return Data(#"{"server":"\#(server)","state":"unverified","last_verified_at":1797424200}"#.utf8)
                    }
                    let verified = state == "degraded"
                    return Data(#"{"server":"\#(server)","state":"\#(state)","last_error":"\#(reason)","verified":\#(verified)}"#.utf8)
                }
                await model.prepareForDisplay()
                precondition(model.sessionPresentation.0 == "Sign-in saved" && model.current.action == .verify)
                await model.performAction(.verify)
                let shown = model.sessionPresentation
                precondition(shown.0 == message || shown.2 == message)
                precondition(checked && model.current.lastError == reason && model.current.action == action)
                precondition(model.current.canEdit == (state == "degraded"))
            }
        }
    }

    @MainActor static func testLockAndRecovery() async throws {
        var calls: [[String]] = []
        var snapshot = #"{"server":"inactive","state":"login_required"}"#
        let model = MenuModel { args, _ in
            calls.append(args)
            switch args.first {
            case "menu-login": snapshot = #"{"server":"active","owner_only":true,"state":"ready","verified":true}"#
            case "menu-permissions":
                return Data(#"{"revision":"r1","chats":"none","send_chats":"none","channels":"none","send_channels":"none","activity":"none","saved":false,"review_exceptions":[],"active_review_groups":[],"grants":[]}"#.utf8)
            case "menu-remove": snapshot = #"{"server":"inactive","state":"login_required"}"#
            default: break
            }
            return Data(snapshot.utf8)
        }
        let page = PermissionPage()
        await model.refresh()
        await page.load(model)
        precondition(!page.open && calls == [["menu-status"]])
        model.browser = "edge"
        await model.performAction(.login)
        precondition(calls.suffix(3) == [["menu-setup"], ["menu-login", "--browser", "edge"], ["menu-status"]])
        precondition(model.current.canEdit && model.current.server == .inactive)
        await page.load(model)
        precondition(page.original?.chats == .off && page.original?.reviewExceptions.isEmpty == true)
        snapshot = #"{"server":"active","owner_only":true,"state":"degraded","verified":false,"last_verified_at":1797424200}"#
        await model.refresh()
        let count = calls.count
        await page.apply(.init(saved: true), model: model)
        await model.performAction(.http, port: 40615)
        await model.performAction(.remove)
        let secret = try? await model.token(regenerate: true)
        precondition(calls.count == count && secret == nil && !model.current.canEdit)
        snapshot = #"{"server":"active","owner_only":true,"state":"offline"}"#
        await model.refresh()
        model.confirmingRemoval = true
        await model.performAction(.remove)
        precondition(calls.suffix(2) == [["menu-remove", "--confirm"], ["menu-status"]])
        precondition(model.current.action == .login && !model.confirmingRemoval)
    }

    @MainActor static func main() async throws {
        await testLaunchAndRecovery()
        try await testHTTPHelperErrors()
        try testMenuIndicator()
        await testAutomaticStatus()
        await testSilentResume()
        await testNetworkRecoveryIgnoresAnOlderStatusRead(fromRecovery: false)
        await testNetworkRecoveryIgnoresAnOlderStatusRead(fromRecovery: true)
        await testNetworkLossBeforeDeferredRetry()
        await testClientStartsBetweenProbeAndNetworkRetry()
        await testSessionChecks()
        try testClientSetup()
        try await testLockAndRecovery()
        try testPermissionWarnings()
        try await testPicker()
        try await testFeedbackDrafts()
        try await testEnterApprovesOnlyTheSelectedDelete()
        try await testReceiptRefreshAndExpiry()
        try await testReceiptExpiresDuringStalledRead()
        try await testOldReceiptCannotConfirmANewComment()
        try await testUnrecordedCommentCannotInheritReceipt()
        try await testQueueCannotUndoReceipt()
        try await testLostDecisionReconcilesDraftsAtSameCount()
        try await testInitialReceiptReadRecoversWithNoProposals()
        try await testArrivalKeepsFeedbackEditor()
        try await testReplacementWhileSelectingAnotherProposal()
        try await testReopeningBeforeOldQueueReadFinishes()
        try await testDecisionWithoutFeedbackSurvivesEarlierReadFailure()
        try await testReviewQueue(approveMiddle: true)
        try await testReviewQueue(approveMiddle: false)
        try await testArrivalDuringDecision()
        try await testArrivalWhileOpeningPreview()
        try await testArrivalAfterLastRequestExpires()
        try await testMissingPreviewWithUnchangedCount()
        try await testExpiryWhileOpeningPreview()
        try await testReviewDuringRefresh()
        await testLostDecisionWhileOffline()
        await testCountDuringDecision(interrupted: false)
        await testCountDuringDecision(interrupted: true)
        await testStopWhileConnecting()
        await testFailedStopWhileConnecting()
        try await testStatusDuringSlowActions()
        try await testCountDuringClientSetup()
        try testPreviewContext()
        try await testEditMentionsStayInDetails()
        try await testReview()
        let active = Data(#"{"server":"active","state":"ready","verified":true,"last_verified_at":1797424200}"#.utf8)
        let first = Data(#"{"server":"active","state":"login_required","last_verified_at":null}"#.utf8)
        let inactive = Data(#"{"server":"inactive","state":"login_required"}"#.utf8)
        let unverified = Data(#"{"server":"inactive","state":"unverified"}"#.utf8)
        let historical = Data(#"{"server":"inactive","state":"unverified","last_verified_at":1797424200}"#.utf8)
        let verified = Data(#"{"server":"active","owner_only":true,"state":"ready","verified":true}"#.utf8)
        var calls: [String] = []
        var reply = active
        var fail = false
        let model = MenuModel { arguments, _ in
            let command = arguments.joined(separator: " ")
            calls.append(command)
            if fail && command != "menu-status" { throw CocoaError(.executableLoad) }
            return reply
        }
        await model.prepareForDisplay()
        precondition(calls == ["menu-status"])
        precondition(model.current.server == .active && model.current.action == nil)
        precondition(model.sessionPresentation.0 == "Signed in" && model.sessionPresentation.2.isEmpty)
        await model.performAction(.http, port: 40615)
        await model.performAction(.login)
        await model.performAction(.verify)
        try await model.quitHelper()
        precondition(calls == ["menu-status", "menu-quit"])
        reply = unverified
        await model.prepareForDisplay()
        precondition(!model.current.canEdit)
        reply = historical
        await model.performAction(.verify)
        let checked = model.current
        precondition(!checked.canEdit && checked.action == .verify)
        await model.prepareForDisplay()
        precondition(model.current == checked)
        let restarted = MenuModel { _, _ in historical }
        await restarted.prepareForDisplay()
        precondition(restarted.current == checked)
        var pending: CheckedContinuation<Data, Never>?
        let slow = MenuModel { _, _ in
            precondition(pending == nil)
            return await withCheckedContinuation { pending = $0 }
        }
        let refresh = Task { await slow.refresh() }
        while pending == nil { await Task.yield() }
        Task { pending?.resume(returning: historical) }
        await slow.prepareForDisplay()
        precondition(slow.current == checked && !slow.refreshing)
        await refresh.value
        // A saved sign-in is distinct from an unsuccessful verification.
        reply = unverified
        await model.prepareForDisplay()
        precondition(model.current.state == .unverified && model.sessionPresentation.0 == "Sign-in saved")
        fail = true
        await model.performAction(.verify)
        await model.refresh()
        precondition(!model.current.canEdit)
        precondition(model.current.action == .verify && model.failedAction == .verify)
        do {
            try await model.quitHelper()
            preconditionFailure("An unconfirmed shutdown must reach the menu")
        } catch {
            precondition(!model.stopping)
        }
        await model.prepareForDisplay()
        precondition(model.sessionPresentation.0 == "Couldn't connect")
        await model.performAction(.verify)
        precondition(model.current.action == .verify)
        let count = calls.count
        await model.performAction(.login)
        precondition(calls.count == count)
        fail = false
        reply = historical
        await model.performAction(.verify)
        precondition(calls.suffix(3) == ["menu-setup", "menu-resume", "menu-status"])
        precondition(!model.current.canEdit)
        let before = calls.count
        await model.performAction(.http, port: 40615)
        await model.performAction(.remove)
        precondition(calls.count == before)
        reply = first
        await model.refresh()
        await model.performAction(.login)
        precondition(calls.suffix(2) == ["menu-login", "menu-status"])
        reply = inactive
        await model.refresh()
        precondition(model.current.server == .inactive && model.current.action == .login)
        try await model.quitHelper()
        precondition(calls.last == "menu-quit")
        for invalid in ["[]", "malformed", #"{"server":"active","verified":true}"#] {
            reply = active
            await model.refresh()
            reply = Data(invalid.utf8)
            await model.refresh()
            precondition(model.current == .unavailable && model.current.action == nil)
        }
        let failedProbe = MenuModel { _, _ in throw CocoaError(.fileReadUnknown) }
        await failedProbe.refresh()
        precondition(failedProbe.current == .unavailable)
        precondition(failedProbe.sessionPresentation.0 == "Local status unavailable")
        for state in [Session.identityMismatch, .authenticating] {
            let item = SessionStatus(server: .active, state: state)
            precondition(item.action == nil)
        }
        if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--helper" {
            let helper = Helper(executable: URL(fileURLWithPath: CommandLine.arguments[2]))
            try await testReviewHelper(helper, dropReceipt: false)
            try await testReviewHelper(helper, dropReceipt: true)
            let home = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            defer { try? FileManager.default.removeItem(at: home) }
            let result = setenv("TEAMS_MCP_HOME", home.path, 1)
            precondition(result == 0)
            let panel = MenuModel(request: helper.run)
            await panel.prepareForDisplay()
            precondition(panel.current.server == .inactive)
            await panel.performAction(.http, port: expectedPort)
            precondition(panel.current.server == .inactive && !panel.current.canEdit)
            _ = try await helper.run(["menu-setup"], input: nil)
            await panel.refresh()
            precondition(panel.current.ownerOnly == true && !panel.current.canEdit)
            for args in [["menu-token"], ["menu-reset-http", "--confirm"], ["menu-http", "--port", "40615"],
                         ["menu-permissions"], ["menu-remove"]] {
                do {
                    _ = try await helper.run(args, input: Data("{}".utf8))
                    preconditionFailure("Unverified edit succeeded")
                } catch {}
            }
            let local = home.appendingPathComponent("p-work.http.json")
            precondition(!FileManager.default.fileExists(atPath: local.path))
            try await panel.quitHelper()
            await panel.refresh()
            precondition(panel.current.ownerOnly != true)
            panel.confirmingRemoval = true
            await panel.performAction(.remove)
            precondition(panel.settingsWarning == nil, "The helper must confirm removal")
            var token = String(repeating: "a", count: 64)
            var currentPort: UInt16?
            var running = false
            var occupied = true
            let synthetic = MenuModel { args, _ in
                switch args.first {
                case "menu-status":
                    var snapshot: [String: Any] = ["server": running ? "active" : "inactive", "state":"ready", "verified":true, "start_on_launch":running]
                    if let currentPort { snapshot["http_port"] = Int(currentPort) }
                    return try JSONSerialization.data(withJSONObject: snapshot)
                case "menu-http":
                    if occupied { occupied = false; throw StartError.portInUse }
                    currentPort = UInt16(args.last!)
                    running = true
                case "menu-stop": running = false
                case "menu-token":
                    if args.contains("--regenerate") { token = String(repeating: "b", count: 64) }
                    if currentPort == nil { currentPort = expectedPort }
                    return Data(token.utf8)
                default: preconditionFailure("Unexpected helper")
                }
                return Data()
            }
            await synthetic.refresh()
            await testHTTP(synthetic)

            let fixture = Data(#"{"browser":"chrome","chats":{"selected":["48:notes"]},"identity":{"user_id":"example","tenant_id":"org"},"mismatch":false}"#.utf8)
            try fixture.write(to: home.appendingPathComponent("p-work.json"))
            // Block launch in the disposable profile even on a Mac with Chrome.
            let browser = home.appendingPathComponent("p-work.browser")
            try FileManager.default.createDirectory(at: browser, withIntermediateDirectories: false,
                                                    attributes: [.posixPermissions: 0o700])
            try FileManager.default.createSymbolicLink(atPath: browser.appendingPathComponent("SingletonLock").path,
                                                       withDestinationPath: "synthetic-lock")
            // A saved identity alone must not start HTTP.
            for setupFirst in [false, true] {
                if setupFirst { _ = try await helper.run(["menu-setup"], input: nil) }
                await panel.refresh()
                precondition(panel.current.state == .unverified && panel.current.server == .inactive)
                await panel.performAction(.verify)
                precondition(panel.current.server == .inactive && panel.current.state == .offline)
                precondition(["browser_in_use", "browser_unavailable"].contains(panel.current.lastError ?? ""))
                let hint = panel.current.lastError == "browser_in_use" ? "Teams MCP profile" : "selected browser"
                precondition(panel.sessionPresentation.2.contains(hint))
                precondition(panel.current.action == .verify && !panel.current.canEdit)
                try await panel.quitHelper()
                await panel.refresh()
                precondition(panel.current.server == .inactive && panel.current.ownerOnly != true)
            }
            // Use the real helper and a blocked synthetic browser profile to
            // exercise the launch preference across two menu lifetimes.
            let saved = try JSONSerialization.data(withJSONObject: [
                "port": 41134, "token": token, "start_on_launch": true
            ])
            try saved.write(to: local)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: local.path)
            let restored = MenuModel(request: helper.run)
            await restored.restoreOnLaunch()
            precondition(restored.startup == .waiting && restored.current.state == .offline)
            precondition(restored.current.server == .inactive && restored.current.httpPort == 41134)
            await restored.cancelStart()
            precondition(restored.startup == nil && restored.current.startOnLaunch != true)
            try await restored.quitHelper()
            let next = MenuModel(request: helper.run)
            await next.restoreOnLaunch()
            precondition(next.current.ownerOnly == true && next.current.state == .offline)
            precondition(next.current.server == .inactive && next.startup == nil)
            try await next.quitHelper()
            let settings = try JSONSerialization.jsonObject(with: Data(contentsOf: local)) as! [String: Any]
            precondition(settings["start_on_launch"] as? Bool == false)
            precondition(settings["token"] as? String == token && settings["port"] as? Int == 41134)
        }
        if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--demo" {
            let folder = URL(fileURLWithPath: CommandLine.arguments[2])
            _ = NSApplication.shared
            NSApp.setActivationPolicy(.accessory)
            let offline = #"{"server":"active","owner_only":true,"state":"offline","http_port":41134}"#
            for (name, edit) in [("port-edit-restored", "41200"), ("port-edit-empty", "")] {
                let panel = await recoveredPortPanel(edit: edit, collapsed: false, interruptions: [offline])
                try save(panel, at: folder.appendingPathComponent(name + "-demo.png"), appearance: .aqua)
            }
            var reviewHeights: [String: CGFloat] = [:]
            for (name, data, expanded) in [
                ("queued", queued, false), ("review", queued, false), ("review-long", queued, false),
                ("review-feedback", queued, false), ("review-queue", queued, false), ("review-queue-collapsed", queued, false),
                ("review-long-expanded", queued, false), ("review-image", queued, false),
                ("review-group", queued, false), ("review-group-expanded", queued, false),
                ("permissions-picker", active, false), ("permissions-actions", active, false),
                ("permissions-review", active, false), ("permissions", active, false), ("permissions-custom", active, false),
                ("permissions-enable", active, false), ("permissions-empty", active, false),
                ("menu-login", first, false), ("inactive", inactive, false),
                ("unverified", unverified, false), ("verified", verified, false),
                ("connecting", Data(#"{"server":"active","owner_only":true,"state":"authenticating"}"#.utf8), false),
                ("offline", Data(#"{"server":"active","http_port":40615,"state":"offline"}"#.utf8), false),
                ("browser-busy", Data(#"{"server":"active","http_port":40615,"state":"offline","last_error":"browser_in_use"}"#.utf8), false),
                ("browser-missing", Data(#"{"server":"active","owner_only":true,"state":"offline","last_error":"browser_unavailable"}"#.utf8), false),
                ("mismatch", Data(#"{"server":"active","state":"identity_mismatch"}"#.utf8), false),
                ("active", active, false), ("setup", verified, true), ("setup-active", active, true),
                ("http", Data(#"{"server":"active","http_port":40615,"start_on_launch":true,"state":"ready","verified":true,"last_verified_at":1797424200}"#.utf8), true),
                ("http-start", Data(#"{"server":"inactive","http_port":40615,"state":"unverified","last_verified_at":1797424200}"#.utf8), true),
                ("setup-unavailable", Data(#"{"server":"unavailable"}"#.utf8), true)
            ] {
                // Views from a previous render can still observe status changes.
                // Give each panel its own status and approval queue.
                var reply = data
                var demoQueue: [Data] = []
                let model = MenuModel { arguments, input in
                    switch arguments {
                    case ["menu-status"]: return data
                    case ["menu-review"]:
                        let data = try summaries(demoQueue)
                        guard name == "review-feedback" else { return data }
                        var snapshot = try JSONSerialization.jsonObject(with: data) as! [String:Any]
                        snapshot["receipt"] = ["operation_id":"previous", "received":true, "expires":Date.now.addingTimeInterval(300).ISO8601Format()]
                        return try JSONSerialization.data(withJSONObject: snapshot)
                    case ["menu-preview"]:
                        let id = try JSONDecoder().decode(String.self, from: input!)
                        return try demoQueue.first { try MessagePreview.decode($0)?.operationId == id }!
                    default: return reply
                    }
                }
                await model.refresh()
                let setup = ClientSetup(status: model.current)
                setup.isExpanded = expanded
                let page = PermissionPage()
                if name.hasPrefix("permissions") {
                    var state: [String: Any] = ["chats":"all", "channels":"all", "send_chats":"none", "send_channels":"none",
                                               "activity":"scoped", "saved":false, "review_exceptions":[], "active_review_groups":[], "grants":[], "revision":"demo"]
                    if name == "permissions-picker" { state["chats"] = ["selected":["19:alpha@thread.v2","19:design@thread.v2"]] }
                    if ["permissions-custom", "permissions-actions", "permissions-enable"].contains(name) {
                        state["review_exceptions"] = ["reply", "add_reaction", "read_state"]
                    }
                    if ["permissions-custom", "permissions-enable"].contains(name) {
                        state["grants"] = [["permission":"react", "conversation_id":"19:alpha@thread.v2"]]
                        state["active_review_groups"] = ["add_reaction","remove_reaction"]
                    }
                    if name == "permissions-empty" { state["chats"] = "none"; state["channels"] = "none" }
                    if name == "permissions-review" { state["send_chats"] = "all" }
                    reply = try JSONSerialization.data(withJSONObject: state)
                    await page.load(model)
                    if name == "permissions-picker" {
                        page.picker = ConversationSelection(directory: .chats, selected: page.original!.chats.ids)
                        page.picker?.append(sampleChats)
                    }
                    if name == "permissions-actions" {
                        page.picker = ConversationSelection(directory: .chats, selected: [], actions: true)
                        page.actionTarget = sampleChats.items.first
                    }
                    if name == "permissions-enable" { page.exceptionsExpanded = true }
                }
                let review = MessageReviewPage()
                if name.hasPrefix("review") {
                    if name.hasPrefix("review-queue") {
                        demoQueue = try [groupPreview(), sampleMessage, channelPreview()]
                    } else if name.hasPrefix("review-group") {
                        demoQueue = [try groupPreview()]
                    } else if name == "review" || name == "review-feedback" {
                        demoQueue = [sampleMessage]
                    } else {
                        demoQueue = [try channelPreview(long: name.hasPrefix("review-long"))]
                    }
                    await review.load(model)
                    precondition(review.preview != nil, "Missing preview in \(name)")
                    if name.hasPrefix("review-queue") {
                        await review.select("proposal-1", model: model)
                        if name.hasSuffix("-collapsed") { await review.select("proposal-1", model: model) }
                    }
                    if name == "review-feedback", let item = review.preview {
                        review.addFeedback(for: item)
                        review.feedback(for: item)?.wrappedValue = "Shorten this to two sentences."
                    }
                    review.expanded = name.hasSuffix("-expanded")
                }
                let panel = Panel(model: model, setup: setup, permissions: page, review: review, quit: {})
                if review.open {
                    reviewHeights[name] = NSHostingView(rootView: panel).fittingSize.height
                }
                try save(panel, at: folder.appendingPathComponent(name + ".png"), appearance: .aqua)
                try save(panel, at: folder.appendingPathComponent(name + "-dark.png"), appearance: .darkAqua)
            }
            precondition(reviewHeights["review"]! < reviewHeights["review-queue"]!)
            precondition(reviewHeights["review-queue-collapsed"]! < reviewHeights["review-queue"]!)
            for name in ["review-group", "review-long"] {
                let expanded = reviewHeights[name + "-expanded"]!
                precondition(reviewHeights[name]! < expanded && expanded < 600)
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

extension MenuTests {
    @MainActor static func testHTTPHelperErrors() async throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: file) }
        let script = """
        #!/bin/sh
        case "$3" in
            41134) echo 'teams-mcp: http_port_in_use' >&2 ;;
            41135) echo 'teams-mcp: profile_unavailable' >&2 ;;
            41136) echo 'teams-mcp: http_unavailable' >&2 ;;
            *) echo 'teams-mcp: profile_unavailable' >&2; echo 'unexpected detail' >&2 ;;
        esac
        exit 1
        """
        try Data(script.utf8).write(to: file)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: file.path)
        let helper = Helper(executable: file)
        let failures: [(Int, StartError)] = [(41134, .portInUse), (41135, .profileUnavailable), (41136, .httpUnavailable)]
        for (port, reason) in failures {
            do {
                _ = try await helper.run(["menu-http", "--port", String(port)], input: nil)
                preconditionFailure("Failed start reported success")
            } catch {
                precondition(error as? StartError == reason, "Unrecognized failure on port \(port)")
            }
        }
        do {
            _ = try await helper.run(["menu-http", "--port", "41137"], input: nil)
            preconditionFailure("Failed start reported success")
        } catch let error as CocoaError {
            precondition(error.code == .executableLoad)
        }
    }

    @MainActor static func testStartFailureMessages(verified: String) async {
        let failures: [(Error, String)] = [
            (StartError.profileUnavailable, "local profile"),
            (StartError.httpUnavailable, "port 41135"),
            (StartError.portInUse, "Port 41135 is in use"),
            (CocoaError(.executableLoad), "Check the port and your Teams session")
        ]
        for (error, hint) in failures {
            let model = MenuModel { args, _ in
                if args == ["menu-status"] { return Data(verified.utf8) }
                precondition(args == ["menu-http", "--port", "41135"])
                throw error
            }
            await model.refresh()
            await model.performAction(.http, port: 41135)
            await model.prepareForDisplay()
            let panel = Panel(model: model, setup: ClientSetup(model: model),
                              permissions: PermissionPage(), review: MessageReviewPage()) {}
            precondition(panel.serverStatus.2.contains(hint), "Missing start guidance: \(hint)")
            precondition(panel.setup.port == 41135 && panel.startButton?.title == "Retry")
        }
    }

    private static let stoppedWithSavedPort = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":41134}"#

    @MainActor static func testReopenDuringStart(verified: String, interruptions: [String]) async {
        var pending: CheckedContinuation<Void, Never>?
        var saving: CheckedContinuation<Void, Never>?
        var ports: [String] = []
        var state = verified
        let model = MenuModel { arguments, _ in
            if arguments == ["menu-status"] { return Data(state.utf8) }
            if arguments == ["menu-stop"] {
                await withCheckedContinuation { saving = $0 }
                state = interruptions.first ?? stoppedWithSavedPort
                return Data()
            }
            precondition(arguments.first == "menu-http")
            ports.append(arguments.last!)
            if ports.count == 1 {
                await withCheckedContinuation { pending = $0 }
                throw StartError.portInUse
            }
            throw CocoaError(.executableLoad)
        }
        func reopen() async -> ClientSetup {
            await model.prepareForDisplay()
            return ClientSetup(model: model)
        }
        let setup = await reopen()
        setup.portText = "41135"
        let start = Task { await model.performAction(.http, port: setup.port) }
        await waitFor { pending != nil }
        let reopened = await reopen()
        pending?.resume()
        await start.value
        await model.performAction(.http, port: reopened.port)
        precondition(ports == ["41135", "41135"], "Retry changed the port while the panel was closed")
        let afterFailure = await reopen()
        precondition(afterFailure.port == 41135)
        afterFailure.portText = "41136"
        let open = await reopen()
        precondition(open.port == 41135 && model.current.httpPort == 41134)
        open.isExpanded = true
        open.portText = "41136"
        let cancel = Task { await model.cancelStart() }
        await waitFor { saving != nil }
        precondition(!model.canRunAction, "Reset and removal must be disabled during cancellation")
        precondition(open.portText == "41134", "Cancel Start must restore the saved port before the save finishes")
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        open.copyURL(to: board)
        precondition(board.string(forType: .string) == "http://127.0.0.1:41134/mcp")
        open.portText = "41137"
        saving?.resume()
        await cancel.value
        for next in (interruptions + [stoppedWithSavedPort]).dropFirst() {
            precondition(!open.isExpanded)
            if model.current.httpSettingsInvalid == true { precondition(open.url == nil) }
            state = next
            await model.refresh()
        }
        precondition(open.isExpanded && open.port == 41137, "A late save must preserve a new port edit")
        open.copyURL(to: board)
        precondition(board.string(forType: .string) == "http://127.0.0.1:41137/mcp")
        let cancelled = await reopen()
        precondition(cancelled.port == 41134)
    }

    @MainActor static func testPortConflictAfterDelayedVerification(saved: String, verified: String, running: String) async {
        var status = saved
        var verification: CheckedContinuation<Void, Never>?
        var attempts: [String] = []
        let model = MenuModel { arguments, _ in
            switch arguments.first {
            case "menu-status": return Data(status.utf8)
            case "menu-setup": break
            case "menu-resume":
                precondition(verification == nil)
                await withCheckedContinuation { verification = $0 }
                status = verified
            case "menu-http":
                precondition(status == verified && arguments.count == 3 && arguments[1] == "--port")
                attempts.append(arguments[2])
                if attempts.count == 1 { throw StartError.portInUse }
                precondition(arguments[2] == "41135")
                status = running.replacingOccurrences(of: "41134", with: "41135")
            default: preconditionFailure("Unexpected startup command")
            }
            return Data()
        }
        func openPanel() async -> Panel {
            await model.prepareForDisplay()
            return Panel(model: model, setup: ClientSetup(model: model),
                         permissions: PermissionPage(), review: MessageReviewPage()) {}
        }

        let launch = Task { await model.restoreOnLaunch() }
        await waitFor { verification != nil }
        precondition(model.startup == .waiting && attempts.isEmpty)
        precondition(!model.canRunAction, "Removal must be disabled while Teams verifies")
        verification?.resume()
        await launch.value
        precondition(attempts == ["41134"] && model.current.server == .inactive)
        precondition(model.current.httpPort == 41134 && model.current.startOnLaunch == true)

        let first = await openPanel()
        precondition(model.canRunAction)
        precondition(first.serverStatus.2.contains("Port 41134 is in use"))
        let reopened = await openPanel()
        precondition(reopened.serverStatus.2.contains("Port 41134 is in use"))
        precondition(reopened.setup.port == 41134 && attempts == ["41134"])
        precondition(reopened.showsCancelStart && reopened.startButton?.title == "Retry")

        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        reopened.setup.isExpanded = true
        reopened.setup.copyURL(to: board)
        precondition(board.string(forType: .string) == "http://127.0.0.1:41134/mcp")

        reopened.setup.portText = "41135"
        precondition(reopened.startButton?.enabled == true)
        let previous = model.current
        await model.performAction(.http, port: reopened.setup.port)
        reopened.statusChanged(from: previous, to: model.current)
        precondition(attempts == ["41134", "41135"] && model.current.isReady && model.urlChanged)
        precondition(model.current.httpPort == 41135 && model.startup == nil)

        reopened.setup.copyURL(to: board)
        precondition(board.string(forType: .string) == "http://127.0.0.1:41135/mcp")
    }

    @MainActor static func recoveredPortPanel(edit: String, collapsed: Bool, interruptions: [String]) async -> Panel {
        var state = stoppedWithSavedPort
        let model = MenuModel { arguments, _ in
            if arguments == ["menu-token"] { return Data(String(repeating: "a", count: 64).utf8) }
            precondition(arguments == ["menu-status"], "Recovery must not start HTTP")
            return Data(state.utf8)
        }
        await model.refresh()
        let setup = ClientSetup(model: model)
        let panel = Panel(model: model, setup: setup, permissions: PermissionPage(), review: MessageReviewPage()) {}
        setup.isExpanded = true
        setup.portText = edit
        await setup.token(.reveal, model: model)
        precondition(setup.revealedToken != nil)
        if collapsed { setup.isExpanded = false }
        for next in interruptions + [stoppedWithSavedPort] {
            let previous = model.current
            state = next
            await model.refresh()
            panel.statusChanged(from: previous, to: model.current)
            precondition(setup.revealedToken == nil)
            if next != stoppedWithSavedPort { precondition(!setup.isExpanded) }
        }
        return panel
    }

    @MainActor static func testPortEditBeforeFirstStart() async {
        let offline = #"{"server":"active","owner_only":true,"state":"offline","http_port":41134}"#
        let unreadable = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_settings_invalid":true}"#
        let cases = [("41200", false, [offline]), ("41200", true, [unreadable]),
                     ("", false, [offline, unreadable]), (String(expectedPort), false, [unreadable, offline])]
        for (edit, collapsed, interruptions) in cases {
            let panel = await recoveredPortPanel(edit: edit, collapsed: collapsed, interruptions: interruptions)
            precondition(panel.setup.isExpanded == !collapsed, "Restore the interrupted editor unless the owner collapsed it")
            precondition(panel.setup.portText == edit)
            precondition(panel.startButton?.enabled == !edit.isEmpty)
            precondition(panel.setup.url == (edit.isEmpty ? nil : "http://127.0.0.1:\(edit)/mcp"))
            let reopened = ClientSetup(model: panel.model)
            precondition(!reopened.isExpanded && reopened.port == 41134)
        }
    }

    @MainActor static func testPortRetryAfterStatusFailure(saved: String, verified: String, running: String) async {
        let unreadable = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_settings_invalid":true}"#
        let cases: [(UInt16, UInt16, [String])] = [
            (41135, 41135, ["unavailable"]), (expectedPort, expectedPort, ["unavailable"]),
            (41135, 41135, [saved]), (expectedPort, expectedPort, [saved]),
            (41135, 41134, ["unavailable"]), (41135, 41134, [saved]), (41135, 41136, [saved]),
            (41135, 41135, [unreadable]), (41135, 41136, [unreadable]),
            (41135, 41136, [unreadable, "unavailable"])
        ]
        for (busyPort, editedPort, interruptions) in cases {
            var state = verified
            var attempted: [String] = []
            let model = MenuModel { arguments, _ in
                if arguments == ["menu-status"] { return Data(state.utf8) }
                precondition(arguments.first == "menu-http")
                attempted.append(arguments.last!)
                if attempted.count == 1 { throw StartError.portInUse }
                state = running.replacingOccurrences(of: "41134", with: String(editedPort))
                return Data()
            }
            await model.refresh()
            func panel() -> Panel {
                let setup = ClientSetup(model: model)
                return Panel(model: model, setup: setup, permissions: PermissionPage(), review: MessageReviewPage()) {}
            }
            let open = panel()
            let setup = open.setup
            setup.isExpanded = true
            setup.portText = String(busyPort)
            await model.performAction(.http, port: setup.port)
            precondition(model.attemptedPort == busyPort)
            if editedPort != busyPort { setup.portText = String(editedPort) }
            for interruption in interruptions {
                let previous = model.current
                state = interruption
                await model.refresh()
                open.statusChanged(from: previous, to: model.current)
                precondition(!setup.isExpanded)
            }
            let interrupted = model.current
            let reopened = panel()
            state = verified
            await model.refresh()
            open.statusChanged(from: interrupted, to: model.current)
            reopened.statusChanged(from: interrupted, to: model.current)
            precondition(reopened.setup.port == busyPort)
            precondition(setup.isExpanded == (editedPort != busyPort),
                         "Only a port edit made after the last attempt should reopen Client Setup")
            await model.performAction(.http, port: setup.port)
            precondition(attempted == [String(busyPort), String(editedPort)] && model.current.isReady)
        }
    }

    @MainActor static func testOwnerTakesOverLaunch(verified: String) async {
        for quitting in [false, true] {
            var state = #"{"server":"unavailable"}"#
            var attempts: [String] = []
            let model = MenuModel { args, _ in
                if args == ["menu-status"] { return Data(state.utf8) }
                if args == ["menu-quit"] { return Data() }
                precondition(args.first == "menu-http")
                attempts.append(args.last!)
                throw StartError.portInUse
            }
            await model.restoreOnLaunch(sleep: { _ in
                state = verified
                if quitting {
                    try await model.quitHelper()
                } else {
                    await model.prepareForDisplay()
                    await model.performAction(.http, port: 41135)
                }
            })
            precondition(attempts == (quitting ? [] : ["41135"]), "Automatic start overrode owner action")
        }
    }

    @MainActor static func testManualStartAfterTimeout(saved: String, verified: String, running: String) async {
        for lateReply in [false, true] {
            let launch = ContinuousClock.now
            var now = launch
            var state = #"{"server":"unavailable"}"#
            var startRequested = false
            let model = MenuModel { args, _ in
                switch args.first {
                case "menu-status":
                    if lateReply && now >= launch + .seconds(9) && state == #"{"server":"unavailable"}"# {
                        now = launch + .seconds(11)
                        state = saved
                    }
                    return Data(state.utf8)
                case "menu-setup": break
                case "menu-resume": state = verified
                case "menu-http":
                    precondition(startRequested, "Late recovery started HTTP without the owner")
                    precondition(args.last == "41136", "Retry lost the port edited after the timeout")
                    state = running.replacingOccurrences(of: "41134", with: "41136")
                default: preconditionFailure("Unexpected recovery command")
                }
                return Data()
            }
            await model.restoreOnLaunch(now: { now }, sleep: { now += $0 })
            precondition(now == launch + .seconds(lateReply ? 11 : 10))
            if !lateReply { state = saved }
            await model.prepareForDisplay()
            let panel = Panel(model: model, setup: ClientSetup(model: model),
                              permissions: PermissionPage(), review: MessageReviewPage()) {}
            precondition(panel.showsCancelStart && panel.startButton?.enabled == false)
            precondition(panel.serverStatus.2.contains("Retry under Microsoft Teams"))
            state = saved.replacingOccurrences(of: "unverified", with: "identity_mismatch")
            await model.refresh()
            precondition(!panel.serverStatus.2.contains("Retry under Microsoft Teams"), "No such action for an account mismatch")
            state = saved.replacingOccurrences(of: "unverified", with: "login_required")
            await model.refresh()
            precondition(panel.serverStatus.2.contains("Sign in"))
            state = saved
            await model.refresh()
            await model.performAction(.verify)
            await model.refresh()
            precondition(model.current.startOnLaunch == true && model.current.server == .inactive)
            precondition(panel.startButton?.enabled == true && panel.startButton?.title == "Retry")
            panel.setup.portText = "41136"
            let ready = model.current
            state = lateReply ? saved : #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_settings_invalid":true}"#
            await model.refresh()
            let interrupted = model.current
            panel.statusChanged(from: ready, to: interrupted)
            state = verified
            await model.refresh()
            panel.statusChanged(from: interrupted, to: model.current)
            startRequested = true
            await model.performAction(.http, port: panel.setup.port)
            precondition(model.current.isReady)
        }
    }

    @MainActor static func testUnreadableLaunchSettings(saved: String, verified: String) async {
        let unreadable = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_settings_invalid":true}"#
        let disabled = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":41134}"#
        // A broken HTTP configuration still needs a verified owner to reset it.
        var connected = false
        let broken = MenuModel { args, _ in
            switch args.first {
            case "menu-status":
                return Data((connected ? unreadable :
                    #"{"server":"inactive","state":"unverified","http_settings_invalid":true}"#).utf8)
            case "menu-setup": break
            case "menu-resume": connected = true
            default: preconditionFailure("Invalid settings must block HTTP")
            }
            return Data()
        }
        await broken.restoreOnLaunch()
        precondition(broken.current.canEdit && broken.current.server == .inactive)
        precondition(broken.startup == .settingsUnavailable)

        enum Outage { case atLaunch, duringDelay, afterVerification }
        for outage in [Outage.atLaunch, .duringDelay, .afterVerification] {
            for enabled in [true, false] {
                let recovered = enabled ? verified : disabled
                var state = switch outage {
                case .atLaunch: unreadable
                case .duringDelay: #"{"server":"unavailable"}"#
                case .afterVerification: saved
                }
                let model = MenuModel { args, _ in
                    switch args.first {
                    case "menu-status": return Data(state.utf8)
                    case "menu-setup": break
                    case "menu-resume": state = unreadable
                    case "menu-stop": state = disabled
                    default: preconditionFailure("Settings recovery must not start HTTP")
                    }
                    return Data()
                }
                await model.restoreOnLaunch(sleep: { _ in
                    precondition(outage == .duringDelay)
                    state = unreadable
                    await model.prepareForDisplay()
                    state = recovered
                })
                precondition(model.current.httpSettingsInvalid == true)
                state = recovered
                await model.prepareForDisplay()
                let panel = Panel(model: model, setup: ClientSetup(model: model),
                                  permissions: PermissionPage(), review: MessageReviewPage()) {}
                precondition(panel.showsCancelStart == enabled, "Missing startup choice after settings recovery")
                precondition(panel.startButton?.title == (enabled ? "Retry" : "Start Server"))
                if enabled { await model.cancelStart() }
                precondition(!panel.showsCancelStart && model.current.startOnLaunch != true)
            }
        }
    }

    @MainActor static func testStartupStatusFailures(saved: String, verified: String, running: String) async {
        // A transient probe failure can occur before or just after verification.
        for unavailableAt in [[1], [2], [2, 3], Array(1...7)] {
            var state = saved
            var probes = 0
            var starts = 0
            let interrupted = MenuModel { args, _ in
                switch args.first {
                case "menu-status":
                    probes += 1
                    return Data((unavailableAt.contains(probes) ? #"{"server":"unavailable"}"# : state).utf8)
                case "menu-setup": break
                case "menu-resume": state = verified
                case "menu-http":
                    precondition(state == verified && args == ["menu-http", "--port", "41134"])
                    starts += 1
                    state = running
                default: preconditionFailure("Unexpected automatic action")
                }
                return Data()
            }
            var time = ContinuousClock.now
            await interrupted.restoreOnLaunch(now: { time }, sleep: { time += $0 })
            await interrupted.prepareForDisplay()
            await interrupted.refresh()
            if unavailableAt.count == 2 {
                precondition(interrupted.current.canEdit && interrupted.startup == .failed && starts == 0)
            } else {
                precondition(interrupted.current.isReady && starts == 1 && interrupted.startup == nil)
            }
        }

        // A later refresh can offer recovery but cannot start HTTP.
        let recoveryCases: [(String, MenuModel.Startup?)] = [
            (verified, .timedOut), (#"{"server":"inactive","state":"unverified"}"#, nil),
            (running, nil)
        ]
        for (recovered, expected) in recoveryCases {
            var state = #"{"server":"unavailable"}"#
            let delayed = MenuModel { arguments, _ in
                if arguments == ["menu-stop"] { throw CocoaError(.fileWriteOutOfSpace) }
                precondition(arguments == ["menu-status"])
                return Data(state.utf8)
            }
            var time = ContinuousClock.now
            await delayed.restoreOnLaunch(now: { time }, sleep: { time += $0 })
            state = recovered
            await delayed.prepareForDisplay()
            await delayed.refresh()
            precondition(delayed.startup == expected)
            if expected == .timedOut {
                let setup = ClientSetup(model: delayed)
                setup.portText = "41136"
                await delayed.cancelStart()
                precondition(delayed.startup == .cancelFailed)
                precondition(setup.port == 41134, "A failed save after a timeout must still discard the edit")
            }
        }

        // A lost status reply does not undo a successful lifecycle command.
        for action in [Action.stop, .remove, .http] {
            var state = action == .http ? verified : running
            let lifecycle = MenuModel { args, _ in
                if args == ["menu-status"] { return Data(state.utf8) }
                precondition(args.first == action.rawValue)
                state = #"{"server":"unavailable"}"#
                return Data()
            }
            await lifecycle.refresh()
            lifecycle.confirmingRemoval = action == .remove
            await lifecycle.performAction(action, port: 41134)
            precondition(lifecycle.current.server == .unavailable && lifecycle.startup == nil)
            switch action {
            case .remove: state = #"{"server":"inactive","state":"login_required"}"#
            case .stop: state = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":41134}"#
            default: state = saved
            }
            await lifecycle.refresh()
            precondition(lifecycle.startup == (action == .http ? .unexpectedExit : nil))
        }

        var stopAttempts = 0
        var state = running
        let retryStop = MenuModel { args, _ in
            if args == ["menu-status"] { return Data(state.utf8) }
            precondition(args == ["menu-stop"])
            stopAttempts += 1
            if stopAttempts == 1 {
                state = verified
                throw CocoaError(.fileWriteOutOfSpace)
            }
            state = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":41134}"#
            return Data()
        }
        await retryStop.refresh()
        await retryStop.performAction(.stop)
        await retryStop.prepareForDisplay()
        precondition(retryStop.current.server == .inactive && retryStop.current.startOnLaunch == true)
        precondition(retryStop.startup == .cancelFailed && retryStop.failedAction == .stop)
        await retryStop.cancelStart()
        precondition(stopAttempts == 2 && retryStop.current.startOnLaunch != true)
        precondition(retryStop.startup == nil && retryStop.failedAction == nil)
    }

    @MainActor static func testCancelAfterUnreadableSettings(running: String, verified: String) async {
        let offline = #"{"server":"inactive","state":"login_required","http_port":41134,"start_on_launch":true}"#
        for stoppingServer in [true, false] {
            for stillEnabled in [true, false] {
                var state = stoppingServer ? running : offline
                var unreadable = true
                let model = MenuModel { args, _ in
                    if args == ["menu-status"] { return Data(state.utf8) }
                    precondition(args == ["menu-stop"])
                    if unreadable {
                        state = #"{"server":"inactive","state":"login_required","http_settings_invalid":true}"#
                        throw CocoaError(.fileReadNoPermission)
                    }
                    state = #"{"server":"inactive","state":"login_required","http_port":41134}"#
                    return Data()
                }
                await model.restoreOnLaunch()
                if stoppingServer { await model.performAction(.stop) }
                else { await model.cancelStart() }
                await model.prepareForDisplay()
                precondition(model.current.httpSettingsInvalid == true)
                unreadable = false
                state = stillEnabled ? (stoppingServer ? verified : offline)
                    : #"{"server":"inactive","state":"login_required","http_port":41134}"#
                await model.refresh()
                if stillEnabled {
                    precondition(model.startup == .cancelFailed, "Lost Cancel Start after settings recovered")
                    await model.cancelStart()
                }
                precondition(model.startup == nil && model.current.startOnLaunch != true)
            }
        }
    }

    @MainActor static func testCancelDiscardsInterruptedPortEdit(
        verified: String, running: String, interruption: String, cancelBeforeStatusChange: Bool
    ) async {
        var state = verified
        var ports: [String] = []
        let model = MenuModel { arguments, _ in
            switch arguments.first {
            case "menu-status": return Data(state.utf8)
            case "menu-http":
                ports.append(arguments.last!)
                if ports.count == 1 { throw StartError.portInUse }
                state = running
                return Data()
            case "menu-stop": throw CocoaError(.fileReadNoPermission)
            default: preconditionFailure("Unexpected command")
            }
        }
        await model.refresh()
        await model.performAction(.http, port: 41135)
        let panel = Panel(model: model, setup: ClientSetup(model: model),
                          permissions: PermissionPage(), review: MessageReviewPage()) {}
        panel.setup.isExpanded = true
        panel.setup.portText = "41136"

        let ready = model.current
        state = interruption
        await model.refresh()
        // SwiftUI can deliver the poll to the panel after the queued click.
        if cancelBeforeStatusChange { await model.cancelStart() }
        panel.statusChanged(from: ready, to: model.current)
        precondition(!panel.setup.isExpanded)
        if !cancelBeforeStatusChange { await model.cancelStart() }
        if model.current.httpSettingsInvalid == true {
            precondition(panel.showsCancelStart)
            precondition(panel.setup.url == nil && ClientSetup(model: model).url == nil,
                         "Unreadable settings must not supply a default URL after cancellation")
        }

        let interrupted = model.current
        state = verified
        await model.refresh()
        panel.statusChanged(from: interrupted, to: model.current)
        precondition(panel.showsCancelStart && panel.serverStatus.2.contains("Couldn’t save"))
        precondition(panel.setup.port == 41134, "Recovery restored a port edit discarded by Cancel Start")
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        panel.setup.copyURL(to: board)
        precondition(board.string(forType: .string) == "http://127.0.0.1:41134/mcp")
        precondition(panel.startButton?.enabled == true)
        await model.performAction(.http, port: panel.setup.port)
        precondition(ports == ["41135", "41134"])
    }

    @MainActor static func testCancelBetweenPanelUpdates(verified: String) async {
        var state = verified
        let model = MenuModel { arguments, _ in
            switch arguments {
            case ["menu-status"]: return Data(state.utf8)
            case ["menu-http", "--port", "41135"]: throw StartError.portInUse
            case ["menu-stop"]:
                state = verified
                throw CocoaError(.fileWriteNoPermission)
            default: preconditionFailure("Unexpected command")
            }
        }
        await model.refresh()
        await model.performAction(.http, port: 41135)
        let setup = ClientSetup(model: model)
        setup.portText = "41136"
        let lastRendered = model.current
        state = #"{"server":"unavailable"}"#
        await model.refresh()
        await model.cancelStart()
        // SwiftUI has no change to deliver when both rendered snapshots match.
        precondition(model.current == lastRendered)
        precondition(setup.url == "http://127.0.0.1:41134/mcp", "Cancel must recover without a panel update")
    }

    @MainActor static func testStartAfterFailedStop(running: String, verified: String) async {
        var state = running
        let model = MenuModel { args, _ in
            if args == ["menu-status"] { return Data(state.utf8) }
            if args == ["menu-stop"] {
                state = verified
                throw CocoaError(.fileWriteNoPermission)
            }
            precondition(args == ["menu-http", "--port", "41134"])
            state = running
            return Data()
        }
        await model.refresh()
        await model.performAction(.stop)
        let panel = Panel(model: model, setup: ClientSetup(status: model.current),
                          permissions: PermissionPage(), review: MessageReviewPage()) {}
        precondition(panel.showsCancelStart)
        precondition(panel.startButton?.title == "Start Server" && panel.startButton?.enabled == true)
        await model.performAction(.http, port: panel.setup.port)
        precondition(model.current.isReady && panel.startButton == nil && !panel.showsCancelStart)
    }

    @MainActor static func testResetAfterPortEdit(verified: String, lostStatus: Bool) async {
        let damaged = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_settings_invalid":true}"#
        let reset = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":\#(expectedPort)}"#
        var recoveryStatus = damaged
        let recovery = MenuModel { args, _ in
            if args == ["menu-reset-http", "--confirm"] {
                recoveryStatus = lostStatus ? "unavailable" : reset
                return Data()
            }
            if args == ["menu-http", "--port", "41135"] { throw StartError.portInUse }
            precondition(args == ["menu-status"])
            return Data(recoveryStatus.utf8)
        }
        await recovery.restoreOnLaunch()
        await recovery.performAction(.http, port: expectedPort)
        recovery.confirmingReset = true
        recovery.confirmingReset = false
        await recovery.performAction(.resetHTTP)
        precondition(recoveryStatus == damaged && recovery.current.httpSettingsInvalid == true)
        recoveryStatus = verified
        await recovery.refresh()
        await recovery.performAction(.http, port: 41135)
        let beforeDamage = recovery.current
        let editing = Panel(model: recovery, setup: ClientSetup(model: recovery),
                            permissions: PermissionPage(), review: MessageReviewPage()) {}
        editing.setup.portText = "41136"
        recoveryStatus = damaged
        await recovery.refresh()
        let beforeReset = recovery.current
        editing.statusChanged(from: beforeDamage, to: beforeReset)
        recovery.confirmingReset = true
        await recovery.performAction(.resetHTTP)
        editing.statusChanged(from: beforeReset, to: recovery.current)
        if lostStatus {
            let unavailable = recovery.current
            precondition(unavailable.server == .unavailable)
            recoveryStatus = reset
            await recovery.refresh()
            editing.statusChanged(from: unavailable, to: recovery.current)
        }
        precondition(editing.setup.port == expectedPort, "A reset must discard the interrupted edit")
        precondition(recovery.current.httpSettingsInvalid != true && recovery.current.canEdit && recovery.current.server == .inactive)
        precondition(!recovery.confirmingReset && recovery.current.startOnLaunch != true)
    }

    @MainActor static func openSettingsPrompt(
        _ action: Action, model: MenuModel, afterConflict: Bool = true, setStatus: (String) -> Void
    ) async -> Panel {
        await model.refresh()
        if afterConflict { await model.performAction(.http, port: 41135) }
        let panel = Panel(model: model, setup: ClientSetup(model: model),
                          permissions: PermissionPage(), review: MessageReviewPage()) {}
        panel.setup.isExpanded = true
        panel.setup.portText = "41200"
        if action == .resetHTTP {
            setStatus(#"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_settings_invalid":true}"#)
            await model.refresh()
            model.confirmingReset = true
        } else {
            model.confirmingRemoval = true
        }
        return panel
    }

    @MainActor static func testConfirmedPortDiscard(_ action: Action, afterConflict: Bool, lostReply: Bool) async {
        let reset = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":\#(expectedPort)}"#
        let signedOut = #"{"server":"inactive","state":"login_required"}"#
        var state = stoppedWithSavedPort
        var reply: CheckedContinuation<Void, Never>?
        var requestedPort: String?
        let model = MenuModel { arguments, _ in
            switch arguments.first {
            case "menu-status": return Data(state.utf8)
            case "menu-http":
                if arguments.last == "41135" { throw StartError.portInUse }
                requestedPort = arguments.last
                state = #"{"server":"active","state":"ready","verified":true,"http_port":\#(expectedPort),"start_on_launch":true}"#
            case "menu-setup": break
            case "menu-login": state = #"{"server":"active","owner_only":true,"state":"ready","verified":true}"#
            default:
                precondition(arguments == [action.rawValue, "--confirm"])
                await withCheckedContinuation { reply = $0 }
                state = action == .resetHTTP ? reset : signedOut
                if lostReply { throw CocoaError(.executableLoad) }
            }
            return Data()
        }
        let panel = await openSettingsPrompt(action, model: model, afterConflict: afterConflict) { state = $0 }
        let setup = panel.setup
        let change = Task { await model.performAction(action) }
        await waitFor { reply != nil }
        precondition(setup.port == (action == .resetHTTP ? nil : 41134), "Discard the edit at confirmation")
        precondition(!panel.showsCancelStart && !panel.serverStatus.2.contains("41135"))
        reply?.resume()
        await change.value
        // The helper may have finished while the popover was closed.
        await model.prepareForDisplay()
        precondition(model.settingsWarning == (lostReply ? action : nil), "Reopening must preserve the warning")
        if action == .remove { await model.performAction(.login) }
        precondition(requestedPort == nil && panel.startButton?.title == "Start Server")
        precondition(setup.port == expectedPort && ClientSetup(model: model).port == expectedPort)
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        setup.copyURL(to: board)
        precondition(board.string(forType: .string) == "http://127.0.0.1:\(expectedPort)/mcp")
        await model.performAction(.http, port: setup.port)
        precondition(requestedPort == String(expectedPort))
    }

    @MainActor static func testUnconfirmedResetWarning() async {
        let reset = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":\#(expectedPort)}"#
        func height(lostReply: Bool, delayedStatus: Bool = false) async -> CGFloat {
            var state = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_settings_invalid":true}"#
            let model = MenuModel { arguments, _ in
                if arguments == ["menu-status"] { return Data(state.utf8) }
                precondition(arguments == ["menu-reset-http", "--confirm"])
                state = delayedStatus ? #"{"server":"unavailable"}"# : reset
                if lostReply { throw CocoaError(.executableLoad) }
                return Data()
            }
            await model.refresh()
            let panel = Panel(model: model, setup: ClientSetup(model: model),
                              permissions: PermissionPage(), review: MessageReviewPage()) {}
            model.confirmingReset = true
            await model.performAction(.resetHTTP)
            if delayedStatus {
                state = reset
                await model.refresh()
            }
            precondition(panel.setup.port == expectedPort && panel.startButton?.enabled == true)
            return NSHostingView(rootView: panel).fittingSize.height
        }
        let confirmed = await height(lostReply: false)
        let unconfirmed = await height(lostReply: true)
        precondition(unconfirmed > confirmed, "Readable settings must not hide an unconfirmed reset warning")
        let delayed = await height(lostReply: true, delayedStatus: true)
        precondition(delayed > confirmed, "Restoring status must not hide the warning either")
    }

    @MainActor static func testStartupAfterFailedSettingsChange(_ action: Action, startupEnabled: Bool) async {
        let preference = startupEnabled ? #","start_on_launch":true"# : ""
        let saved = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":41134\#(preference)}"#
        var state = saved
        let model = MenuModel { arguments, _ in
            switch arguments {
            case ["menu-status"]: return Data(state.utf8)
            case ["menu-http", "--port", "41135"]: throw StartError.portInUse
            case [action.rawValue, "--confirm"]:
                state = #"{"server":"unavailable"}"#
                throw CocoaError(.executableLoad)
            case ["menu-resume"]: state = saved
            case ["menu-stop"]:
                state = stoppedWithSavedPort
            default: preconditionFailure("An unconfirmed change must not start HTTP")
            }
            return Data()
        }
        let panel = await openSettingsPrompt(action, model: model) { state = $0 }
        await model.performAction(action)
        precondition(model.settingsWarning == action)
        state = #"{"server":"active","owner_only":true,"state":"unverified","http_port":41134\#(preference)}"#
        await model.refresh()
        precondition(panel.showsCancelStart == startupEnabled, "The saved startup choice must remain cancellable")
        await model.performAction(.verify)
        precondition(panel.setup.port == 41134 && panel.startButton?.title == "Start Server")
        precondition(panel.showsCancelStart == startupEnabled)
        if startupEnabled {
            await model.cancelStart()
            precondition(!panel.showsCancelStart && model.current.startupDisabled)
        }
    }

    @MainActor static func testSettingsWarningAfterNetworkRecovery(_ action: Action) async {
        let saved = stoppedWithSavedPort
        var state = saved
        let model = MenuModel { arguments, _ in
            switch arguments {
            case ["menu-status"]: return Data(state.utf8)
            case [action.rawValue, "--confirm"]:
                state = #"{"server":"active","owner_only":true,"state":"offline","last_error":"offline","http_port":41134}"#
                throw CocoaError(.executableLoad)
            case ["menu-resume"]: state = saved
            default: preconditionFailure("Unexpected command during recovery")
            }
            return Data()
        }
        _ = await openSettingsPrompt(action, model: model, afterConflict: false) { state = $0 }
        await model.performAction(action)
        model.networkChanged(online: true)
        await waitFor { model.current.canEdit && model.busy == nil }
        await model.prepareForDisplay()
        let normal = MenuModel { _, _ in Data(saved.utf8) }
        await normal.refresh()
        func height(_ model: MenuModel) -> CGFloat {
            let panel = Panel(model: model, setup: ClientSetup(model: model),
                              permissions: PermissionPage(), review: MessageReviewPage()) {}
            return NSHostingView(rootView: panel).fittingSize.height
        }
        precondition(height(model) > height(normal), "Automatic verification must preserve the settings warning")
    }

    @MainActor static func testPortEditWhileRetryWaitsForStatus(verified: String, edit: String, nextPort: String) async {
        var delay = false
        var poll: CheckedContinuation<Void, Never>?
        var attempts: [String] = []
        let model = MenuModel { arguments, _ in
            if arguments == ["menu-status"] {
                if delay { await withCheckedContinuation { poll = $0 } }
                return Data(verified.utf8)
            }
            precondition(arguments.first == "menu-http")
            attempts.append(arguments.last!)
            throw StartError.portInUse
        }
        await model.refresh()
        await model.performAction(.http, port: 41134)
        let setup = ClientSetup(model: model)
        setup.portText = "41135"
        delay = true
        let refresh = Task { await model.refresh() }
        await waitFor { poll != nil }
        Task {
            setup.portText = edit
            delay = false
            poll?.resume()
        }
        await model.performAction(.http, port: setup.port)
        await refresh.value
        precondition(attempts == ["41134", "41135"] && ClientSetup(model: model).port == 41135)
        precondition(setup.portText == edit, "A failed retry must not consume the next edit")
        await model.performAction(.http, port: setup.port)
        precondition(attempts.last == nextPort)
    }

    @MainActor static func testCancelWhileRetryWaitsForStatus(verified: String) async {
        var state = verified
        var poll: CheckedContinuation<Void, Never>?
        var attempts: [String] = []
        let model = MenuModel { arguments, _ in
            switch arguments.first {
            case "menu-status":
                if state.isEmpty { await withCheckedContinuation { poll = $0 } }
                return Data(state.utf8)
            case "menu-http":
                attempts.append(arguments.last!)
                throw StartError.portInUse
            case "menu-stop":
                state = stoppedWithSavedPort
                return Data()
            default: preconditionFailure("Unexpected command")
            }
        }
        await model.refresh()
        await model.performAction(.http, port: 41135)
        let setup = ClientSetup(model: model)
        setup.portText = "41136"
        state = ""
        let refresh = Task { await model.refresh() }
        await waitFor { poll != nil }
        let retry = Task { await model.performAction(.http, port: setup.port) }
        let cancel = Task { await model.cancelStart() }
        await waitFor { !state.isEmpty }
        poll?.resume()
        await refresh.value
        await cancel.value
        await retry.value
        precondition(attempts == ["41135"] && setup.port == 41134, "A cancelled retry must not run after the poll")
    }

    @MainActor static func testConfirmedChangeSurvivesClosingPanel(_ action: Action) async {
        var state = stoppedWithSavedPort
        var pending: CheckedContinuation<Void, Never>?
        var delay = false
        let model = MenuModel { arguments, _ in
            if arguments == ["menu-status"] {
                if delay { await withCheckedContinuation { pending = $0 } }
                return Data(state.utf8)
            }
            precondition(arguments == [action.rawValue, "--confirm"])
            state = action == .resetHTTP
                ? #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":\#(expectedPort)}"#
                : #"{"server":"inactive","state":"login_required"}"#
            return Data()
        }
        _ = await openSettingsPrompt(action, model: model, afterConflict: false) { state = $0 }
        delay = true
        let refresh = Task { await model.refresh() }
        await waitFor { pending != nil }
        Task {
            precondition(!model.confirmingReset && !model.confirmingRemoval, "Close the prompt on confirmation")
            model.confirmingReset = false // Panel.onDisappear
            delay = false
            pending?.resume()
        }
        await model.performAction(action)
        await refresh.value
        await model.prepareForDisplay()
        precondition(model.settingsWarning == nil)
        precondition(action == .resetHTTP ? model.current.httpPort == expectedPort : model.current.state == .loginRequired)
    }

    @MainActor static func testPortConfirmationDuringRefresh(_ action: Action, confirmed: Bool) async {
        let saved = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":41134,"start_on_launch":true}"#
        var state = saved
        var poll: CheckedContinuation<Data, Never>?
        let model = MenuModel { arguments, _ in
            if arguments == ["menu-http", "--port", "41135"] { throw StartError.portInUse }
            precondition(arguments == ["menu-status"], "An expired prompt cannot authorize a command")
            if state.isEmpty { return await withCheckedContinuation { poll = $0 } }
            return Data(state.utf8)
        }
        let panel = await openSettingsPrompt(action, model: model) { state = $0 }
        state = ""
        let refresh = Task { await model.refresh() }
        await waitFor { poll != nil }
        // The outstanding poll will invalidate the prompt before the helper can run.
        Task { poll?.resume(returning: Data(#"{"server":"unavailable"}"#.utf8)) }
        if confirmed {
            await model.performAction(action)
        } else {
            model.confirmingReset = false
            model.confirmingRemoval = false
        }
        await refresh.value
        state = saved
        await model.refresh()
        precondition(panel.setup.port == (confirmed ? 41134 : 41200), "The owner's choice must precede the poll")
        precondition(ClientSetup(model: model).port == (confirmed ? 41134 : 41135))
        precondition(panel.showsCancelStart)
    }

    @MainActor static func testNetworkReturnsDuringCancelStart() async {
        var snapshot = #"{"server":"active","owner_only":true,"state":"unverified","start_on_launch":true,"http_port":41134}"#
        var stop: CheckedContinuation<Void, Never>?
        var attempts = 0
        let model = MenuModel { args, _ in
            switch args.first {
            case "menu-status": return Data(snapshot.utf8)
            case "menu-stop":
                await withCheckedContinuation { stop = $0 }
                snapshot = #"{"server":"active","owner_only":true,"state":"offline","last_error":"offline"}"#
            case "menu-resume":
                attempts += 1
                if attempts == 1 {
                    snapshot = #"{"server":"active","owner_only":true,"state":"offline","last_error":"offline","start_on_launch":true,"http_port":41134}"#
                    throw CocoaError(.executableLoad)
                }
                snapshot = #"{"server":"active","owner_only":true,"state":"ready","verified":true}"#
            default: preconditionFailure("Cancelling startup must keep HTTP stopped")
            }
            return Data()
        }
        await model.restoreOnLaunch()
        precondition(model.startup == .waiting)
        let cancel = Task { await model.cancelStart() }
        await waitFor { stop != nil }
        model.networkChanged(online: true)
        // Let local probes finish while saving the startup preference is still blocked.
        await model.refresh()
        await model.refresh()
        precondition(attempts == 1)
        stop?.resume()
        await cancel.value
        await waitFor { model.current.canEdit && model.busy == nil }
        precondition(attempts == 2 && model.current.server == .inactive && model.startup == nil)
    }

    @MainActor static func testLaunchAndRecovery() async {
        await testNetworkReturnsDuringCancelStart()
        let saved = #"{"server":"inactive","state":"unverified","http_port":41134,"start_on_launch":true}"#
        let verified = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_port":41134,"start_on_launch":true}"#
        let running = #"{"server":"active","state":"ready","verified":true,"http_port":41134,"start_on_launch":true}"#
        await testCancelAfterUnreadableSettings(running: running, verified: verified)
        await testCancelBetweenPanelUpdates(verified: verified)
        await testCancelWhileRetryWaitsForStatus(verified: verified)
        for interruption in [#"{"server":"inactive","state":"unverified","http_settings_invalid":true}"#,
                             #"{"server":"unavailable"}"#] {
            for cancelFirst in [false, true] {
                await testCancelDiscardsInterruptedPortEdit(verified: verified, running: running,
                    interruption: interruption, cancelBeforeStatusChange: cancelFirst)
            }
        }
        await testStartAfterFailedStop(running: running, verified: verified)
        await testOwnerTakesOverLaunch(verified: verified)
        await testManualStartAfterTimeout(saved: saved, verified: verified, running: running)
        await testUnreadableLaunchSettings(saved: saved, verified: verified)
        await testStartupStatusFailures(saved: saved, verified: verified, running: running)
        let unreadable = #"{"server":"active","owner_only":true,"state":"ready","verified":true,"http_settings_invalid":true}"#
        let unverified = #"{"server":"inactive","state":"unverified","http_port":41134}"#
        for interruptions in [[], [unreadable], [unverified], [unreadable, unverified]] {
            await testReopenDuringStart(verified: verified, interruptions: interruptions)
        }
        await testStartFailureMessages(verified: verified)
        await testPortConflictAfterDelayedVerification(saved: saved, verified: verified, running: running)
        await testPortEditBeforeFirstStart()
        await testPortEditWhileRetryWaitsForStatus(verified: verified, edit: "41136", nextPort: "41136")
        await testPortEditWhileRetryWaitsForStatus(verified: verified, edit: "041135", nextPort: "41135")
        await testUnconfirmedResetWarning()
        for action in [Action.resetHTTP, .remove] {
            await testSettingsWarningAfterNetworkRecovery(action)
            await testConfirmedChangeSurvivesClosingPanel(action)
            for confirmed in [true, false] {
                await testPortConfirmationDuringRefresh(action, confirmed: confirmed)
            }
            for enabled in [true, false] {
                await testStartupAfterFailedSettingsChange(action, startupEnabled: enabled)
            }
            for afterConflict in [false, true] {
                for lostReply in [true, false] {
                    await testConfirmedPortDiscard(action, afterConflict: afterConflict, lostReply: lostReply)
                }
            }
        }
        await testPortRetryAfterStatusFailure(saved: saved, verified: verified, running: running)
        var snapshot = saved
        var starts = 0
        var offline = true
        let model = MenuModel { args, _ in
            switch args.first {
            case "menu-setup", "menu-status": break
            case "menu-resume":
                if offline {
                    snapshot = #"{"server":"active","owner_only":true,"state":"offline","last_error":"offline","start_on_launch":true,"http_port":41134}"#
                    throw CocoaError(.fileReadUnknown)
                }
                snapshot = verified
            case "menu-http":
                precondition(args == ["menu-http", "--port", "41134"] && snapshot == verified)
                starts += 1
                snapshot = running
            case "menu-stop": snapshot = #"{"server":"inactive","state":"unverified","http_port":41134}"#
            default: preconditionFailure("Unexpected command")
            }
            return Data(snapshot.utf8)
        }
        await model.restoreOnLaunch()
        precondition(model.startup == .waiting && starts == 0)
        offline = false
        model.networkChanged(online: true)
        await waitFor { model.current.isReady && model.busy == nil }
        precondition(starts == 1)
        snapshot = "invalid"
        await model.refresh()
        precondition(model.startup == nil)
        snapshot = saved
        await model.prepareForDisplay()
        await model.prepareForDisplay()
        precondition(model.startup == .unexpectedExit && starts == 1)
        await model.cancelStart()
        precondition(model.startup == nil && model.current.startOnLaunch != true)
        // An upgrade with no startup preference still resumes Teams, once.
        var upgradeCalls: [String] = []
        let upgraded = MenuModel { arguments, _ in
            upgradeCalls.append(arguments[0])
            if arguments == ["menu-http", "--port", "41135"] { throw StartError.portInUse }
            if arguments == ["menu-stop"] { return Data() }
            if arguments == ["menu-resume"] {
                snapshot = #"{"server":"active","owner_only":true,"state":"ready","verified":true}"#
            }
            return Data(snapshot.utf8)
        }
        await upgraded.restoreOnLaunch()
        precondition(upgradeCalls == ["menu-status", "menu-setup", "menu-resume", "menu-status"])
        precondition(upgraded.startup == nil && upgraded.current.canEdit && upgraded.current.server == .inactive)
        let firstSetup = ClientSetup(model: upgraded)
        firstSetup.portText = "41135"
        await upgraded.performAction(.http, port: firstSetup.port)
        await upgraded.cancelStart()
        precondition(firstSetup.port == expectedPort, "Cancelling a first start must restore the installation default")

        var attempts: [String] = []
        snapshot = verified
        let conflict = MenuModel { args, _ in
            switch args.first {
            case "menu-status": return Data(snapshot.utf8)
            case "menu-http":
                attempts.append(args.last!)
                if attempts.count == 1 { throw StartError.portInUse }
                snapshot = running.replacingOccurrences(of: "41134", with: "41135")
                return Data()
            default: preconditionFailure("Unexpected automatic action")
            }
        }
        await conflict.restoreOnLaunch()
        await conflict.prepareForDisplay()
        await conflict.refresh()
        precondition(attempts == ["41134"] && conflict.attemptedPort == 41134)
        precondition(conflict.startup == .failed && conflict.current.startOnLaunch == true)
        await conflict.performAction(.http, port: 41135)
        precondition(attempts == ["41134", "41135"] && conflict.urlChanged)
        precondition(conflict.current.isReady && conflict.startup == nil && conflict.attemptedPort == nil)

        await testResetAfterPortEdit(verified: verified, lostStatus: false)
        await testResetAfterPortEdit(verified: verified, lostStatus: true)

        var check: CheckedContinuation<Void, Never>?
        var cancelled = false
        let delayed = MenuModel { args, _ in
            switch args.first {
            case "menu-status": return Data((cancelled ? verified : saved).utf8)
            case "menu-setup": break
            case "menu-resume": await withCheckedContinuation { check = $0 }
            case "menu-stop": cancelled = true
            default: preconditionFailure("A cancelled start ran")
            }
            return Data()
        }
        let launch = Task { await delayed.restoreOnLaunch() }
        await waitFor { check != nil }
        await delayed.cancelStart()
        check?.resume()
        await launch.value
        precondition(cancelled && delayed.startup == nil && delayed.current.canEdit)
    }
}
