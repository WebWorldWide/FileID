import FileIDShared
import Foundation
import SQLite3

private let sqliteTransient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)

public struct SQLiteError: Error, LocalizedError, Sendable {
    public let code: Int32
    public let message: String
    public let sql: String?

    public var errorDescription: String? {
        if let sql, !sql.isEmpty {
            return "SQLite error \(code): \(message) [\(sql)]"
        }
        return "SQLite error \(code): \(message)"
    }
}

public enum SQLiteValue: Sendable, Equatable {
    case null
    case int64(Int64)
    case double(Double)
    case string(String)
    case data(Data)
}

public protocol SQLiteBindable: Sendable {
    var sqliteValue: SQLiteValue { get }
}

public protocol SQLiteDecodable: Sendable {
    static func fromSQLiteValue(_ value: SQLiteValue) -> Self?
}

extension SQLiteValue: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { self }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> SQLiteValue? { value }
}

extension Int64: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { .int64(self) }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> Int64? {
        switch value {
        case .int64(let v): v
        case .double(let v): Int64(exactly: v)
        default: nil
        }
    }
}

extension Int: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { .int64(Int64(self)) }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> Int? {
        guard let v = Int64.fromSQLiteValue(value) else { return nil }
        return Int(exactly: v)
    }
}

extension Int32: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { .int64(Int64(self)) }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> Int32? {
        guard let v = Int64.fromSQLiteValue(value) else { return nil }
        return Int32(exactly: v)
    }
}

extension Double: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { .double(self) }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> Double? {
        switch value {
        case .double(let v): v
        case .int64(let v): Double(v)
        default: nil
        }
    }
}

extension Float: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { .double(Double(self)) }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> Float? {
        guard let d = Double.fromSQLiteValue(value) else { return nil }
        return Float(d)
    }
}

extension Bool: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { .int64(self ? 1 : 0) }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> Bool? {
        switch value {
        case .int64(let v): v != 0
        case .double(let v): v != 0
        default: nil
        }
    }
}

extension String: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { .string(self) }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> String? {
        switch value {
        case .string(let s): s
        case .int64(let v): String(v)
        case .double(let v): String(v)
        case .data(let d): String(data: d, encoding: .utf8)
        case .null: nil
        }
    }
}

extension Data: SQLiteBindable, SQLiteDecodable {
    public var sqliteValue: SQLiteValue { .data(self) }
    public static func fromSQLiteValue(_ value: SQLiteValue) -> Data? {
        switch value {
        case .data(let d): d
        case .string(let s): Data(s.utf8)
        default: nil
        }
    }
}

extension Optional: SQLiteBindable where Wrapped: SQLiteBindable {
    public var sqliteValue: SQLiteValue {
        switch self {
        case .some(let wrapped): wrapped.sqliteValue
        case .none: .null
        }
    }
}

public struct SQLiteArguments: Sendable, ExpressibleByArrayLiteral {
    public var values: [SQLiteValue]

    public init() {
        self.values = []
    }

    public init(_ values: [any SQLiteBindable]) {
        self.values = values.map(\.sqliteValue)
    }

    public init(arrayLiteral elements: (any SQLiteBindable)...) {
        self.values = elements.map(\.sqliteValue)
    }

    public static func + (lhs: SQLiteArguments, rhs: SQLiteArguments) -> SQLiteArguments {
        var copy = lhs
        copy.values.append(contentsOf: rhs.values)
        return copy
    }

    public static func += (lhs: inout SQLiteArguments, rhs: SQLiteArguments) {
        lhs.values.append(contentsOf: rhs.values)
    }
}

public struct SQLiteColumnInfo: Sendable {
    public let name: String
}

public struct SQLiteRow: Sendable {
    private let names: [String]
    private let values: [SQLiteValue]
    private let indexByName: [String: Int]

    init(names: [String], values: [SQLiteValue]) {
        self.names = names
        self.values = values
        var map: [String: Int] = [:]
        map.reserveCapacity(names.count)
        for (idx, name) in names.enumerated() where map[name] == nil {
            map[name] = idx
        }
        self.indexByName = map
    }

