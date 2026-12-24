import Foundation
import Combine

enum Server: String, Decodable {
    case active, inactive, unavailable
}

enum Session: String, Decodable {
    case unverified, authenticating, ready, degraded, offline
    case loginRequired = "login_required"
    case identityUnverified = "identity_unverified"
    case identityMismatch = "identity_mismatch"
}

enum Action: String {
    case login, verify, stop, http, permissions
    case review = "menu-review"
    case decision = "menu-decision"
    case token = "http-token"
    case start = "menu-server"
}

struct SessionStatus: Decodable, Equatable {
    let server: Server
    let state: Session?
    let lastVerifiedAt: Date?
    var lastError: String?
    var httpPort: UInt16?
    var pendingMessages: Int?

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
        case .ready, .degraded, .offline, .unverified, .identityUnverified: return .verify
        default: return nil
        }
    }
}

enum HelperError: Error { case portInUse, invalidToken }

/// A helper runs only for a local snapshot or an explicit owner action.
@MainActor
final class Helper {
    let executable: URL
    private var running: (process: Process, task: Task<Data, Error>)?
    // The stdin pipe keeps a waiting stdio server or a menu HTTP server alive.
    private var server: Process?

    init(executable: URL) {
        self.executable = executable
    }

    func run(_ arguments: [String], input: Data?) async throws -> Data {
        let command = arguments.first
        // A standalone verification or login may own the lock. Let our helper
        // release it before the stop command checks for the active server.
        if command == "stop", let running {
            cancelHelper()
            _ = try? await running.task.value
        }
        let process = Process()
        let pipe = Pipe()
        let inputPipe = input.map { _ in Pipe() }
        let starting = command == Action.start.rawValue || command == Action.http.rawValue
        process.executableURL = executable
        process.arguments = arguments
        if starting {
            process.standardInput = Pipe()
            process.standardOutput = FileHandle.nullDevice
            process.standardError = pipe
        } else {
            if let inputPipe { process.standardInput = inputPipe }
            else { process.standardInput = FileHandle.nullDevice }
            process.standardOutput = pipe
            process.standardError = FileHandle.nullDevice
        }
        try process.run()
        let task = Task.detached {
            if let input, let writer = inputPipe?.fileHandleForWriting {
                defer { try? writer.close() }
                // A failed helper can exit before it reads the decision.
                _ = fcntl(writer.fileDescriptor, F_SETNOSIGPIPE, 1)
                try writer.write(contentsOf: input)
            }
            if starting {
                let ready = Data("ready\n".utf8)
                let prefix = pipe.fileHandleForReading.readData(ofLength: ready.count)
                guard prefix == ready else {
                    let message = prefix + (try pipe.fileHandleForReading.readToEnd() ?? Data())
                    process.waitUntilExit()
                    if message == Data("teams-mcp: http_port_in_use\n".utf8) {
                        throw HelperError.portInUse
                    }
                    throw CocoaError(.executableLoad)
                }
                return Data()
            }
            let data = try pipe.fileHandleForReading.readToEnd() ?? Data()
            process.waitUntilExit()
            return data
        }
        running = (process, task)
        defer { if running?.process === process { running = nil } }
        let result = try await withTaskCancellationHandler {
            try await task.value
        } onCancel: {
            if command == "menu-directory", process.isRunning { process.terminate() }
        }
        if starting {
            server = process
        } else if process.terminationStatus != 0 {
            throw CocoaError(.executableLoad)
        }
        return result
    }

    func cancelHelper() {
        if let process = running?.process, process.isRunning { process.terminate() }
    }
}

@MainActor
final class MenuModel: ObservableObject {
    @Published private(set) var current = SessionStatus.unavailable
    @Published private(set) var busy: Action?
    @Published private var refreshTask: Task<Void, Never>?
    @Published private(set) var failedAction: Action?
    @Published private(set) var stopping = false
    @Published private(set) var portInUse: UInt16?
    private let request: ([String], Data?) async throws -> Data

    init(request: @escaping ([String], Data?) async throws -> Data) {
        self.request = request
    }

    var refreshing: Bool { refreshTask != nil }

    var sessionFailed: Bool { failedAction == .verify || failedAction == .login }

    func prepareForDisplay() async {
        guard busy == nil else { return }
        failedAction = nil
        await refresh()
    }

