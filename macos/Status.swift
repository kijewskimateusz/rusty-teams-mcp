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
    case login = "menu-login"
    case verify = "menu-verify"
    case stop = "menu-stop"
    case http = "menu-http"
    case remove = "menu-remove"
    case permissions
    case review = "menu-review"
    case decision = "menu-decision"
    case token = "menu-token"
    case resetHTTP = "menu-reset-http"
}

struct SessionStatus: Decodable, Equatable {
    var server: Server
    let state: Session?
    let lastVerifiedAt: Date?
    var lastError: String?
    var httpPort: UInt16?
    var startOnLaunch: Bool?
    var httpSettingsInvalid: Bool?
    var pendingMessages: Int?
    var verified: Bool?
    var ownerOnly: Bool?
    var canEdit: Bool { server != .unavailable && verified == true && (state == .ready || state == .degraded) }
    var isReady: Bool { server == .active && canEdit }
    var needsStartup: Bool { server == .inactive && startOnLaunch == true && httpSettingsInvalid != true }
    // The helper omits a disabled preference, but also omits it when the file is unreadable.
    var startupDisabled: Bool {
        server != .unavailable && httpSettingsInvalid != true && startOnLaunch != true
    }

    static let unavailable = Self(server: .unavailable, state: nil, lastVerifiedAt: nil)

    static func decode(_ data: Data) throws -> Self {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        decoder.dateDecodingStrategy = .secondsSince1970
        var snapshot = try decoder.decode(Self.self, from: data)
        if snapshot.ownerOnly == true { snapshot.server = .inactive }
        return snapshot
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

enum HelperError: Error { case invalidToken, decisionNotSubmitted }

enum StartError: String, Error, CaseIterable {
    case portInUse = "http_port_in_use"
    case httpUnavailable = "http_unavailable"
    case profileUnavailable = "profile_unavailable"
}

/// The menu holds the owner process open across sign-in and HTTP starts.
@MainActor
final class Helper {
    let executable: URL
    private var running: (process: Process, task: Task<Data, Error>)?
    private var probe: Process?
    // Closing this pipe releases the browser and the profile lock on app exit.
    private var server: Process?

    init(executable: URL) {
        self.executable = executable
    }

    func run(_ arguments: [String], input: Data?) async throws -> Data {
        let command = arguments.first
        // Wait for the owner socket before cancelling a start. Verification
        // itself can continue while the pending start is being cancelled.
        if command == "menu-stop", let running, running.process.arguments?.first == "menu-setup" {
            _ = try? await running.task.value
        }
        if command == "menu-quit", let running {
            cancelHelper()
            _ = try? await running.task.value
        }
        let process = Process()
        let pipe = Pipe()
        let inputPipe = input.map { _ in Pipe() }
        let starting = command == "menu-setup"
        let http = command == "menu-http"
        process.executableURL = executable
        process.arguments = arguments
        if starting {
            process.standardInput = Pipe()
            process.standardOutput = FileHandle.nullDevice
            process.standardError = pipe
        } else {
            if let inputPipe { process.standardInput = inputPipe }
            else { process.standardInput = FileHandle.nullDevice }
            // The start command only returns a bounded error code on stderr.
            if http {
                process.standardOutput = FileHandle.nullDevice
                process.standardError = pipe
            } else {
                process.standardOutput = pipe
                process.standardError = FileHandle.nullDevice
            }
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
                    _ = try? pipe.fileHandleForReading.readToEnd()
                    process.waitUntilExit()
                    throw CocoaError(.executableLoad)
                }
                return Data()
            }
            let data = try pipe.fileHandleForReading.readToEnd() ?? Data()
            process.waitUntilExit()
            return data
        }
        // A local status check can run while an owner action waits on Teams.
        if command == "menu-status" { probe = process }
        else if command != "menu-stop" { running = (process, task) }
        defer {
            if probe === process { probe = nil }
            if running?.process === process { running = nil }
        }
        let result = try await withTaskCancellationHandler {
            try await task.value
        } onCancel: {
            if command == "menu-directory", process.isRunning { process.terminate() }
        }
        if starting {
            server = process
        } else if process.terminationStatus != 0 {
            if http, let error = StartError.allCases.first(where: {
                result == Data("teams-mcp: \($0.rawValue)\n".utf8)
            }) { throw error }
            throw CocoaError(.executableLoad)
        }
        return result
    }

