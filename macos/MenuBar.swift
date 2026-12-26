import AppKit
import Combine
import Network
import SwiftUI

@MainActor
final class MenuBar: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    private let helper: Helper
    private let model: MenuModel
    private let popover = NSPopover()
    private var item: NSStatusItem?
    private var monitor: MenuStatusMonitor?
    private let network = NWPathMonitor()
    private let connectivity = PassthroughSubject<Bool, Never>()
    private var opening: Task<Void, Never>?

    override init() {
        let binary = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/teams-mcp")
        let helper = Helper(executable: binary)
        self.helper = helper
        self.model = MenuModel(request: helper.run)
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let item = NSStatusBar.system.statusItem(withLength: 28)
        self.item = item
        guard let button = item.button else { return }
        monitor = MenuStatusMonitor(model: model, button: button, workspace: NSWorkspace.shared.notificationCenter,
                                    network: connectivity.eraseToAnyPublisher())
        network.pathUpdateHandler = { [weak self] path in
            Task { @MainActor in self?.connectivity.send(path.status == .satisfied) }
        }
        network.start(queue: .main)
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
                let setup = ClientSetup(model: model)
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

    func popoverDidShow(_ notification: Notification) {
        monitor?.panelOpen = true
    }

    func popoverDidClose(_ notification: Notification) {
        monitor?.panelOpen = false
        // Release any revealed token, message preview and one-use proof.
        popover.contentViewController = nil
    }

    private func quit() {
        guard !model.stopping else { return }
        Task {
            do {
                try await model.quitHelper()
            } catch {
                let alert = NSAlert()
                alert.messageText = "Couldn’t confirm server shutdown"
                alert.informativeText = "Check the server status before closing the menu."
                alert.addButton(withTitle: "Go Back")
                alert.addButton(withTitle: "Quit Menu Only")
                guard alert.runModal() == .alertSecondButtonReturn else { return }
            }
            NSApp.terminate(nil)
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        network.cancel()
        monitor = nil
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
