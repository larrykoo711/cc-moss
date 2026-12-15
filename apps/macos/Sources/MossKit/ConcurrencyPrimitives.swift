import Foundation

/// A thread-safe one-shot signal/value broadcast: the first `fire(_:)` wins and
/// resumes every current or future async waiter.
public final class Once<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: Value?
    private var waiters: [CheckedContinuation<Value, Never>] = []

    public init() {}

    public var isSet: Bool {
        lock.withLock { stored != nil }
    }

    /// Deliver the value once; subsequent calls are no-ops.
    public func fire(_ value: Value) {
        let waiting: [CheckedContinuation<Value, Never>] = lock.withLock {
            guard stored == nil else { return [] }
            stored = value
            defer { waiters = [] }
            return waiters
        }
        waiting.forEach { $0.resume(returning: value) }
    }

    /// Suspend until the value has been delivered (returns immediately if already set).
    public func value() async -> Value {
        await withCheckedContinuation { (c: CheckedContinuation<Value, Never>) in
            let ready: Value? = lock.withLock {
                if stored == nil { waiters.append(c) }
                return stored
            }
            if let ready { c.resume(returning: ready) }
        }
    }
}

/// Wraps a `CheckedContinuation` so concurrent callbacks or timeout timers can
/// race safely while guaranteeing the continuation resumes at most once.
public final class OnceContinuation<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Value, Never>?

    public init(_ continuation: CheckedContinuation<Value, Never>) {
        self.continuation = continuation
    }

    /// Resume the underlying continuation if it has not already resumed.
    /// Returns `true` if this call won the race.
    @discardableResult
    public func resume(_ value: Value) -> Bool {
        let target: CheckedContinuation<Value, Never>? = lock.withLock {
            defer { continuation = nil }
            return continuation
        }
        guard let target else { return false }
        target.resume(returning: value)
        return true
    }
}

/// Lightweight `NSLock`-protected mutable box for small cross-thread state.
public final class LockedBox<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: Value

    public init(_ initialValue: Value) {
        self.value = initialValue
    }

    public func withLock<R>(_ body: (inout Value) throws -> R) rethrows -> R {
        lock.lock()
        defer { lock.unlock() }
        return try body(&value)
    }

    public func get() -> Value {
        lock.withLock { value }
    }

    public func set(_ newValue: Value) {
        lock.withLock { value = newValue }
    }
}
