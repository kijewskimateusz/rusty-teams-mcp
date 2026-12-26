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
    case verify = "menu-resume"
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
    var lastError: String?
    var httpPort: UInt16?
    var startOnLaunch: Bool?
    var httpSettingsInvalid: Bool?
    var pendingMessages: Int?
    var verified: Bool?
    var resuming: Bool?
    var ownerOnly: Bool?
    var canEdit: Bool { server != .unavailable && verified == true && (state == .ready || state == .degraded) }
    var isReady: Bool { server == .active && canEdit }
    var needsStartup: Bool { server == .inactive && startOnLaunch == true && httpSettingsInvalid != true }
    // The helper omits a disabled preference, but also omits it when the file is unreadable.
    var startupDisabled: Bool {
        server != .unavailable && httpSettingsInvalid != true && startOnLaunch != true
    }

    func connecting(during action: Action?) -> Bool {
        action == .verify || action == .login || state == .authenticating || (!canEdit && resuming == true)
    }

    static let unavailable = Self(server: .unavailable, state: nil)

    static func decode(_ data: Data) throws -> Self {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        var snapshot = try decoder.decode(Self.self, from: data)
        guard snapshot.server != .unavailable, snapshot.state != nil else { return .unavailable }
        if snapshot.ownerOnly == true { snapshot.server = .inactive }
        return snapshot
    }

    var action: Action? {
        guard server != .unavailable, !canEdit, resuming != true else { return nil }
        switch state {
        case .loginRequired: return .login
        case .ready, .degraded, .offline, .unverified, .identityUnverified: return .verify
        default: return nil
        }
    }
}

enum HelperError: Error { case invalidToken, decisionNotSubmitted, loginInProgress }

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
    private var disconnect: (process: Process, task: Task<Data, Error>)?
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
        if command == "menu-quit" {
            cancelHelper()
            _ = try? await running?.task.value
            _ = try? await disconnect?.task.value
        }
        let process = Process()
        let pipe = Pipe()
        let inputPipe = input.map { _ in Pipe() }
        let starting = command == "menu-setup"
        let http = command == "menu-http"
        let resume = command == "menu-resume"
        process.executableURL = executable
        process.arguments = arguments
        if starting {
            process.standardInput = Pipe()
            process.standardOutput = FileHandle.nullDevice
            process.standardError = pipe
        } else {
            if let inputPipe { process.standardInput = inputPipe }
            else { process.standardInput = FileHandle.nullDevice }
            // These commands return only a bounded error code on stderr.
            if http || resume {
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
        else if command == "menu-stop" { disconnect = (process, task) }
        else { running = (process, task) }
        defer {
            if probe === process { probe = nil }
            if disconnect?.process === process { disconnect = nil }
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
            if resume && result == Data("teams-mcp: login_in_progress\n".utf8) { throw HelperError.loginInProgress }
            throw CocoaError(.executableLoad)
        }
        return result
    }

    func cancelHelper() {
        if let probe, probe.isRunning { probe.terminate() }
        if let process = disconnect?.process, process.isRunning { process.terminate() }
        if let process = running?.process, process.isRunning { process.terminate() }
    }
}

@MainActor
final class MenuModel: ObservableObject {
    let statusRefreshed = PassthroughSubject<Void, Never>()
    @Published private(set) var current = SessionStatus.unavailable
    @Published private(set) var busy: Action? {
        didSet {
            if busy == .login || busy == .remove { networkRetry = .idle }
            if busy == nil { scheduleRetryIfNeeded() }
        }
    }
    private enum NetworkRetry: Equatable { case idle, pending(UUID), attempting(UUID) }
    private var networkRetry = NetworkRetry.idle
    @Published private var refreshTask: Task<Void, Never>?
    private var pollingDuringAction = false
    @Published private(set) var failedAction: Action?
    // Background verification can change failedAction before the owner reopens the menu.
    @Published private(set) var settingsWarning: Action?
    @Published private(set) var disconnecting = false
    @Published private(set) var stopFailed = false
    @Published private(set) var stopping = false
    enum Startup {
        case waiting, timedOut, settingsUnavailable, failed, unexpectedExit, cancelFailed, unconfirmedSettingsChange

        var offersRetry: Bool {
            switch self {
            case .timedOut, .settingsUnavailable, .failed, .unexpectedExit: true
            case .waiting, .cancelFailed, .unconfirmedSettingsChange: false
            }
        }
    }

    @Published private(set) var startup: Startup?
    @Published private(set) var attemptedPort: UInt16?
    @Published private(set) var startError: StartError?
    @Published private(set) var urlChanged = false
    @Published private(set) var cancellingStart = false
    private(set) var pendingStartID: UUID?
    let portEditEnded = PassthroughSubject<Void, Never>()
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