    private func value(forColumn column: String) -> SQLiteValue {
        if let idx = indexByName[column] {
            return values[idx]
        }
        let lower = column.lowercased()
        if let idx = names.firstIndex(where: { $0.lowercased() == lower }) {
            return values[idx]
        }
        return .null
    }

    public subscript<T: SQLiteDecodable>(_ column: String) -> T? {
        T.fromSQLiteValue(value(forColumn: column))
    }

    public subscript<T: SQLiteDecodable>(_ column: String) -> T {
        let raw = value(forColumn: column)
        guard let decoded = T.fromSQLiteValue(raw) else {
            preconditionFailure("Could not decode column '\(column)' as \(T.self) from \(raw)")
        }
        return decoded
    }

    public static func fetchOne(
        _ db: SQLiteConnection,
        sql: String,
        arguments: SQLiteArguments = []
    ) throws -> SQLiteRow? {
        try db.fetchOneRow(sql: sql, arguments: arguments)
    }

    public static func fetchAll(
        _ db: SQLiteConnection,
        sql: String,
        arguments: SQLiteArguments = []
    ) throws -> [SQLiteRow] {
        try db.fetchAllRows(sql: sql, arguments: arguments)
    }
}

extension SQLiteDecodable {
    public static func fetchOne(
        _ db: SQLiteConnection,
        sql: String,
        arguments: SQLiteArguments = []
    ) throws -> Self? {
        try db.fetchOneScalar(Self.self, sql: sql, arguments: arguments)
    }

    public static func fetchAll(
        _ db: SQLiteConnection,
        sql: String,
        arguments: SQLiteArguments = []
    ) throws -> [Self] {
        try db.fetchAllScalars(Self.self, sql: sql, arguments: arguments)
    }
}

public final class SQLiteConnection {
    public let handle: OpaquePointer

    public init(handle: OpaquePointer) {
        self.handle = handle
    }

    public func execute(sql: String, arguments: SQLiteArguments = []) throws {
        if !arguments.values.isEmpty {
            let stmt = try prepare(sql: sql, arguments: arguments)
            defer { sqlite3_finalize(stmt) }
            while true {
                let rc = sqlite3_step(stmt)
                if rc == SQLITE_DONE { break }
                if rc == SQLITE_ROW { continue }
                throw lastError(code: rc, sql: sql)
            }
            return
        }

        try sql.withCString { cStr in
            var cursor: UnsafePointer<CChar>? = cStr
            while let current = cursor, current.pointee != 0 {
                var stmt: OpaquePointer?
                var tail: UnsafePointer<CChar>?
                let rc = sqlite3_prepare_v2(handle, current, -1, &stmt, &tail)
                if rc != SQLITE_OK {
                    throw lastError(code: rc, sql: sql)
                }
                if let stmt {
                    defer { sqlite3_finalize(stmt) }
                    while true {
                        let stepRC = sqlite3_step(stmt)
                        if stepRC == SQLITE_DONE { break }
                        if stepRC == SQLITE_ROW { continue }
                        throw lastError(code: stepRC, sql: sql)
                    }
                }
                cursor = tail
            }
        }
    }

    public func columns(in table: String) throws -> [SQLiteColumnInfo] {
        let quote = "\u{22}"
        let escaped = table.replacingOccurrences(of: quote, with: quote + quote)
        let rows = try fetchAllRows(sql: "PRAGMA table_info(\(quote)\(escaped)\(quote))", arguments: [])
        return rows.compactMap { row in
            guard let name: String = row["name"] else { return nil }
            return SQLiteColumnInfo(name: name)
        }
    }

    public func tableExists(_ name: String) throws -> Bool {
        let found = try fetchOneScalar(
            Int.self,
            sql: "SELECT 1 FROM sqlite_master WHERE type IN ('table', 'view') AND name = ? LIMIT 1",
            arguments: [name]
        )
        return found == 1
    }

    fileprivate func fetchOneRow(sql: String, arguments: SQLiteArguments) throws -> SQLiteRow? {
        let stmt = try prepare(sql: sql, arguments: arguments)
        defer { sqlite3_finalize(stmt) }
        let rc = sqlite3_step(stmt)
        if rc == SQLITE_ROW {
            return readRow(stmt)
        }
        if rc == SQLITE_DONE {
            return nil
        }
        throw lastError(code: rc, sql: sql)
    }

