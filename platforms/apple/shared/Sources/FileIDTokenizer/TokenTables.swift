import Foundation

@inline(__always)
func hashBytes(_ base: UnsafePointer<UInt8>, _ count: Int) -> UInt64 {
    var h: UInt64 = 0x9E37_79B9_7F4A_7C15 ^ UInt64(truncatingIfNeeded: count)
    var i = 0
    let raw = UnsafeRawPointer(base)
    while i + 8 <= count {
        h = (h ^ raw.loadUnaligned(fromByteOffset: i, as: UInt64.self)) &* 0xBF58_476D_1CE4_E5B9
        h ^= h >> 31
        i += 8
    }
    var tail: UInt64 = 0
    var shift: UInt64 = 0
    while i < count {
        tail |= UInt64(base[i]) << shift
        shift += 8
        i += 1
    }
    h = (h ^ tail) &* 0x94D0_49BB_1331_11EB
    return h ^ (h >> 29)
}

/// Token strings (UTF-8) in one byte arena, with an open-addressing index from string to id.
struct TokenTable: Sendable {
    private(set) var arena: [UInt8] = []
    private var starts: [UInt32] = []
    private var ends: [UInt32] = []
    private var ids: [Int32] = []
    private var slots: [Int32]
    private var mask: Int

    init(capacity: Int) {
        var size = 1024
        while size < capacity * 2 { size <<= 1 }
        slots = Array(repeating: -1, count: size)
        mask = size - 1
        arena.reserveCapacity(capacity * 8)
        starts.reserveCapacity(capacity)
        ends.reserveCapacity(capacity)
        ids.reserveCapacity(capacity)
    }

    var count: Int { ids.count }

    /// Adds or re-points `bytes`; a later insertion of the same string wins, as in a merged dictionary.
    mutating func insert(_ bytes: UnsafeBufferPointer<UInt8>, id: Int) {
        if ids.count * 2 >= slots.count { grow() }
        let hash = bytes.isEmpty ? hashBytes(UnsafePointer(bitPattern: 1)!, 0) : hashBytes(bytes.baseAddress!, bytes.count)
        var slot = Int(truncatingIfNeeded: hash) & mask
        while true {
            let entry = Int(slots[slot])
            if entry < 0 {
                slots[slot] = Int32(ids.count)
                starts.append(UInt32(arena.count))
                arena.append(contentsOf: bytes)
                ends.append(UInt32(arena.count))
                ids.append(Int32(id))
                return
            }
            if equal(entry, bytes) {
                ids[entry] = Int32(id)
                return
            }
            slot = (slot + 1) & mask
        }
    }

    @inline(__always)
    private func equal(_ entry: Int, _ bytes: UnsafeBufferPointer<UInt8>) -> Bool {
        let start = Int(starts[entry]), end = Int(ends[entry])
        guard end - start == bytes.count else { return false }
        if bytes.isEmpty { return true }
        return arena.withUnsafeBufferPointer { memcmp($0.baseAddress! + start, bytes.baseAddress!, bytes.count) == 0 }
    }

    @inline(__always)
    func lookup(_ bytes: UnsafeBufferPointer<UInt8>) -> Int? {
        let hash = bytes.isEmpty ? hashBytes(UnsafePointer(bitPattern: 1)!, 0) : hashBytes(bytes.baseAddress!, bytes.count)
        var slot = Int(truncatingIfNeeded: hash) & mask
        while true {
            let entry = Int(slots[slot])
            if entry < 0 { return nil }
            if equal(entry, bytes) { return Int(ids[entry]) }
            slot = (slot + 1) & mask
        }
    }

    func lookup(_ string: String) -> Int? {
        var string = string
        return string.withUTF8 { lookup($0) }
    }

    private mutating func grow() {
        let size = slots.count * 2
        slots = Array(repeating: -1, count: size)
        mask = size - 1
        arena.withUnsafeBufferPointer { arena in
            for entry in 0..<ids.count {
                let start = Int(starts[entry])
                let count = Int(ends[entry]) - start
                let hash = count == 0 ? hashBytes(UnsafePointer(bitPattern: 1)!, 0) : hashBytes(arena.baseAddress! + start, count)
                var slot = Int(truncatingIfNeeded: hash) & mask
                while slots[slot] >= 0 { slot = (slot + 1) & mask }
                slots[slot] = Int32(entry)
            }
        }
    }

    /// Byte range of each id's string; the last insertion for an id wins.
    func spansByID(count: Int) -> (starts: [UInt32], ends: [UInt32]) {
        var byStart = Array(repeating: UInt32.max, count: count)
        var byEnd = Array(repeating: UInt32(0), count: count)
        for entry in 0..<ids.count {
            let id = Int(ids[entry])
            guard id >= 0, id < count else { continue }
            byStart[id] = starts[entry]
            byEnd[id] = ends[entry]
        }
        return (byStart, byEnd)
    }

    func maxID() -> Int { Int(ids.max() ?? -1) }
}

/// Open-addressing map from a 64-bit key to a 64-bit value; the merge table and the added-token trie.
struct PairMap: Sendable {
    private var keys: [UInt64]
    private var values: [UInt64]
    private var mask: Int
    private(set) var count = 0
    private static let empty = UInt64.max
    static let missing = UInt64.max

    init(capacity: Int) {
        var size = 64
        while size < capacity * 2 { size <<= 1 }
        keys = Array(repeating: Self.empty, count: size)
        values = Array(repeating: 0, count: size)
        mask = size - 1
    }

    @inline(__always) static func key(_ high: Int32, _ low: Int32) -> UInt64 {
        UInt64(UInt32(bitPattern: high)) << 32 | UInt64(UInt32(bitPattern: low))
    }

    @inline(__always) private static func slot(_ key: UInt64, _ mask: Int) -> Int {
        var h = key &* 0x9E37_79B9_7F4A_7C15
        h ^= h >> 29
        return Int(truncatingIfNeeded: h) & mask
    }

    mutating func set(_ key: UInt64, _ value: UInt64) {
        if (count + 1) * 2 > keys.count { grow() }
        var slot = Self.slot(key, mask)
        while keys[slot] != Self.empty, keys[slot] != key { slot = (slot + 1) & mask }
        if keys[slot] == Self.empty { count += 1 }
        keys[slot] = key
        values[slot] = value
    }

    /// The value for `key`, or `PairMap.missing`.
    @inline(__always)
    func get(_ key: UInt64) -> UInt64 {
        keys.withUnsafeBufferPointer { keys in
            var slot = Self.slot(key, mask)
            while true {
                let stored = keys[slot]
                if stored == key { return values[slot] }
                if stored == Self.empty { return Self.missing }
                slot = (slot + 1) & mask
            }
        }
    }

    private mutating func grow() {
        let oldKeys = keys, oldValues = values
        let size = keys.count * 2
        keys = Array(repeating: Self.empty, count: size)
        values = Array(repeating: 0, count: size)
        mask = size - 1
        for index in 0..<oldKeys.count where oldKeys[index] != Self.empty {
            var slot = Self.slot(oldKeys[index], mask)
            while keys[slot] != Self.empty { slot = (slot + 1) & mask }
            keys[slot] = oldKeys[index]
            values[slot] = oldValues[index]
        }
    }
}
