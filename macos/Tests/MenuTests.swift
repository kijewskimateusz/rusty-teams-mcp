import AppKit
import SwiftUI

@main
enum MenuTests {
    @MainActor static func main() async throws {
        let active = Data(#"{"server":"active","state":"ready","last_verified_at":1797424200}"#.utf8)
        let first = Data(#"{"server":"active","state":"login_required","last_verified_at":null}"#.utf8)
        let inactive = Data(#"{"server":"inactive","state":"login_required"}"#.utf8)
        let unverified = Data(#"{"server":"inactive","state":"unverified"}"#.utf8)
        var calls: [String] = []
        var reply = active
        var fail = false
        let model = MenuModel { command in
            calls.append(command)
            if fail && command != "status" { throw CocoaError(.executableLoad) }
            return reply
        }
        await model.refresh()
        precondition(model.current?.server == .active && model.current?.action == .verify)
        precondition(model.current?.lastVerifiedAt?.timeIntervalSince1970 == 1797424200)
        await model.performAction(.login)
        await model.performAction(.verify)
        try await model.stopServer()
        precondition(calls == ["status", "verify", "status", "stop"])
        precondition(model.standaloneCheck == nil)
        reply = unverified
        await model.refresh()
        await model.performAction(.verify)
        precondition(model.standaloneCheck != nil)
        // The CLI can change accounts while local observation is paused.
        // Both accounts produce the same inactive, unverified snapshot.
        model.prepareForDisplay()
        precondition(model.current == nil)
        await model.refresh()
        precondition(model.current?.state == .unverified && model.standaloneCheck == nil)
        fail = true
        await model.performAction(.verify)
        await model.refresh()
        precondition(model.standaloneCheck == nil && model.offerSignIn)
        precondition(model.current?.action == .verify && model.failedAction == .verify)
        do {
            try await model.stopServer()
            preconditionFailure("An unconfirmed shutdown must reach the menu")
        } catch {
            precondition(!model.stopping)
        }
        model.prepareForDisplay()
        await model.refresh()
        precondition(model.failedAction == nil && !model.offerSignIn)
        await model.performAction(.verify)
        precondition(model.offerSignIn)
        fail = false
        await model.performAction(.login)
        precondition(calls.suffix(2) == ["login", "status"])
        precondition(model.standaloneCheck != nil && !model.offerSignIn)
        reply = first
        await model.refresh()
        precondition(model.current?.action == .login && model.standaloneCheck == nil)
        await model.performAction(.login)
        precondition(calls.suffix(2) == ["login", "status"])
        reply = inactive
        await model.refresh()
        precondition(model.current?.server == .inactive && model.current?.action == .login)
        try await model.stopServer()
        precondition(calls.last == "stop")
        for invalid in ["[]", "malformed"] {
            reply = active
            await model.refresh()
            reply = Data(invalid.utf8)
            await model.refresh()
            precondition(model.current == .unavailable && model.current?.action == nil)
        }
        let failedProbe = MenuModel { _ in throw CocoaError(.fileReadUnknown) }
        await failedProbe.refresh()
        precondition(failedProbe.current == .unavailable)
        for state in [Session.identityMismatch, .authenticating] {
            let item = SessionStatus(server: .active, state: state, lastVerifiedAt: nil)
            precondition(item.action == nil)
        }
        if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--demo" {
            let folder = URL(fileURLWithPath: CommandLine.arguments[2])
            _ = NSApplication.shared
            NSApp.setActivationPolicy(.accessory)
            for (name, data) in [
                ("login", first), ("inactive", inactive), ("unverified", unverified),
                ("mismatch", Data(#"{"server":"active","state":"identity_mismatch"}"#.utf8)),
                ("active", active)
            ] {
                reply = data
                await model.refresh()
                try save(model, at: folder.appendingPathComponent(name + ".png"), appearance: .aqua)
                try save(model, at: folder.appendingPathComponent(name + "-dark.png"), appearance: .darkAqua)
            }
        }
        print("Menu bar tests passed")
    }

    /// Render only the native panel with synthetic states, never the desktop or a real account.
    @MainActor static func save(_ model: MenuModel, at url: URL, appearance: NSAppearance.Name) throws {
        let style: ColorScheme = appearance == .darkAqua ? .dark : .light
        let view = NSHostingView(rootView: Panel(model: model, quit: {})
            .background(Color(nsColor: .windowBackgroundColor))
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