    fileprivate func fetchAllRows(sql: String, arguments: SQLiteArguments) throws -> [SQLiteRow] {
        let stmt = try prepare(sql: sql, arguments: arguments)
        defer { sqlite3_finalize(stmt) }
        var rows: [SQLiteRow] = []
        let count = Int(sqlite3_column_count(stmt))
        var names: [String] = []
        names.reserveCapacity(count)
        for col in 0..<count {
            if let cName = sqlite3_column_name(stmt, Int32(col)) {
                names.append(String(cString: cName))
            } else {
                names.append("")
            }
        }
        while true {
            let rc = sqlite3_step(stmt)
            if rc == SQLITE_ROW {
                var vals: [SQLiteValue] = []
                vals.reserveCapacity(count)
                for col in 0..<count {
                    vals.append(readValue(stmt, column: Int32(col)))
                }
                rows.append(SQLiteRow(names: names, values: vals))
            } else if rc == SQLITE_DONE {
                return rows
            } else {
                throw lastError(code: rc, sql: sql)
            }
        }
    }

    fileprivate func fetchOneScalar<T: SQLiteDecodable>(_ type: T.Type, sql: String, arguments: SQLiteArguments) throws -> T? {
        let stmt = try prepare(sql: sql, arguments: arguments)
        defer { sqlite3_finalize(stmt) }
        let rc = sqlite3_step(stmt)
        if rc == SQLITE_ROW {
            guard sqlite3_column_count(stmt) > 0 else { return nil }
            return T.fromSQLiteValue(readValue(stmt, column: 0))
        }
        if rc == SQLITE_DONE {
            return nil
        }
        throw lastError(code: rc, sql: sql)
    }

    fileprivate func fetchAllScalars<T: SQLiteDecodable>(_ type: T.Type, sql: String, arguments: SQLiteArguments) throws -> [T] {
        let stmt = try prepare(sql: sql, arguments: arguments)
        defer { sqlite3_finalize(stmt) }
        var out: [T] = []
        while true {
            let rc = sqlite3_step(stmt)
            if rc == SQLITE_ROW {
                if sqlite3_column_count(stmt) > 0,
                   let decoded = T.fromSQLiteValue(readValue(stmt, column: 0)) {
                    out.append(decoded)
                }
            } else if rc == SQLITE_DONE {
                return out
            } else {
                throw lastError(code: rc, sql: sql)
            }
        }
    }

    private func prepare(sql: String, arguments: SQLiteArguments) throws -> OpaquePointer {
        var stmt: OpaquePointer?
        let rc = sqlite3_prepare_v2(handle, sql, -1, &stmt, nil)
        guard rc == SQLITE_OK, let stmt else {
            if let stmt { sqlite3_finalize(stmt) }
            throw lastError(code: rc, sql: sql)
        }
        do {
            for (idx, arg) in arguments.values.enumerated() {
                let paramIndex = Int32(idx + 1)
                let bindRC: Int32
                switch arg {
                case .null:
                    bindRC = sqlite3_bind_null(stmt, paramIndex)
                case .int64(let v):
                    bindRC = sqlite3_bind_int64(stmt, paramIndex, v)
                case .double(let v):
                    bindRC = sqlite3_bind_double(stmt, paramIndex, v)
                case .string(let s):
                    bindRC = sqlite3_bind_text(stmt, paramIndex, s, -1, sqliteTransient)
                case .data(let d):
                    if d.isEmpty {
                        bindRC = sqlite3_bind_blob(stmt, paramIndex, nil, 0, sqliteTransient)
                    } else {
                        bindRC = d.withUnsafeBytes { raw in
                            sqlite3_bind_blob(stmt, paramIndex, raw.baseAddress, Int32(d.count), sqliteTransient)
                        }
                    }
                }
                if bindRC != SQLITE_OK {
                    throw lastError(code: bindRC, sql: sql)
                }
            }
            return stmt
        } catch {
            sqlite3_finalize(stmt)
            throw error
        }
    }