    func cancelHelper() {
        if let probe, probe.isRunning { probe.terminate() }
        if let process = running?.process, process.isRunning { process.terminate() }
    }
}

@MainActor
final class MenuModel: ObservableObject {
    @Published private(set) var current = SessionStatus.unavailable
    @Published private(set) var busy: Action?
    @Published private var refreshTask: Task<Void, Never>?
    private var pollingDuringAction = false
    @Published private(set) var failedAction: Action?
    @Published private(set) var stopping = false
    enum Startup { case waiting, timedOut, settingsUnavailable, failed, unexpectedExit, cancelFailed }

    @Published private(set) var startup: Startup?
    @Published private(set) var attemptedPort: UInt16?
    @Published private(set) var startError: StartError?
    @Published private(set) var urlChanged = false
    @Published private(set) var cancellingStart = false
    @Published var confirmingReset = false
    private var wasRunning = false
    private var probingLaunchStatus = false
    private let request: ([String], Data?) async throws -> Data

    init(request: @escaping ([String], Data?) async throws -> Data) {
        self.request = request
    }

    @Published var browser = "chrome"
    @Published var confirmingRemoval = false
    // The popover is recreated on every opening. Keep no proposal data here.
    @Published var hasUnconfirmedDecision = false
    var refreshing: Bool { refreshTask != nil }

    var sessionFailed: Bool { failedAction == .verify || failedAction == .login }

    func restoreOnLaunch(now: () -> ContinuousClock.Instant = { .now },
                         sleep: (Duration) async throws -> Void = { try await Task.sleep(for: $0) }) async {
        guard !probingLaunchStatus, !stopping else { return }
        probingLaunchStatus = true
        defer { probingLaunchStatus = false }
        // A previous helper may still hold the profile while its browser closes.
        let deadline = now() + .seconds(10)
        await refresh()
        while current.server == .unavailable && probingLaunchStatus {
            let remaining = now().duration(to: deadline)
            guard remaining > .zero else { break }
            do { try await sleep(min(.seconds(1), remaining)) }
            catch { return }
            guard probingLaunchStatus, now() < deadline else { break }
            await refresh()
        }
        guard probingLaunchStatus, !Task.isCancelled else { return }
        // The last probe itself can finish late. Only the owner may continue after the deadline.
        if now() >= deadline {
            if current.server == .unavailable || current.needsStartup { startup = .timedOut }
            return
        }
        guard current.needsStartup else { return }
        startup = .waiting
        if current.canEdit {
            await startIfRequested()
        } else if current.action == .verify {
            await performAction(.verify)
        }
    }

    // Cancellation must win even if an earlier sign-in completes during this request.
    func cancelStart() async {
        guard startup != nil, !cancellingStart, !stopping, busy != .http else { return }
        probingLaunchStatus = false
        cancellingStart = true
        startup = nil
        failedAction = nil
        attemptedPort = nil
        startError = nil
        defer { cancellingStart = false }
        do {
            _ = try await request(["menu-stop"], nil)
        } catch {
            startup = .cancelFailed
            failedAction = .stop
        }
        await refresh()
    }

    func prepareForDisplay() async {
        if busy == nil && failedAction != .http && failedAction != .stop { failedAction = nil }
        await refresh()
    }

