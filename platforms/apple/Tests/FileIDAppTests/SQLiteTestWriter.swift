import Foundation
import SQLite3
@testable import FileID

final class SQLiteTestWriter: @unchecked Sendable {
    private let lock = NSLock()
    private var raw: OpaquePointer?

    init(path: String = ":memory:", wal: Bool = false, busyTimeoutMs: Int32 = 5_000) throws {
        var handle: OpaquePointer?
        let flags = SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_NOMUTEX
        let rc = sqlite3_open_v2(path, &handle, flags, nil)
        guard rc == SQLITE_OK, let handle else {
            let msg = handle.flatMap { sqlite3_errmsg($0).map { String(cString: $0) } } ?? "Failed to open test SQLite"
            if let handle { sqlite3_close_v2(handle) }
            throw SQLiteError(code: rc, message: msg, sql: nil)
        }
        sqlite3_busy_timeout(handle, busyTimeoutMs)
        self.raw = handle
        let conn = SQLiteConnection(handle: handle)
        if wal {
            try conn.execute(sql: "PRAGMA journal_mode = WAL; SELECT 1 FROM sqlite_master LIMIT 1;")
        }
    }

    deinit {
        if let raw {
            sqlite3_close_v2(raw)
            self.raw = nil
        }
    }

    func close() throws {
        lock.lock()
        defer { lock.unlock() }
        if let raw {
            sqlite3_close_v2(raw)
            self.raw = nil
        }
    }

    func write(_ body: (SQLiteConnection) throws -> Void) throws {
        lock.lock()
        defer { lock.unlock() }
        guard let raw else {
            throw SQLiteError(code: SQLITE_MISUSE, message: "Test writer closed", sql: nil)
        }
        let conn = SQLiteConnection(handle: raw)
        try conn.execute(sql: "BEGIN IMMEDIATE")
        do {
            try body(conn)
            try conn.execute(sql: "COMMIT")
        } catch {
            try? conn.execute(sql: "ROLLBACK")
            throw error
        }
    }

    func writeWithoutTransaction(_ body: (SQLiteConnection) throws -> Void) throws {
        lock.lock()
        defer { lock.unlock() }
        guard let raw else {
            throw SQLiteError(code: SQLITE_MISUSE, message: "Test writer closed", sql: nil)
        }
        try body(SQLiteConnection(handle: raw))
    }

    func read<T>(_ body: (SQLiteConnection) throws -> T) throws -> T {
        lock.lock()
        defer { lock.unlock() }
        guard let raw else {
            throw SQLiteError(code: SQLITE_MISUSE, message: "Test writer closed", sql: nil)
        }
        return try body(SQLiteConnection(handle: raw))
    }
}