    private func readRow(_ stmt: OpaquePointer) -> SQLiteRow {
        let count = Int(sqlite3_column_count(stmt))
        var names: [String] = []
        var vals: [SQLiteValue] = []
        names.reserveCapacity(count)
        vals.reserveCapacity(count)
        for col in 0..<count {
            if let cName = sqlite3_column_name(stmt, Int32(col)) {
                names.append(String(cString: cName))
            } else {
                names.append("")
            }
            vals.append(readValue(stmt, column: Int32(col)))
        }
        return SQLiteRow(names: names, values: vals)
    }

    private func readValue(_ stmt: OpaquePointer, column: Int32) -> SQLiteValue {
        switch sqlite3_column_type(stmt, column) {
        case SQLITE_NULL:
            return .null
        case SQLITE_INTEGER:
            return .int64(sqlite3_column_int64(stmt, column))
        case SQLITE_FLOAT:
            return .double(sqlite3_column_double(stmt, column))
        case SQLITE_TEXT:
            if let cStr = sqlite3_column_text(stmt, column) {
                let bytes = Int(sqlite3_column_bytes(stmt, column))
                return .string(String(decoding: UnsafeBufferPointer(start: cStr, count: bytes), as: UTF8.self))
            }
            return .string("")
        case SQLITE_BLOB:
            let bytes = Int(sqlite3_column_bytes(stmt, column))
            guard bytes > 0, let ptr = sqlite3_column_blob(stmt, column) else {
                return .data(Data())
            }
            return .data(Data(bytes: ptr, count: bytes))
        default:
            return .null
        }
    }

    private func lastError(code: Int32, sql: String) -> Error {
        if code == SQLITE_INTERRUPT {
            return CancellationError()
        }
        let message = sqlite3_errmsg(handle).map { String(cString: $0) } ?? "SQLite error \(code)"
        return SQLiteError(code: code, message: message, sql: sql)
    }
}

public func registerLocalizedStandardCollation(on handle: OpaquePointer) throws {
    let rc = sqlite3_create_collation_v2(
        handle,
        LibrarySort.nameCollation,
        SQLITE_UTF8,
        nil,
        { _, len1, ptr1, len2, ptr2 -> Int32 in
            guard let ptr1, let ptr2 else {
                if ptr1 == nil && ptr2 == nil { return 0 }
                return ptr1 == nil ? -1 : 1
            }
            let s1 = String(
                decoding: UnsafeBufferPointer(start: ptr1.assumingMemoryBound(to: UInt8.self), count: Int(len1)),
                as: UTF8.self
            )
            let s2 = String(
                decoding: UnsafeBufferPointer(start: ptr2.assumingMemoryBound(to: UInt8.self), count: Int(len2)),
                as: UTF8.self
            )
            return Int32(s1.localizedStandardCompare(s2).rawValue)
        },
        nil
    )
    guard rc == SQLITE_OK else {
        let message = sqlite3_errmsg(handle).map { String(cString: $0) } ?? "Failed to register collation"
        throw SQLiteError(code: rc, message: message, sql: "collation \(LibrarySort.nameCollation)")
    }
}

/// Concurrent read-only SQLite connection pool over the engine's catalog.
public final class SQLiteReadPool: @unchecked Sendable {
    private let path: String
    private let maxReaders: Int
    private let condition = NSCondition()
    private var idle: [SQLiteConnection] = []
    private var checkedOut = 0
    private var closed = false
    private let isWAL: Bool
    private let asyncQueue = DispatchQueue(label: "com.fileid.sqlite.readpool", qos: .userInitiated, attributes: .concurrent)

    public init(path: String, maxReaders: Int = 6) throws {
        self.path = path
        let probe = try Self.openReadOnlyConnection(at: path)
        let mode = (try String.fetchOne(probe, sql: "PRAGMA journal_mode") ?? "").lowercased()
        let wal = mode == "wal"
        self.isWAL = wal
        self.maxReaders = wal ? max(1, maxReaders) : 1
        self.idle = [probe]
    }

    deinit {
        close()
    }

    public func close() {
        condition.lock()
        closed = true
        let handles = idle
        idle.removeAll()
        condition.broadcast()
        condition.unlock()
        for conn in handles {
            sqlite3_close_v2(conn.handle)
        }
    }

