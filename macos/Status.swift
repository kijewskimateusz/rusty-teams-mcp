import Foundation
import Combine

enum Server: String, Decodable {
    case active, inactive, unavailable
}

enum Session: String, Decodable {
    case unverified, authenticating, ready, degraded, offline
    case loginRequired = "login_required"
    case identityMismatch = "identity_mismatch"
}

enum Action: String {
    case login, verify
}

struct SessionStatus: Decodable, Equatable {
    let server: Server
    let state: Session?
    let lastVerifiedAt: Date?

    static let unavailable = Self(server: .unavailable, state: nil, lastVerifiedAt: nil)

    static func decode(_ data: Data) throws -> Self {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        decoder.dateDecodingStrategy = .secondsSince1970
        return try decoder.decode(Self.self, from: data)
    }

    var action: Action? {
        guard server != .unavailable else { return nil }
        switch state {
        case .loginRequired: return .login
        case .ready, .degraded, .offline, .unverified: return .verify
        default: return nil
        }
    }
}

/// A helper runs only for a local snapshot or an explicit owner action.
@MainActor
final class Helper {
    private let executable: URL
    private var running: (process: Process, task: Task<Data, Error>)?

    init(executable: URL) {
        self.executable = executable
    }

    func run(_ command: String) async throws -> Data {
        // A standalone verification or login may own the lock. Let our helper
        // release it before the stop command checks for the stdio owner.
        if command == "stop", let running {
            cancelHelper()
            _ = try? await running.task.value
        }
        let process = Process()
        let pipe = Pipe()
        process.executableURL = executable
        process.arguments = [command]
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        try process.run()
        let task = Task.detached {
            let data = try pipe.fileHandleForReading.readToEnd() ?? Data()
            process.waitUntilExit()
            return data
        }
        running = (process, task)
        defer { if running?.process === process { running = nil } }
        let result = try await task.value
        guard process.terminationStatus == 0 else { throw CocoaError(.executableLoad) }
        return result
    }

    func cancelHelper() {
        if let process = running?.process, process.isRunning { process.terminate() }
    }
}

@MainActor
final class MenuModel: ObservableObject {
    @Published private(set) var current: SessionStatus?
    @Published private(set) var busy: Action?
    @Published private(set) var refreshing = false
    @Published private(set) var failedAction: Action?
    @Published private(set) var standaloneCheck: Date?
    @Published private(set) var stopping = false
    private let request: (String) async throws -> Data

    init(request: @escaping (String) async throws -> Data) {
        self.request = request
    }

    var offerSignIn: Bool {
        failedAction != nil && current?.server == .inactive && current?.state == .unverified
    }

    func prepareForDisplay() {
        // Two accounts can have identical local status after a logout and
        // sign-in while the popover was closed. Never reuse the previous check.
        current = nil
        standaloneCheck = nil
        failedAction = nil
    }

    func refresh() async {
        guard !refreshing, busy == nil, !stopping else { return }
        refreshing = true
        defer { refreshing = false }
        // A failed probe must not leave a previously green status on screen.
        let snapshot = (try? SessionStatus.decode(await request("status"))) ?? .unavailable
        guard !stopping, snapshot != current else { return }
        failedAction = nil
        standaloneCheck = nil
        current = snapshot
    }

    func performAction(_ action: Action) async {
        guard current?.action == action || (action == .login && offerSignIn),
              !refreshing, busy == nil, !stopping else { return }
        failedAction = nil
        standaloneCheck = nil
        busy = action
        let succeeded: Bool
        do {
            _ = try await request(action.rawValue)
            succeeded = true
        } catch {
            succeeded = false
        }
        busy = nil
        await refresh()
        guard !stopping else { return }
        failedAction = succeeded ? nil : action
        if succeeded, current?.server == .inactive, current?.state == .unverified {
            standaloneCheck = Date()
        }
    }

    func stopServer() async throws {
        guard !stopping else { throw CocoaError(.fileReadUnknown) }
        stopping = true
        defer { stopping = false }
        _ = try await request("stop")
    }
}