    func refresh() async {
        guard busy == nil || pollingDuringAction, !stopping else { return }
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

    private func requestWhilePolling(_ arguments: [String], _ input: Data?) async throws -> Data {
        // Keep the queue visible during slow calls to Teams. Finish any older
        // read before the action publishes its final status.
        pollingDuringAction = true
        let result: Result<Data, Error>
        do { result = .success(try await request(arguments, input)) }
        catch { result = .failure(error) }
        pollingDuringAction = false
        await refreshTask?.value
        return try result.get()
    }

    private func loadStatus() async {
        // A failed probe must not leave a previously green status on screen.
        let snapshot = (try? SessionStatus.decode(await request(["menu-status"], nil))) ?? .unavailable
        guard !stopping else { return }
        if snapshot.server != .unavailable {
            if snapshot.server == .inactive, snapshot.httpSettingsInvalid == true,
               startup == .waiting || (probingLaunchStatus && startup == nil) {
                // A failed settings read interrupts automatic startup, even during verification.
                probingLaunchStatus = false
                startup = .settingsUnavailable
            } else if startup == .cancelFailed || startup == .timedOut || startup == .settingsUnavailable {
                if snapshot.startupDisabled { startup = nil }
            } else if wasRunning && snapshot.server == .inactive && busy != .stop && busy != .remove {
                startup = .unexpectedExit
            }
            wasRunning = snapshot.server == .active
            if wasRunning && startup != nil { startup = nil }
        }
        guard snapshot != current else { return }
        if startup == nil { failedAction = nil }
        current = snapshot
        if !current.canEdit { confirmingRemoval = false }
        if !current.canEdit || current.httpSettingsInvalid != true { confirmingReset = false }
    }

    private func startIfRequested() async {
        await refreshTask?.value
        guard startup == .waiting else { return }
        guard current.canEdit else {
            startup = .failed
            return
        }
        guard current.startOnLaunch == true, current.httpSettingsInvalid != true else {
            startup = nil
            return
        }
        await runAction(.http, port: current.httpPort)
    }

    func performAction(_ action: Action, port: UInt16? = nil) async {
        await refreshTask?.value
        await runAction(action, port: port)
    }

    private func runAction(_ action: Action, port: UInt16?) async {
        guard busy == nil, !stopping, !cancellingStart else { return }
        let previousPort = current.httpPort ?? Installation.port
        var arguments = [action.rawValue]
        switch action {
        case .http:
            guard current.canEdit, current.server == .inactive, current.httpSettingsInvalid != true,
                  let port, port > 0 else { return }
            arguments += ["--port", String(port)]
            attemptedPort = port
            startError = nil
            startup = nil
        case .resetHTTP:
            guard confirmingReset, current.httpSettingsInvalid == true,
                  current.canEdit, current.server == .inactive else { return }
            confirmingReset = false
            arguments.append("--confirm")
        case .stop:
            guard current.server == .active else { return }
        case .login, .verify:
            guard current.action == action else { return }
            if action == .login && current.state == .loginRequired && browser != "chrome" {
                arguments += ["--browser", browser]
            }
        case .remove:
            guard confirmingRemoval else { return }
            confirmingRemoval = false
            arguments.append("--confirm")
        case .token, .permissions, .review, .decision:
            return
        }
        // An owner action during the launch delay supersedes the pending probe.
        probingLaunchStatus = false
        failedAction = nil
        busy = action
        defer { busy = nil }
        let succeeded: Bool
        do {
            if action == .login || action == .verify {
                if current.server == .inactive && current.ownerOnly != true {
                    _ = try await request(["menu-setup"], nil)
                }
                _ = try await requestWhilePolling(arguments, nil)
            } else {
                _ = try await request(arguments, nil)
            }
            succeeded = true
        } catch let error as StartError {
            startError = error
            succeeded = false
        } catch {
            succeeded = false
        }
        guard !stopping else { return }
        // Remember the acknowledged transition even if the next status read fails.
        if succeeded && (action == .http || action == .stop || action == .remove) {
            wasRunning = action == .http
        }
        await loadStatus()
        failedAction = succeeded ? nil : action
        switch action {
        case .http:
            if succeeded {
                attemptedPort = nil
                urlChanged = previousPort != port
            } else {
                startup = .failed
            }
        case .stop, .remove, .resetHTTP:
            if succeeded {
                startup = nil
                attemptedPort = nil
                startError = nil
                urlChanged = false
            } else if action == .stop, current.server != .active, !current.startupDisabled {
                // The helper closes the listener before saving the startup choice.
                startup = .cancelFailed
            }
        case .login, .verify:
            guard succeeded, startup == .waiting else { return }
            if current.server == .unavailable { await loadStatus() }
            busy = nil
            await startIfRequested()
        default: break
        }
    }

    func permissions(_ changes: MenuPermissions.Changes) async throws -> MenuPermissions {
        await refreshTask?.value
        guard busy == nil, !stopping, current.canEdit else {
            throw CocoaError(.fileReadUnknown)
        }
        busy = .permissions
        defer { busy = nil }
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let data: Data
        do { data = try await request(["menu-permissions"], encoder.encode(changes)) }
        catch { await loadStatus(); throw error }
        if changes.revision != nil { await loadStatus() }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(MenuPermissions.self, from: data)
    }

    func directory(_ directory: ConversationDirectory, revision: String, cursor: String?) async throws -> ConversationBatch {
        await refreshTask?.value
        guard busy == nil, !stopping, current.canEdit else {
            throw CocoaError(.fileReadUnknown)
        }
        busy = .permissions
        defer { busy = nil }
        var input = ["directory": directory.rawValue, "revision": revision]
        input["cursor"] = cursor
        let data: Data
        do { data = try await requestWhilePolling(["menu-directory"], JSONEncoder().encode(input)) }
        catch { await loadStatus(); throw error }
        guard !stopping, current.canEdit else { throw CocoaError(.fileReadUnknown) }
        return try JSONDecoder().decode(ConversationBatch.self, from: data)
    }

    private func reviewData(_ id: String? = nil) async throws -> Data {
        guard canReview else { throw CocoaError(.fileReadUnknown) }
        busy = .review
        defer { busy = nil }
        await refreshTask?.value
        guard !stopping, current.isReady else { throw CocoaError(.fileReadUnknown) }
        do {
            if let id { return try await request(["menu-preview"], JSONEncoder().encode(id)) }
            return try await request([Action.review.rawValue], nil)
        } catch {
            await loadStatus()
            throw error
        }
    }

    func reviewQueue() async throws -> [ReviewSummary] {
        let rows = try ReviewSummary.decode(await reviewData())
        current.pendingMessages = rows.isEmpty ? nil : rows.count
        return rows
    }

    func reviewMessage(_ id: String) async throws -> MessagePreview? {
        try MessagePreview.decode(await reviewData(id))
    }

    var canReview: Bool {
        busy == nil && !stopping && current.isReady
    }

    func decide(_ message: MessagePreview, approve: Bool) async throws -> DecisionResult {
        guard canReview else { throw HelperError.decisionNotSubmitted }
        busy = .decision
        defer { busy = nil }
        await refreshTask?.value
        guard !stopping, current.isReady, let input = try? message.decision(approve: approve) else {
            throw HelperError.decisionNotSubmitted
        }
        // Approval leaves the queue before Teams returns a delivery result.
        let data = try? await requestWhilePolling([Action.decision.rawValue], input)
        await loadStatus()
        guard let data else { throw CocoaError(.fileReadUnknown) }
        return try MessagePreview.decoder().decode(DecisionResult.self, from: data)
    }

    func token(regenerate: Bool) async throws -> String {
        await refreshTask?.value
        guard busy == nil, !stopping, current.canEdit, current.httpSettingsInvalid != true else {
            throw HelperError.invalidToken
        }
        busy = .token
        defer { busy = nil }
        let data: Data
        do { data = try await request(regenerate ? ["menu-token", "--regenerate"] : ["menu-token"], nil) }
        catch { await loadStatus(); throw error }
        if regenerate { await loadStatus() }
        let token = String(decoding: data, as: UTF8.self).trimmingCharacters(in: .newlines)
        guard token.utf8.count == 64, token.allSatisfy({ $0.isHexDigit }) else {
            throw HelperError.invalidToken
        }
        return token
    }

    func quitHelper() async throws {
        guard !stopping else { throw CocoaError(.fileReadUnknown) }
        probingLaunchStatus = false
        stopping = true
        defer { stopping = false }
        _ = try await request(["menu-quit"], nil)
    }
}