    public func read<T>(_ body: (SQLiteConnection) throws -> T) throws -> T {
        let conn = try acquireConnection()
        var returnToPool = true
        defer { releaseConnection(conn, keep: returnToPool) }
        do {
            return try body(conn)
        } catch {
            // Reset interrupted state before returning? Calling a fresh query clears sqlite3's
            // interrupt flag automatically on sqlite3_step, and SQLite docs note the next API call
            // or finalize resets it. Close on fatal I/O errors, keep otherwise.
            if let err = error as? SQLiteError, err.code == SQLITE_CORRUPT || err.code == SQLITE_IOERR {
                returnToPool = false
            }
            throw error
        }
    }

    private final class InterruptBox: @unchecked Sendable {
        private let lock = NSLock()
        private var handle: OpaquePointer?
        private var cancelled = false

        func set(_ ptr: OpaquePointer?) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            if cancelled { return false }
            handle = ptr
            return true
        }

        func clear() {
            lock.lock()
            handle = nil
            lock.unlock()
        }

        func cancel() {
            lock.lock()
            cancelled = true
            let ptr = handle
            lock.unlock()
            if let ptr {
                sqlite3_interrupt(ptr)
            }
        }
    }

    public func read<T: Sendable>(_ body: @Sendable @escaping (SQLiteConnection) throws -> T) async throws -> T {
        try Task.checkCancellation()
        let box = InterruptBox()
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                asyncQueue.async {
                    do {
                        let result = try self.read { conn in
                            guard box.set(conn.handle) else {
                                throw CancellationError()
                            }
                            defer { box.clear() }
                            return try body(conn)
                        }
                        continuation.resume(returning: result)
                    } catch {
                        continuation.resume(throwing: error)
                    }
                }
            }
        } onCancel: {
            box.cancel()
        }
    }

    private func acquireConnection() throws -> SQLiteConnection {
        condition.lock()
        while true {
            if closed {
                condition.unlock()
                throw SQLiteError(code: SQLITE_MISUSE, message: "Database reader pool is closed", sql: nil)
            }
            if let existing = idle.popLast() {
                checkedOut += 1
                condition.unlock()
                return existing
            }
            if checkedOut < maxReaders {
                checkedOut += 1
                condition.unlock()
                do {
                    return try Self.openReadOnlyConnection(at: path)
                } catch {
                    condition.lock()
                    checkedOut -= 1
                    condition.signal()
                    condition.unlock()
                    throw error
                }
            }
            condition.wait()
        }
    }

    private func releaseConnection(_ conn: SQLiteConnection, keep: Bool) {
        condition.lock()
        checkedOut -= 1
        let shouldClose = closed || !keep
        if !shouldClose {
            idle.append(conn)
        }
        condition.signal()
        condition.unlock()
        if shouldClose {
            sqlite3_close_v2(conn.handle)
        }
    }

    private static func openReadOnlyConnection(at path: String) throws -> SQLiteConnection {
        var raw: OpaquePointer?
        let rc = sqlite3_open_v2(path, &raw, SQLITE_OPEN_READONLY | SQLITE_OPEN_NOMUTEX, nil)
        guard rc == SQLITE_OK, let raw else {
            let message = raw.flatMap { sqlite3_errmsg($0).map { String(cString: $0) } } ?? "Failed to open SQLite database"
            if let raw { sqlite3_close_v2(raw) }
            throw SQLiteError(code: rc, message: message, sql: nil)
        }
        sqlite3_busy_timeout(raw, 2000)
        let conn = SQLiteConnection(handle: raw)
        do {
            try registerLocalizedStandardCollation(on: raw)
            try conn.execute(sql: """
                PRAGMA query_only = ON;
                PRAGMA cache_size = -32768;
                PRAGMA mmap_size = 268435456;
                PRAGMA temp_store = MEMORY;
                """)
            // Probe schema readability so an unopened WAL catalog without -shm fails cleanly.
            _ = try Int.fetchOne(conn, sql: "SELECT 1 FROM sqlite_master LIMIT 1")
            return conn
        } catch {
            sqlite3_close_v2(raw)
            throw error
        }
    }
}