    var connecting: Bool { current.connecting(during: busy) }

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
            guard probingLaunchStatus, startup != .settingsUnavailable, now() < deadline else { break }
            await refresh()
        }
        guard probingLaunchStatus, !Task.isCancelled else { return }
        // The last probe itself can finish late. Only the owner may continue after the deadline.
        if now() >= deadline {
            if current.server == .unavailable || current.needsStartup { startup = .timedOut }
            return
        }
        // The saved choice controls HTTP only. Teams can resume either way.
        if current.needsStartup && startup == nil { startup = .waiting }
        if current.action == .verify {
            await performAction(.verify)
        } else if current.canEdit {
            await startIfRequested()
        }
    }

    // Cancellation must win even if an earlier sign-in completes during this request.
    func cancelStart() async {
        guard startup != nil, !cancellingStart, !stopping, busy != .http else { return }
        probingLaunchStatus = false
        cancellingStart = true
        clearStartup()
        failedAction = nil
        settingsWarning = nil
        // Discard the edit before saving. A later reply may arrive after another edit.
        portEditEnded.send()
        defer {
            cancellingStart = false
            scheduleRetryIfNeeded()
        }
        do {
            _ = try await request(["menu-stop"], nil)
        } catch {
            startup = .cancelFailed
            failedAction = .stop
        }
        await refresh()
    }

    func prepareForDisplay() async {
        if busy == nil && failedAction == .login { failedAction = nil }
        await refresh()
    }

    func networkChanged(online: Bool) {
        networkRetry = online && !stopping && busy != .login && busy != .remove ? .pending(UUID()) : .idle
        scheduleRetryIfNeeded()
    }

    var canRunAction: Bool { busy == nil && !stopping && !cancellingStart }

    // Keep one network transition until the menu action or client resume
    // finishes. A local status read alone can never create a retry.
    private func scheduleRetryIfNeeded() {
        guard case .pending(let transition) = networkRetry, canRunAction else { return }
        Task {
            // Both a poll and an earlier recovery can predate this transition.
            // Only a fresh result for the latest return can consume its retry.
            await loadStatus()
            // Finishing a client resume can trigger another status read.
            // Check connectivity after the final wait before dispatch.
            while let refreshTask { await refreshTask.value }
            guard networkRetry == .pending(transition), canRunAction, current.resuming != true else { return }
            guard current.state == .offline,
                  current.lastError == "offline" || current.lastError == "request_timeout" else {
                networkRetry = .idle
                return
            }
            networkRetry = .attempting(transition)
            await runAction(.verify)
            if networkRetry == .attempting(transition) { networkRetry = .idle }
        }
    }

    func refresh() async {
        guard busy == nil || pollingDuringAction, !stopping else { return }
        // A quick reopen can coincide with a user-initiated refresh.
        if let refreshTask {
            await refreshTask.value
            return
        }
        await loadStatus()
        statusRefreshed.send()
    }

    // Both Stop and the sign-in action need a snapshot taken after they
    // finish. Serialize their final reads so an older result cannot win.
    private func loadStatus() async {
        while let refreshTask { await refreshTask.value }
        guard !stopping else { return }
        let task = Task {
            await readStatus()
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

    private func readStatus() async {
        // A failed probe must not leave a previously green status on screen.
        let snapshot = (try? SessionStatus.decode(await request(["menu-status"], nil))) ?? .unavailable
        guard !stopping else { return }
        if snapshot.server != .unavailable {
            if snapshot.server == .inactive, snapshot.httpSettingsInvalid == true,
               startup == .waiting || (probingLaunchStatus && startup == nil) {
                // A failed settings read interrupts automatic startup, even during verification.
                startup = .settingsUnavailable
            } else if startup == .cancelFailed || startup == .timedOut || startup == .settingsUnavailable ||
                      startup == .unconfirmedSettingsChange {
                if snapshot.startupDisabled { startup = nil }
            } else if wasRunning && snapshot.server == .inactive && !disconnecting && busy != .remove {
                startup = .unexpectedExit
            }
            wasRunning = snapshot.server == .active
            if wasRunning && startup != nil { startup = nil }
        }
        guard snapshot != current else { return }
        if startup == nil { failedAction = nil }
        let finishedResume = current.resuming == true && snapshot.resuming != true
        current = snapshot
        if snapshot.server != .active { stopFailed = false }
        if finishedResume { scheduleRetryIfNeeded() }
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

    var canStop: Bool {
        current.server == .active && !stopping && !disconnecting &&
            (busy == nil || busy == .login || busy == .verify)
    }

    private func disconnectClients() async {
        guard canStop else { return }
        disconnecting = true
        stopFailed = false
        if busy == nil { busy = .stop }
        defer {
            disconnecting = false
            if busy == .stop { busy = nil }
        }
        let result = try? await request([Action.stop.rawValue], nil)
        if result != nil { wasRunning = false }
        await loadStatus()
        stopFailed = result == nil && current.server == .active
        if result != nil {
            clearStartup()
        } else if current.server != .active && !current.startupDisabled {
            // HTTP can stop before saving the owner's choice fails.
            startup = .cancelFailed
            failedAction = .stop
        }
    }

    private func clearStartup() {
        pendingStartID = nil
        startup = nil
        attemptedPort = nil
        startError = nil
        urlChanged = false
    }

    func performAction(_ action: Action, port: UInt16? = nil) async {
        if action == .stop { return await disconnectClients() }
        if action == .resetHTTP || action == .remove { return await changeSettings(action) }
        if action == .http {
            guard canRunAction else { return }
            let requestID = UUID()
            pendingStartID = requestID
            await refreshTask?.value
            // Cancel Start, reset, removal or a later click may have superseded this start.
            guard pendingStartID == requestID else { return }
            await runAction(action, port: port)
            if pendingStartID == requestID { pendingStartID = nil }
            return
        }
        await refreshTask?.value
        await runAction(action, port: port)
    }

    private func changeSettings(_ action: Action) async {
        let reset = action == .resetHTTP
        guard canRunAction, reset ? confirmingReset : confirmingRemoval else { return }
        let confirmedStatus = current
        confirmingReset = false
        confirmingRemoval = false
        busy = action
        defer { busy = nil }
        probingLaunchStatus = false
        failedAction = nil
        settingsWarning = nil
        // Confirmation ends the attempt even if a pending poll invalidates the prompt
        // or the helper finishes the change but loses its reply.
        clearStartup()
        portEditEnded.send()
        await refreshTask?.value
        guard !stopping else { return }
        // Removal can be confirmed while signed out. A change to an unverified
        // session while the poll was pending invalidates the previous confirmation.
        let allowed = reset
            ? current.canEdit && current.server == .inactive && current.httpSettingsInvalid == true
            : current == confirmedStatus || current.canEdit
        if allowed {
            let reply = try? await request([action.rawValue, "--confirm"], nil)
            guard !stopping else { return }
            if reply != nil && action == .remove { wasRunning = false }
            await loadStatus()
            if reply != nil { return }
        }
        settingsWarning = action
        // The saved preference may still need cancellation, but verification must not start HTTP.
        if current.server != .active && !current.startupDisabled { startup = .unconfirmedSettingsChange }
    }

    private func runAction(_ action: Action, port: UInt16? = nil) async {
        guard canRunAction else { return }
        let previousPort = current.httpPort ?? Installation.port
        var arguments = [action.rawValue]
        switch action {
        case .http:
            guard current.canEdit, current.server == .inactive, current.httpSettingsInvalid != true,
                  let port, port > 0 else { return }
            arguments += ["--port", String(port)]
            attemptedPort = port
            portEditEnded.send()
            startError = nil
            startup = nil
        case .login, .verify:
            guard current.action == action else { return }
            if action == .login && current.state == .loginRequired && browser != "chrome" {
                arguments += ["--browser", browser]
            }
        case .remove, .resetHTTP, .stop, .token, .permissions, .review, .decision:
            return
        }
        // An owner action during the launch delay supersedes the pending probe.
        probingLaunchStatus = false
        if action != .verify { settingsWarning = nil }
        failedAction = nil
        busy = action
        defer { busy = disconnecting ? .stop : nil }
        let succeeded: Bool
        do {
            if action == .login || action == .verify {
                if current.server == .inactive && current.ownerOnly != true {
                    _ = try await request(["menu-setup"], nil)
                    guard !stopping else { return }
                }
                _ = try await requestWhilePolling(arguments, nil)
            } else {
                _ = try await request(arguments, nil)
            }
            succeeded = true
        } catch let error as StartError {
            startError = error
            succeeded = false
        } catch HelperError.loginInProgress {
            // A client got the tab after our status check. No retry ran.
            if case .attempting(let transition) = networkRetry { networkRetry = .pending(transition) }
            succeeded = true
        } catch {
            succeeded = false
        }
        guard !stopping else { return }
        // Remember the acknowledged transition even if the next status read fails.
        if succeeded && action == .http { wasRunning = true }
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

    func reviewQueue() async throws -> ReviewSnapshot {
        let snapshot = try ReviewSnapshot.decode(await reviewData())
        current.pendingMessages = snapshot.rows.isEmpty ? nil : snapshot.rows.count
        return snapshot
    }

    func feedbackReceipt() async throws -> FeedbackReceipt? {
        guard canReview else { throw CocoaError(.fileReadUnknown) }
        return try ReviewSnapshot.decode(await request([Action.review.rawValue], nil)).receipt
    }

    func reviewMessage(_ id: String) async throws -> MessagePreview? {
        try MessagePreview.decode(await reviewData(id))
    }

    var canReview: Bool {
        busy == nil && !stopping && current.isReady
    }

    func decide(_ message: MessagePreview, approve: Bool, feedback: String? = nil) async throws -> DecisionResult {
        guard canReview else { throw HelperError.decisionNotSubmitted }
        busy = .decision
        defer { busy = nil }
        await refreshTask?.value
        guard !stopping, current.isReady, let input = try? message.decision(approve: approve, feedback: feedback) else {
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
        networkRetry = .idle
        stopping = true
        defer { stopping = false }
        _ = try await request(["menu-quit"], nil)
    }
}
