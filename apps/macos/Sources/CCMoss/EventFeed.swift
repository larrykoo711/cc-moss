import Foundation
import MossKit
import Observation
import OSLog

/// Streams live session events from `cc-moss events --follow --json` with
/// exponential reconnect backoff, sleep/idle pause-resume with `--since` continuity,
/// zero orphan child processes, and automatic fallback to one-shot `events --json`
/// when talking to an older CLI that predates `--follow`.
@MainActor
final class EventFeed {
    enum State: Equatable {
        case stopped
        case paused
        case streaming
        case reconnecting
        case legacyOneShot
    }

    private final class ProcessHolder: @unchecked Sendable {
        private let lock = NSLock()
        private var current: Process?

        var isRunning: Bool {
            lock.withLock { current?.isRunning == true }
        }

        func replace(_ next: Process?) {
            let old = lock.withLock { () -> Process? in
                let prev = current
                current = next
                return prev
            }
            Self.terminate(old)
        }

        func clear(ifSame process: Process) {
            lock.withLock {
                if current === process {
                    current = nil
                }
            }
        }

        func stopAll() {
            replace(nil)
        }

        private static func terminate(_ process: Process?) {
            guard let process, process.isRunning else { return }
            let pid = process.processIdentifier
            process.terminate()
            // Brief off-main grace window before SIGKILL fallback so a stuck child
            // never turns into an orphan and stopping never blocks the main thread.
            DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 1.0) {
                if process.isRunning, pid > 0 {
                    _ = Darwin.kill(pid, SIGKILL)
                }
            }
        }
    }

    private final class LockedFlag: @unchecked Sendable {
        private let lock = NSLock()
        private var value = false

        func setTrue() { lock.withLock { value = true } }
        func read() -> Bool { lock.withLock { value } }
    }

    private final class LockedStderr: @unchecked Sendable {
        private let lock = NSLock()
        private var data = Data()
        private let limit = 16 * 1024

        func append(_ chunk: Data) {
            lock.withLock {
                guard data.count < limit else { return }
                let room = limit - data.count
                data.append(chunk.prefix(room))
            }
        }

        func string() -> String {
            lock.withLock { String(decoding: data, as: UTF8.self) }
        }
    }

    private nonisolated static let maxLineBytes = 256 * 1024

    private let model: AppModel
    private let log = Logger(subsystem: "io.github.larrykoo711.cc-moss", category: "events")
    private let holder = ProcessHolder()

    private var cursor = EventCursor()
    private var backoff = EventFollowBackoff()
    private(set) var state: State = .stopped {
        didSet {
            model.eventStreamActive = (state == .streaming)
        }
    }

    private var started = false
    private var panelShown = false
    private var backgroundAlertsActive = true
    private var sleeping = false
    private var legacyCliPath: String?
    private var observedCliPath: String?
    private var observingCLI = false
    private var generation: UInt64 = 0
    private var reconnectTask: Task<Void, Never>?

    // Legacy one-shot fallback state (only active on older CLIs without `--follow`).
    private var legacyObserving = false
    private var legacyFetching = false
    private var legacyAgain = false

    private var listeners: [([SessionEvent]) -> Void] = []

    init(model: AppModel) {
        self.model = model
    }

    deinit {
        holder.stopAll()
    }

    func listen(_ body: @escaping ([SessionEvent]) -> Void) {
        listeners.append(body)
    }

    func start() {
        started = true
        observedCliPath = model.cliPath
        if !observingCLI {
            observingCLI = true
            observeCLIPath()
        }
        reconcile()
    }

    func setPanelShown(_ shown: Bool) {
        guard panelShown != shown else { return }
        panelShown = shown
        reconcile()
    }

    func setBackgroundAlertsActive(_ active: Bool) {
        guard backgroundAlertsActive != active else { return }
        backgroundAlertsActive = active
        reconcile()
    }

    func pause() {
        guard !sleeping else { return }
        sleeping = true
        reconcile()
    }

    func resume() {
        guard sleeping else { return }
        sleeping = false
        backoff.reset()
        reconcile()
    }

    func stop() {
        started = false
        generation &+= 1
        reconnectTask?.cancel()
        reconnectTask = nil
        holder.stopAll()
        state = .stopped
    }

    // MARK: - CLI Path Observation

    private func observeCLIPath() {
        withObservationTracking {
            _ = model.cliPath
        } onChange: { [weak self] in
            Task { @MainActor in
                guard let self, self.started else { return }
                let nextPath = self.model.cliPath
                if nextPath != self.observedCliPath {
                    self.observedCliPath = nextPath
                    if self.legacyCliPath != nextPath {
                        self.legacyCliPath = nil
                    }
                    self.cursor.reset()
                    self.backoff.reset()
                    self.reconcile(forceRestart: true)
                }
                self.observeCLIPath()
            }
        }
    }

    // MARK: - State Machine

    private func reconcile(forceRestart: Bool = false) {
        guard started else { return }
        let wantStream = EventFeedPolicy.shouldStream(
            panelShown: panelShown,
            backgroundAlertsActive: backgroundAlertsActive,
            sleeping: sleeping
        )
        guard wantStream else {
            generation &+= 1
            reconnectTask?.cancel()
            reconnectTask = nil
            holder.stopAll()
            state = .paused
            return
        }
        guard let cliPath = model.cliPath, !cliPath.isEmpty else {
            generation &+= 1
            reconnectTask?.cancel()
            reconnectTask = nil
            holder.stopAll()
            state = .paused
            return
        }
        if legacyCliPath == cliPath {
            if state != .legacyOneShot {
                enterLegacyOneShot()
            }
            return
        }
        if !forceRestart,
           (state == .streaming && holder.isRunning) || (state == .reconnecting && reconnectTask != nil) {
            return
        }
        launchFollowStream(cliPath: cliPath)
    }

    private func launchFollowStream(cliPath: String) {
        generation &+= 1
        let gen = generation
        reconnectTask?.cancel()
        reconnectTask = nil
        holder.stopAll()

        let args = EventFeedPolicy.followArguments(since: cursor.since)
        let process = Process()
        process.executableURL = URL(fileURLWithPath: cliPath)
        process.arguments = args
        var env = ProcessInfo.processInfo.environment
        env["PATH"] = augmentedPath(for: cliPath, current: env["PATH"])
        env["CC_MOSS_LANG"] = L.lang == .zh ? "zh" : "en"
        process.environment = env

        let outPipe = Pipe()
        let errPipe = Pipe()
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = outPipe
        process.standardError = errPipe

        do {
            try process.run()
        } catch {
            try? outPipe.fileHandleForReading.close()
            try? outPipe.fileHandleForWriting.close()
            try? errPipe.fileHandleForReading.close()
            try? errPipe.fileHandleForWriting.close()
            log.error("events --follow launch failed: \(error.localizedDescription, privacy: .public)")
            state = .reconnecting
            scheduleReconnect(generation: gen, cliPath: cliPath)
            return
        }

        let readHandle = outPipe.fileHandleForReading
        let errHandle = errPipe.fileHandleForReading
        holder.replace(process)
        state = .streaming

        let startedAt = Date()
        let receivedFlag = LockedFlag()
        let stderrBuffer = LockedStderr()
        let errDone = DispatchSemaphore(value: 0)

        Thread.detachNewThread {
            defer {
                try? errHandle.close()
                errDone.signal()
            }
            while true {
                guard let chunk = try? errHandle.read(upToCount: 4096), !chunk.isEmpty else { break }
                stderrBuffer.append(chunk)
            }
        }

        // The stdout reader exclusively owns `readHandle` (closed in `defer`) and
        // delivers decoded event batches plus the trailing exit callback via strictly
        // FIFO `DispatchQueue.main.async` so burst events never reorder or drop tails.
        Thread.detachNewThread { [weak self] in
            defer {
                try? readHandle.close()
            }
            var parser = EventFollowParser(maxLineBytes: Self.maxLineBytes)

            while true {
                let chunk: Data?
                do {
                    chunk = try readHandle.read(upToCount: 4096)
                } catch {
                    break
                }
                guard let chunk, !chunk.isEmpty else { break }

                let batch = parser.append(chunk)
                if !batch.isEmpty {
                    receivedFlag.setTrue()
                    DispatchQueue.main.async { [weak self] in
                        MainActor.assumeIsolated {
                            self?.handleStreamEvents(batch, generation: gen)
                        }
                    }
                }
            }

            let trailing = parser.finish()
            if !trailing.isEmpty {
                receivedFlag.setTrue()
                DispatchQueue.main.async { [weak self] in
                    MainActor.assumeIsolated {
                        self?.handleStreamEvents(trailing, generation: gen)
                    }
                }
            }

            process.waitUntilExit()
            _ = errDone.wait(timeout: .now() + 0.5)
            let status = process.terminationStatus
            let stderr = stderrBuffer.string()
            let receivedAny = receivedFlag.read()

            DispatchQueue.main.async { [weak self] in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.holder.clear(ifSame: process)
                    self.handleStreamExit(
                        generation: gen,
                        status: status,
                        stderr: stderr,
                        receivedAnyEvent: receivedAny,
                        startedAt: startedAt,
                        cliPath: cliPath
                    )
                }
            }
        }
    }

    private func handleStreamEvents(_ events: [SessionEvent], generation gen: UInt64) {
        guard gen == generation, state == .streaming else { return }
        backoff.reset()
        let fresh = cursor.advance(batch: events)
        guard !fresh.isEmpty else { return }
        listeners.forEach { $0(fresh) }
    }

    private func handleStreamExit(
        generation gen: UInt64,
        status: Int32,
        stderr: String,
        receivedAnyEvent: Bool,
        startedAt: Date,
        cliPath: String
    ) {
        guard gen == generation else { return }
        if EventFeedPolicy.isLegacyUnsupported(
            status: status,
            stderr: stderr,
            receivedAnyEvent: receivedAnyEvent
        ) {
            log.info("cc-moss does not support events --follow; falling back to one-shot events")
            legacyCliPath = cliPath
            enterLegacyOneShot()
            return
        }
        guard started,
              EventFeedPolicy.shouldStream(
                  panelShown: panelShown,
                  backgroundAlertsActive: backgroundAlertsActive,
                  sleeping: sleeping
              ) else {
            state = started ? .paused : .stopped
            return
        }
        let uptime = Date().timeIntervalSince(startedAt)
        backoff.recordExit(receivedEvent: receivedAnyEvent, uptime: uptime)
        state = .reconnecting
        scheduleReconnect(generation: gen, cliPath: cliPath)
    }

    private func scheduleReconnect(generation gen: UInt64, cliPath: String) {
        let delay = backoff.nextDelay()
        reconnectTask?.cancel()
        reconnectTask = Task { @MainActor [weak self] in
            do {
                try await Task.sleep(for: .seconds(delay))
            } catch {
                return
            }
            guard let self, !Task.isCancelled, self.generation == gen else { return }
            self.reconnectTask = nil
            self.reconcile(forceRestart: true)
        }
    }

    // MARK: - Legacy One-Shot Fallback

    private func enterLegacyOneShot() {
        generation &+= 1
        reconnectTask?.cancel()
        reconnectTask = nil
        holder.stopAll()
        state = .legacyOneShot
        if !legacyObserving {
            legacyObserving = true
            observeSessionsLegacy()
        }
        fetchLegacy()
    }

    private func observeSessionsLegacy() {
        withObservationTracking {
            _ = model.sessions
        } onChange: { [weak self] in
            Task { @MainActor in
                guard let self else { return }
                guard self.state == .legacyOneShot else {
                    self.legacyObserving = false
                    return
                }
                self.fetchLegacy()
                self.observeSessionsLegacy()
            }
        }
    }

    private func fetchLegacy() {
        guard state == .legacyOneShot, let client = model.client else { return }
        guard !legacyFetching else {
            legacyAgain = true
            return
        }
        legacyFetching = true
        let since = cursor.since
        Task { [weak self] in
            let page = try? await client.events(since: since)
            guard let self else { return }
            self.legacyFetching = false
            guard self.state == .legacyOneShot else { return }
            if let page {
                let fresh = self.cursor.advance(page)
                if !fresh.isEmpty { self.listeners.forEach { $0(fresh) } }
            }
            if self.legacyAgain {
                self.legacyAgain = false
                self.fetchLegacy()
            }
        }
    }
}
