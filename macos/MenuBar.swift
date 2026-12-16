import AppKit
import SwiftUI

@MainActor
final class MenuBar: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    private let helper: Helper
    private let model: MenuModel
    private let popover = NSPopover()
    private var item: NSStatusItem?
    private var updates: Task<Void, Never>?

    override init() {
        let binary = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/teams-mcp")
        let helper = Helper(executable: binary)
        self.helper = helper
        self.model = MenuModel(request: helper.run)
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        self.item = item
        guard let button = item.button else { return }
        let icon = NSImage(systemSymbolName: "bubble.left.and.bubble.right.fill",
                           accessibilityDescription: "Teams MCP")
        icon?.isTemplate = true
        button.image = icon
        if icon == nil { button.title = "MCP" }
        button.toolTip = "Teams MCP"
        button.target = self
        button.action = #selector(toggle)

        let controller = NSHostingController(rootView: Panel(model: model) { [weak self] in
            self?.quit()
        })
        controller.sizingOptions = [.preferredContentSize]
        popover.contentViewController = controller
        popover.behavior = .transient
        popover.delegate = self
    }

    @objc private func toggle() {
        if popover.isShown {
            popover.performClose(nil)
        } else if let button = item?.button {
            model.prepareForDisplay()
            NSApp.activate()
            popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
            popover.contentViewController?.view.window?.makeKey()
        }
    }

    func popoverDidShow(_ notification: Notification) {
        updates?.cancel()
        updates = Task { [model] in
            while !Task.isCancelled {
                await model.refresh()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    func popoverDidClose(_ notification: Notification) {
        updates?.cancel()
        updates = nil
    }

    private func quit() {
        guard !model.stopping else { return }
        Task {
            do {
                try await model.stopServer()
            } catch {
                let alert = NSAlert()
                alert.messageText = "Couldn’t confirm server shutdown"
                alert.informativeText = "The server may still be running. You can disconnect it from your MCP client."
                alert.addButton(withTitle: "Go Back")
                alert.addButton(withTitle: "Quit Menu Only")
                guard alert.runModal() == .alertSecondButtonReturn else { return }
            }
            NSApp.terminate(nil)
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        updates?.cancel()
        helper.cancelHelper()
        if let item { NSStatusBar.system.removeStatusItem(item) }
    }
}

@main
enum TeamsMenu {
    @MainActor static func main() {
        let app = NSApplication.shared
        let delegate = MenuBar()
        app.setActivationPolicy(.accessory)
        app.delegate = delegate
        withExtendedLifetime(delegate) { app.run() }
    }
}
