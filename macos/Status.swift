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

struct Profile: Decodable, Equatable {
    let profile: String
    let server: Server
    let state: Session?
    let lastVerifiedAt: Date?

    static let empty = Profile(profile: "work", server: .inactive, state: .loginRequired, lastVerifiedAt: nil)

    static func decode(_ data: Data) throws -> [Profile] {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        decoder.dateDecodingStrategy = .secondsSince1970
        return try decoder.decode([Profile].self, from: data)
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
    private var running = Set<Process>()

    init(executable: URL) {
        self.executable = executable
    }

    func run(_ arguments: [String]) async throws -> Data {
        let process = Process()
        let pipe = Pipe()
        process.executableURL = executable
        process.arguments = arguments
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        try process.run()
        running.insert(process)
        defer { running.remove(process) }
        let result = try await Task.detached {
            let data = try pipe.fileHandleForReading.readToEnd() ?? Data()
            process.waitUntilExit()
            return data
        }.value
        guard process.terminationStatus == 0 else { throw CocoaError(.executableLoad) }
        return result
    }

    func cancelHelpers() {
        for process in running where process.isRunning { process.terminate() }
    }
}

@MainActor
final class MenuModel: ObservableObject {
    @Published private(set) var profiles: [Profile] = []
    @Published private(set) var selection: String?
    @Published private(set) var busy: Action?
    @Published private(set) var refreshing = false
    @Published private(set) var actionFailed = false
    @Published private(set) var standaloneCheck: Date?
    @Published private(set) var stopping = false
    private let request: ([String]) async throws -> Data

    init(request: @escaping ([String]) async throws -> Data) {
        self.request = request
    }

    var current: Profile? {
        profiles.first { $0.profile == selection }
            ?? profiles.first { $0.server == .active }
            ?? profiles.first
    }

    var action: Action? {
        if actionFailed, current?.server == .inactive, current?.state == .unverified {
            return .login
        }
        return current?.action
    }

    func select(_ name: String) {
        guard busy == nil, !stopping else { return }
        selection = name
        actionFailed = false
        standaloneCheck = nil
    }

    func refresh() async {
        guard !refreshing, busy == nil, !stopping else { return }
        refreshing = true
        defer { refreshing = false }
        do {
            let values = try Profile.decode(await request(["status"]))
            guard !stopping else { return }
            let previous = current
            profiles = values.isEmpty ? [.empty] : values
            // Once shown, keep the target stable even if a different server starts.
            selection = values.isEmpty ? nil : current?.profile
            if previous != current {
                actionFailed = false
                standaloneCheck = nil
            }
        } catch {
            // A failed probe must not leave a previously green status on screen.
            guard !stopping else { return }
            standaloneCheck = nil
            profiles = [Profile(profile: selection ?? "work", server: .unavailable,
                                state: nil, lastVerifiedAt: nil)]
        }
    }

    func performAction() async {
        guard let profile = current, let action,
              !refreshing, busy == nil, !stopping else { return }
        select(profile.profile)
        busy = action
        let succeeded: Bool
        do {
            _ = try await request([action.rawValue, "--profile", profile.profile])
            succeeded = true
        } catch {
            succeeded = false
        }
        busy = nil
        await refresh()
        guard current?.profile == profile.profile else { return }
        actionFailed = !succeeded
        if succeeded, current?.server == .inactive, current?.state == .unverified {
            standaloneCheck = Date()
        }
    }

    func stopSelected() async throws {
        guard let selection, !stopping else { return }
        stopping = true
        defer { stopping = false }
        _ = try await request(["stop", "--profile", selection])
    }
}
