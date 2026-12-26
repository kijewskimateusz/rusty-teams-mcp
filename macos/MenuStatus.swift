import AppKit
import Combine

struct MenuIndicator: Equatable {
    let ready: Bool
    let pending: Bool
    let label: String

    init(_ status: SessionStatus, busy: Action? = nil) {
        let count = status.server == .active ? status.pendingMessages ?? 0 : 0
        ready = status.isReady
        pending = count > 0

        let requests = switch count {
        case 0: "no pending requests"
        case 1: "1 pending request"
        default: "\(count) pending requests"
        }
        let detail: String
        switch status.server {
        case .unavailable: detail = "Local status unavailable"
        case .inactive: detail = "Server stopped, \(requests)"
        case .active where ready: detail = "Ready, \(requests)"
        case .active where status.connecting(during: busy):
            detail = "Not ready, \(requests). Connecting."
        case .active:
            let reason = switch status.state {
            case .loginRequired: "Sign in to Teams."
            case .identityMismatch: "Account mismatch."
            default: "Choose Retry."
            }
            detail = "Not ready, \(requests). \(reason)"
        }
        label = "\(Installation.name) — \(detail)"
    }

    @MainActor private func image() -> NSImage? {
        let symbol = ready ? "bubble.left.and.bubble.right.fill" : "bubble.left.and.bubble.right"
        guard let bubbles = NSImage(systemSymbolName: symbol, accessibilityDescription: nil) else { return nil }
        let icon = NSImage(size: NSSize(width: 22, height: 20), flipped: false) { rect in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            // Erase only the template, so the gap around the dot follows the menu bar background.
            context.beginTransparencyLayer(auxiliaryInfo: nil)
            bubbles.draw(in: rect.insetBy(dx: -1, dy: 0), from: .zero, operation: .sourceOver, fraction: 1)
            context.setFillColor(NSColor.black.cgColor)
            #if NIGHTLY
            // Cut the crescent out of a filled bubble, and draw it inside an outline.
            context.saveGState()
            context.translateBy(x: ready ? -0.65 : -0.25, y: 0)
            context.setBlendMode(ready ? .clear : .normal)
            context.move(to: CGPoint(x: 5.7, y: 15.85))
            context.addCurve(to: CGPoint(x: 7.25, y: 11.1),
                             control1: CGPoint(x: 1.3, y: 15.6), control2: CGPoint(x: 2.45, y: 8.15))
            context.addCurve(to: CGPoint(x: 5.7, y: 15.85),
                             control1: CGPoint(x: 4.63, y: 11.5), control2: CGPoint(x: 4.3, y: 14.3))
            context.fillPath()
            context.restoreGState()
            #endif
            if pending {
                let dot = CGRect(x: 14, y: 12, width: 7, height: 7)
                context.setBlendMode(.clear)
                context.fillEllipse(in: dot.insetBy(dx: -1.5, dy: -1.5))
                context.setBlendMode(.normal)
                context.fillEllipse(in: dot)
            }
            context.endTransparencyLayer()
            return true
        }
        icon.isTemplate = true
        icon.accessibilityDescription = label
        return icon
    }

    @MainActor func display(on button: NSButton) {
        let icon = image()
        button.image = icon
        button.title = icon == nil ? "MCP" : ""
        button.toolTip = label
        button.setAccessibilityLabel(label)
    }
}

@MainActor
final class MenuStatusMonitor {
    @Published var panelOpen = false
    private var subscriptions = Set<AnyCancellable>()

    init(model: MenuModel, button: NSButton, workspace: NotificationCenter,
         network: AnyPublisher<Bool, Never>,
         ticks: @escaping (TimeInterval) -> AnyPublisher<Void, Never> = { interval in
             Timer.publish(every: interval, on: .main, in: .common)
                 .autoconnect().map { _ in () }.eraseToAnyPublisher()
         }) {
        model.$current.combineLatest(model.$busy)
            .map(MenuIndicator.init)
            .removeDuplicates()
            .sink { [weak button] indicator in
                if let button { indicator.display(on: button) }
            }
            .store(in: &subscriptions)

        let wake = workspace.publisher(for: NSWorkspace.didWakeNotification).map { _ in () }
        model.$current.combineLatest($panelOpen)
            .map { status, open -> TimeInterval in
                if open { return 2 }
                return status.server == .inactive ? 15 : 5
            }
            .removeDuplicates()
            .map(ticks)
            .switchToLatest()
            .merge(with: wake)
            .sink { Task { @MainActor in await model.refresh() } }
            .store(in: &subscriptions)

        Task { await model.restoreOnLaunch() }
        network.removeDuplicates().dropFirst()
            .sink { model.networkChanged(online: $0) }
            .store(in: &subscriptions)
    }
}
