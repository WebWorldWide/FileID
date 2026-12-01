import Foundation

/// Log lines from the shared imaging code: JSON lines on stderr, which under the
/// Rust host is the engine-stderr log.
package enum ImagingLog {
    private static let lock = NSLock()

    package static func info(_ event: String, metrics: [String: Double] = [:]) {
        emit("info", event, error: nil, metrics: metrics)
    }

    package static func warn(_ event: String, error: String? = nil) {
        emit("warn", event, error: error, metrics: [:])
    }

    private static func emit(_ level: String, _ event: String, error: String?, metrics: [String: Double]) {
        var entry: [String: Any] = ["lvl": level, "ev": event, "src": "FileIDImaging"]
        entry["error"] = error
        for (key, value) in metrics { entry[key] = value }
        guard var line = try? JSONSerialization.data(withJSONObject: entry, options: [.sortedKeys]) else { return }
        line.append(0x0A)
        lock.lock(); defer { lock.unlock() }
        // The throwing API: `write(_:)` raises an Objective-C exception, which Swift cannot catch, when the log disk is full or stderr is closed, and that took the whole engine down.
        let stderr = FileHandle.standardError
        try? stderr.write(contentsOf: line)
    }
}

/// A value handed back from work that runs on another thread.
package final class ScanSideResult<T>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: T?
    package init() {}
    package func set(_ v: T) { lock.lock(); value = v; lock.unlock() }
    package func get() -> T? { lock.lock(); defer { lock.unlock() }; return value }
    package func take() -> T? { lock.lock(); defer { value = nil; lock.unlock() }; return value }
}
