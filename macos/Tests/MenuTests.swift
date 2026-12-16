import AppKit
import SwiftUI

@main
enum MenuTests {
    @MainActor static func main() async throws {
        let active = Data(#"[{"profile":"home","server":"inactive","state":"unverified"},{"profile":"work","server":"active","state":"ready","last_verified_at":1797424200}]"#.utf8)
        let first = Data(#"[{"profile":"work","server":"active","state":"login_required","last_verified_at":null}]"#.utf8)
        var calls: [[String]] = []
        var reply: Data = active
        var fail = false
        let model = MenuModel { arguments in
            calls.append(arguments)
            if fail && arguments != ["status"] { throw CocoaError(.executableLoad) }
            return reply
        }
        await model.refresh()
        precondition(model.current?.profile == "work" && model.current?.action == .verify)
        precondition(model.current?.lastVerifiedAt?.timeIntervalSince1970 == 1797424200)
        model.select("home")
        await model.refresh()
        try await model.stopSelected()
        precondition(calls == [["status"], ["status"], ["stop", "--profile", "home"]])
        await model.performAction(.verify)
        precondition(calls.suffix(2) == [["verify", "--profile", "home"], ["status"]])
        precondition(model.standaloneCheck != nil)
        fail = true
        await model.performAction(.verify)
        await model.refresh()
        precondition(model.standaloneCheck == nil && model.offerSignIn)
        precondition(model.current?.action == .verify && model.failedAction == .verify)
        do {
            try await model.stopSelected()
            preconditionFailure("An unconfirmed shutdown must reach the menu")
        } catch {
            precondition(!model.stopping)
        }
        fail = false
        await model.performAction(.verify)
        precondition(model.standaloneCheck != nil && !model.offerSignIn)
        model.select("work")
        await model.performAction(.verify)
        precondition(calls.suffix(2) == [["verify", "--profile", "work"], ["status"]])
        reply = first
        await model.refresh()
        precondition(model.current?.action == .login)
        await model.performAction(.login)
        precondition(calls.suffix(2) == [["login", "--profile", "work"], ["status"]])
        reply = Data("[]".utf8)
        await model.refresh()
        precondition(model.current == .empty)
        try await model.stopSelected()
        precondition(calls.last == ["stop", "--profile", "work"])
        reply = Data("malformed".utf8)
        await model.refresh()
        precondition(model.current?.server == .unavailable && model.current?.action == nil)
        let failedDiscovery = MenuModel { _ in throw CocoaError(.fileReadUnknown) }
        await failedDiscovery.refresh()
        precondition(failedDiscovery.selection == nil && failedDiscovery.current?.server == .unavailable)
        for state in [Session.identityMismatch, .authenticating] {
            let item = Profile(profile: "work", server: .active, state: state, lastVerifiedAt: nil)
            precondition(item.action == nil)
        }
        if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--demo" {
            let folder = URL(fileURLWithPath: CommandLine.arguments[2])
            _ = NSApplication.shared
            NSApp.setActivationPolicy(.accessory)
            for (name, data) in [
                ("login", first), ("profiles", active), ("inactive", Data("[]".utf8)),
                ("unverified", Data(#"[{"profile":"work","server":"inactive","state":"unverified"}]"#.utf8)),
                ("mismatch", Data(#"[{"profile":"work","server":"active","state":"identity_mismatch"}]"#.utf8)),
                ("active", Data(#"[{"profile":"work","server":"active","state":"ready","last_verified_at":1797424200}]"#.utf8))
            ] {
                reply = data
                await model.refresh()
                try save(model, at: folder.appendingPathComponent(name + ".png"), appearance: .aqua)
                try save(model, at: folder.appendingPathComponent(name + "-dark.png"), appearance: .darkAqua)
            }
        }
        print("Menu bar tests passed")
    }

    /// Render only the native panel with synthetic states, never the desktop or a real profile.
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