    func refresh() async {
        guard busy == nil, !stopping else { return }
        // A quick reopen can coincide with a user-initiated refresh.
        if let refreshTask {
            await refreshTask.value
            return
        }
        let task = Task {
            await loadStatus()
            refreshTask = nil
        }
        refreshTask = task
        await task.value
    }

    private func loadStatus() async {
        // A failed probe must not leave a previously green status on screen.
        let snapshot = (try? SessionStatus.decode(await request(["status"], nil))) ?? .unavailable
        guard !stopping, snapshot != current else { return }
        failedAction = nil
        current = snapshot
    }

    func performAction(_ action: Action, port: UInt16? = nil) async {
        guard !refreshing, busy == nil, !stopping else { return }
        var arguments = [action.rawValue]
        switch action {
        case .http:
            guard current.server == .inactive, let port, port > 0 else { return }
            arguments += ["--menu", "--port", String(port)]
        case .start:
            guard current.server == .inactive else { return }
        case .stop:
            guard current.server == .active else { return }
        case .login, .verify:
            guard current.action == action else { return }
            if action == .verify { arguments.append("--menu") }
        case .token, .permissions, .review, .decision:
            return
        }
        failedAction = nil
        portInUse = nil
        busy = action
        defer { busy = nil }
        let succeeded: Bool
        do {
            let data = try await request(arguments, nil)
            if action == .verify {
                let checked = try SessionStatus.decode(data)
                guard !stopping else { return }
                current = checked
                return
            }
            succeeded = true
        } catch HelperError.portInUse {
            portInUse = port
            succeeded = false
        } catch {
            succeeded = false
        }
        guard !stopping else { return }
        await loadStatus()
        failedAction = succeeded ? nil : action
    }

    func permissions(_ changes: MenuPermissions.Changes) async throws -> MenuPermissions {
        guard !refreshing, busy == nil, !stopping, current.action == .verify else {
            throw CocoaError(.fileReadUnknown)
        }
        busy = .permissions
        defer { busy = nil }
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let data = try await request(["menu-permissions"], encoder.encode(changes))
        if changes.revision != nil { await loadStatus() }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(MenuPermissions.self, from: data)
    }

    func directory(_ directory: ConversationDirectory, revision: String, cursor: String?) async throws -> ConversationBatch {
        guard !refreshing, busy == nil, !stopping, current.server == .active, current.action == .verify else {
            throw CocoaError(.fileReadUnknown)
        }
        busy = .permissions
        defer { busy = nil }
        var input = ["directory": directory.rawValue, "revision": revision]
        input["cursor"] = cursor
        let data = try await request(["menu-directory"], JSONEncoder().encode(input))
        return try JSONDecoder().decode(ConversationBatch.self, from: data)
    }

    func reviewMessage() async throws -> MessagePreview? {
        guard canReview else { throw CocoaError(.fileReadUnknown) }
        busy = .review
        defer { busy = nil }
        let data = try await request([Action.review.rawValue], nil)
        let preview = try MessagePreview.decode(data)
        if preview == nil { current.pendingMessages = nil }
        return preview
    }

    var canReview: Bool {
        !refreshing && busy == nil && !stopping && current.server == .active && current.action == .verify
    }

    func decide(_ message: MessagePreview, approve: Bool) async throws -> DecisionResult {
        guard canReview else { throw CocoaError(.fileReadUnknown) }
        busy = .decision
        defer { busy = nil }
        let input = try message.decision(approve: approve)
        let data = try? await request([Action.decision.rawValue], input)
        await loadStatus()
        guard let data else { throw CocoaError(.fileReadUnknown) }
        return try JSONDecoder().decode(DecisionResult.self, from: data)
    }

    func token(regenerate: Bool) async throws -> String {
        guard !refreshing, busy == nil, !stopping, current.server != .unavailable,
              current.server == .inactive || current.httpPort != nil else {
            throw HelperError.invalidToken
        }
        busy = .token
        defer { busy = nil }
        let data = try await request(regenerate ? ["http-token", "--regenerate"] : ["http-token"], nil)
        let token = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .newlines)
        guard token.utf8.count == 64, token.allSatisfy({ $0.isHexDigit }) else {
            throw HelperError.invalidToken
        }
        return token
    }

    func stopServer() async throws {
        guard !stopping else { throw CocoaError(.fileReadUnknown) }
        stopping = true
        defer { stopping = false }
        _ = try await request(["stop"], nil)
    }
}
