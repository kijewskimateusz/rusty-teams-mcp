import AppKit
import SwiftUI

@MainActor
final class MenuBar: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    private let helper: Helper
    private let model: MenuModel
    private let popover = NSPopover()
    private var item: NSStatusItem?
    private var opening: Task<Void, Never>?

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
                           accessibilityDescription: Installation.name)
        icon?.isTemplate = true
        button.image = icon
        if icon == nil { button.title = "MCP" }
        button.toolTip = Installation.name
        button.target = self
        button.action = #selector(toggle)

        popover.behavior = .transient
        popover.delegate = self
    }

    @objc private func toggle() {
        if popover.isShown {
            popover.performClose(nil)
        } else if let opening {
            opening.cancel()
        } else if let button = item?.button {
            opening = Task { [self] in
                defer { opening = nil }
                await model.prepareForDisplay()
                guard !Task.isCancelled else { return }
                // Size the first frame from the complete local snapshot.
                let setup = ClientSetup(executable: helper.executable, status: model.current)
                let panel = Panel(model: model, setup: setup, permissions: PermissionPage(),
                                  review: MessageReviewPage()) { [weak self] in
                    self?.quit()
                }
                let controller = NSHostingController(rootView: panel)
                controller.sizingOptions = [.preferredContentSize]
                popover.contentViewController = controller
                popover.contentSize = controller.view.fittingSize
                NSApp.activate()
                popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
                controller.view.window?.makeKey()
            }
        }
    }

    func popoverDidClose(_ notification: Notification) {
        // Release any revealed token, message preview and one-use proof.
        popover.contentViewController = nil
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
        opening?.cancel()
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
