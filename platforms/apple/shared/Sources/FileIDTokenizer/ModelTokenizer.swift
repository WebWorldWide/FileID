import Foundation

/// A byte-pair-encoding tokenizer loaded from a Hugging Face model folder (`tokenizer.json`,
/// `tokenizer_config.json` and the chat template). It reproduces swift-transformers 1.4.0's
/// output for every tokenizer in FileID's MLX catalog.
public final class ModelTokenizer: Sendable {
    public let bosToken: String?
    public let eosToken: String?
    public let unknownToken: String?
    public let unknownTokenID: Int?

    let tokens: TokenTable
    private let tokenStart: [UInt32]
    private let tokenEnd: [UInt32]
    private let isSpecial: [Bool]
    private let isAdded: [Bool]
    private let merges: PairMap
    private let added: AddedTokenMatcher
    private let spec: TokenizerSpec
    private let byteSymbols: [Int32]
    private let byteFallbackIDs: [Int32]
    private let postProcessor: [Int32?]?
    let chat: ChatTemplate
    let templateTokens: [String: String]

    /// Loads the tokenizer in `folder`.
    public convenience init(folder: URL) throws {
        let tokenizerURL = folder.appending(path: "tokenizer.json")
        let configURL = folder.appending(path: "tokenizer_config.json")
        let tokenizerData: Data, configData: Data
        do {
            tokenizerData = try NSData(contentsOfFile: tokenizerURL.path, options: .alwaysMapped) as Data
            configData = try NSData(contentsOfFile: configURL.path) as Data
        } catch {
            throw TokenizerError("cannot read the tokenizer files in \(folder.path): \(error.localizedDescription)")
        }
        var template: String?
        let jinjaURL = folder.appending(path: "chat_template.jinja")
        let jsonURL = folder.appending(path: "chat_template.json")
        if FileManager.default.fileExists(atPath: jinjaURL.path) {
            template = try? String(contentsOfFile: jinjaURL.path, encoding: .utf8)
        } else if FileManager.default.fileExists(atPath: jsonURL.path),
                  let data = FileManager.default.contents(atPath: jsonURL.path), let value = try? JSONReader.parse(data) {
            template = value["chat_template"]?.string
        }
        try self.init(tokenizerJSON: tokenizerData, configJSON: configData, chatTemplate: template)
    }

    /// `chatTemplate` overrides any template in `configJSON`.
    public init(tokenizerJSON: Data, configJSON: Data, chatTemplate: String? = nil) throws {
        let config = try Self.readConfig(configJSON)
        var parsed = try Self.readTokenizer(tokenizerJSON)

        func tokenString(_ key: String) -> String? { config[key]?.tokenContent }
        bosToken = tokenString("bos_token")
        eosToken = tokenString("eos_token")
        unknownToken = tokenString("unk_token")
        var templateTokens: [String: String] = [:]
        for key in ["bos_token", "eos_token", "unk_token", "sep_token", "pad_token", "cls_token", "mask_token"] {
            if let value = tokenString(key) { templateTokens[key] = value }
        }
        self.templateTokens = templateTokens

        var table = parsed.table
        for token in parsed.addedTokens {
            token.content.withUnsafeBufferPointer { table.insert($0, id: token.id) }
        }
        try parsed.resolvePendingMerges(table: table)
        tokens = table
        merges = parsed.merges
        spec = parsed.spec

        let count = max(table.maxID() + 1, 0)
        (tokenStart, tokenEnd) = table.spansByID(count: count)
        var isSpecial = [Bool](repeating: false, count: count)
        var isAdded = [Bool](repeating: false, count: count)
        for token in parsed.addedTokens {
            if token.special, token.id < count { isSpecial[token.id] = true }
            if let id = token.content.withUnsafeBufferPointer({ table.lookup($0) }), id < count { isAdded[id] = true }
        }
        self.isSpecial = isSpecial
        self.isAdded = isAdded

        let ordered = parsed.addedTokens.enumerated().sorted {
            let left = $0.element.characterCount, right = $1.element.characterCount
            return left != right ? left > right : $0.offset < $1.offset
        }
        added = AddedTokenMatcher(tokens: ordered.compactMap { entry in
            entry.element.content.withUnsafeBufferPointer { table.lookup($0) }.map { (entry.element.content, Int32($0)) }
        })

        byteSymbols = ByteLevel.chars.map { char in char.withUnsafeBufferPointer { table.lookup($0).map(Int32.init) ?? -1 } }
        byteFallbackIDs = (0..<256).map { byte in
            table.lookup(String(format: "<0x%02X>", byte)).map(Int32.init) ?? -1
        }

        let unknownID = unknownToken.flatMap { table.lookup($0) }
        unknownTokenID = unknownID
        if let items = parsed.spec.postProcessor {
            postProcessor = try items.map { item in
                guard let item else { return nil }
                guard let id = table.lookup(item) ?? unknownID else {
                    throw TokenizerError("post-processor token \(item) is not in the vocabulary")
                }
                return Int32(id)
            }
        } else {
            postProcessor = nil
        }

        let template: String? = chatTemplate ?? {
            if let string = config["chat_template"]?.string { return string }
            return config["chat_template"]?.array?.first { $0["name"]?.string == "default" }?["template"]?.string
        }()
        chat = ChatTemplate(template)
    }

    public var bosTokenID: Int? { bosToken.flatMap { tokens.lookup($0) } }
    public var eosTokenID: Int? { eosToken.flatMap { tokens.lookup($0) } }

    /// The id of `token`, or the unknown token's id.
    public func id(for token: String) -> Int? { tokens.lookup(token) ?? unknownTokenID }

    public func token(for id: Int) -> String? {
        guard id >= 0, id < tokenStart.count, tokenStart[id] != UInt32.max else { return nil }
        return tokens.arena.withUnsafeBufferPointer {
            String(decoding: UnsafeBufferPointer(rebasing: $0[Int(tokenStart[id])..<Int(tokenEnd[id])]), as: UTF8.self)
        }
    }

    // MARK: Encoding

    public func encode(_ text: String, addSpecialTokens: Bool = true) -> [Int] {
        var text = text
        var ids: [Int32] = []
        var scratch = Scratch()
        text.withUTF8 { bytes in
            ids.reserveCapacity(bytes.count / 3 + 4)
            guard !added.isEmpty else {
                encodeSection(bytes, first: true, into: &ids, &scratch)
                return
            }
            var section = 0, gapStart = 0, index = 0
            var matched = false
            while index < bytes.count {
                guard let match = added.match(bytes, at: index) else {
                    index += 1
                    continue
                }
                if gapStart < index {
                    encodeSection(UnsafeBufferPointer(rebasing: bytes[gapStart..<index]), first: section == 0, into: &ids, &scratch)
                    section += 1
                }
                ids.append(match.id)
                section += 1
                matched = true
                index = match.end
                gapStart = index
            }
            if !matched {
                encodeSection(bytes, first: true, into: &ids, &scratch)
            } else if gapStart < bytes.count {
                encodeSection(UnsafeBufferPointer(rebasing: bytes[gapStart...]), first: section == 0, into: &ids, &scratch)
            }
        }
        guard let postProcessor else { return ids.map(Int.init) }
        var result: [Int] = []
        result.reserveCapacity(ids.count + postProcessor.count)
        for item in postProcessor {
            if let special = item {
                if addSpecialTokens { result.append(Int(special)) }
            } else {
                for id in ids { result.append(Int(id)) }
            }
        }
        return result
    }

    private struct Scratch {
        var scalars: [UInt32] = []
        var other: [UInt32] = []
        var classes: [ScalarClass] = []
        var pieces: [Range<Int>] = []
        var nextPieces: [Range<Int>] = []
        var word: [UInt8] = []
        var symbols: [Int32] = []
        var symbolScalars: [UInt32] = []
        var ranks: [UInt64] = []
        var bpe = BPEState()
    }

    private func encodeSection(_ bytes: UnsafeBufferPointer<UInt8>, first: Bool, into ids: inout [Int32], _ s: inout Scratch) {
        s.scalars.removeAll(keepingCapacity: true)
        UTF8Decoding.append(bytes, to: &s.scalars)
        for step in spec.normalizer { normalize(step, &s) }

        s.pieces.removeAll(keepingCapacity: true)
        s.pieces.append(0..<s.scalars.count)
        var classified = false
        for step in spec.preTokenizer {
            switch step {
            case .split(let pattern):
                if !classified {
                    s.classes.removeAll(keepingCapacity: true)
                    for value in s.scalars { s.classes.append(ScalarClass.of(value)) }
                    classified = true
                }
                s.nextPieces.removeAll(keepingCapacity: true)
                s.scalars.withUnsafeBufferPointer { values in
                    s.classes.withUnsafeBufferPointer { classes in
                        for piece in s.pieces {
                            pattern.split(values, classes, piece.lowerBound, piece.upperBound, into: &s.nextPieces)
                        }
                    }
                }
                swap(&s.pieces, &s.nextPieces)
            case .splitScalar(let separator):
                s.nextPieces.removeAll(keepingCapacity: true)
                for piece in s.pieces {
                    var start = piece.lowerBound
                    for index in piece where s.scalars[index] == separator {
                        if start < index { s.nextPieces.append(start..<index) }
                        s.nextPieces.append(index..<index + 1)
                        start = index + 1
                    }
                    if start < piece.upperBound { s.nextPieces.append(start..<piece.upperBound) }
                }
                swap(&s.pieces, &s.nextPieces)
            case .metaspace(let replacement, let always, let firstOnly):
                s.pieces.removeAll(keepingCapacity: true)
                guard !s.scalars.isEmpty else { break }
                for index in s.scalars.indices where s.scalars[index] == 0x20 { s.scalars[index] = replacement }
                if s.scalars[0] != replacement, always || (firstOnly && first) { s.scalars.insert(replacement, at: 0) }
                var start = 0
                for index in 1..<s.scalars.count where s.scalars[index] == replacement {
                    s.pieces.append(start..<index)
                    start = index
                }
                s.pieces.append(start..<s.scalars.count)
            }
        }
        for piece in s.pieces { encodeWord(piece, into: &ids, &s) }
    }

    private func normalize(_ step: NormalizerStep, _ s: inout Scratch) {
        switch step {
        case .nfc:
            guard s.scalars.contains(where: { $0 >= 0x300 }) else { return }
            var view = String.UnicodeScalarView()
            for value in s.scalars { view.append(Unicode.Scalar(value)!) }
            let normalized = String(view).precomposedStringWithCanonicalMapping
            s.scalars.removeAll(keepingCapacity: true)
            for scalar in normalized.unicodeScalars { s.scalars.append(scalar.value) }
        case .replace(let pattern, let content):
            guard let head = pattern.first, s.scalars.contains(head) else { return }
            s.other.removeAll(keepingCapacity: true)
            var index = 0
            let count = s.scalars.count
            while index < count {
                if s.scalars[index] == head, index + pattern.count <= count,
                   pattern.count == 1 || s.scalars[index..<index + pattern.count].elementsEqual(pattern) {
                    s.other.append(contentsOf: content)
                    index += pattern.count
                } else {
                    s.other.append(s.scalars[index])
                    index += 1
                }
            }
            swap(&s.scalars, &s.other)
        case .prepend(let prefix):
            s.scalars.insert(contentsOf: prefix, at: 0)
        }
    }

    private func encodeWord(_ piece: Range<Int>, into ids: inout [Int32], _ s: inout Scratch) {
        s.symbols.removeAll(keepingCapacity: true)
        s.symbolScalars.removeAll(keepingCapacity: true)
        let byteLevel = spec.byteLevelWords
        for index in piece {
            let value = s.scalars[index]
            if byteLevel {
                UTF8Decoding.forEachByte(of: value) { byte in
                    s.symbols.append(byteSymbols[Int(byte)])
                    s.symbolScalars.append(ByteLevel.scalars[Int(byte)])
                }
            } else {
                var utf8: (UInt8, UInt8, UInt8, UInt8) = (0, 0, 0, 0)
                let length = withUnsafeMutableBytes(of: &utf8) { raw in
                    var n = 0
                    UTF8Decoding.forEachByte(of: value) { raw[n] = $0; n += 1 }
                    return n
                }
                let id = withUnsafeBytes(of: &utf8) { raw in
                    tokens.lookup(UnsafeBufferPointer(rebasing: raw.bindMemory(to: UInt8.self)[0..<length]))
                }
                s.symbols.append(id.map(Int32.init) ?? -1)
                s.symbolScalars.append(value)
            }
        }
        if s.symbols.isEmpty { return }

        if spec.ignoreMerges, s.symbols.count > 1 {
            s.word.removeAll(keepingCapacity: true)
            for value in s.symbolScalars { UTF8Decoding.forEachByte(of: value) { s.word.append($0) } }
            if let id = s.word.withUnsafeBufferPointer({ tokens.lookup($0) }) {
                ids.append(Int32(id))
                return
            }
        }

        if s.symbols.count > 1 {
            if s.symbols.count <= 48 {
                mergeShort(&s.symbols, &s.symbolScalars, &s.ranks)
            } else {
                s.bpe.merge(&s.symbols, &s.symbolScalars, merges)
            }
        }

        let fuse = spec.fuseUnknown && unknownTokenID != nil
        let unknown = Int32(unknownTokenID ?? -1)
        var previousUnknown = false
        func emit(_ id: Int32) {
            if fuse {
                let isUnknown = id == unknown
                if isUnknown && previousUnknown { return }
                previousUnknown = isUnknown
            }
            ids.append(id)
        }
        for (index, id) in s.symbols.enumerated() {
            if id >= 0 {
                emit(id)
                continue
            }
            if spec.byteFallback {
                var all = true
                UTF8Decoding.forEachByte(of: s.symbolScalars[index]) { if byteFallbackIDs[Int($0)] < 0 { all = false } }
                if all {
                    UTF8Decoding.forEachByte(of: s.symbolScalars[index]) { emit(byteFallbackIDs[Int($0)]) }
                    continue
                }
            }
            if unknownToken != nil, unknown >= 0 { emit(unknown) }
        }
    }

    /// BPE for short words: repeatedly merge the lowest-ranked adjacent pair, leftmost first.
    private func mergeShort(_ symbols: inout [Int32], _ scalars: inout [UInt32], _ ranks: inout [UInt64]) {
        ranks.removeAll(keepingCapacity: true)
        for index in 0..<symbols.count - 1 { ranks.append(pairValue(symbols[index], symbols[index + 1])) }
        var count = symbols.count
        while true {
            var best = UInt64.max, at = -1
            for index in 0..<count - 1 where ranks[index] < best {
                best = ranks[index]
                at = index
            }
            if at < 0 { break }
            symbols[at] = Int32(truncatingIfNeeded: best & 0xFFFF_FFFF)
            symbols.remove(at: at + 1)
            scalars.remove(at: at + 1)
            ranks.remove(at: at)
            count -= 1
            if at > 0 { ranks[at - 1] = pairValue(symbols[at - 1], symbols[at]) }
            if at < count - 1 { ranks[at] = pairValue(symbols[at], symbols[at + 1]) }
        }
    }

    @inline(__always) private func pairValue(_ left: Int32, _ right: Int32) -> UInt64 {
        guard left >= 0, right >= 0 else { return UInt64.max }
        return merges.get(PairMap.key(left, right))
    }

    // MARK: Decoding

    public func decode(_ ids: [Int], skipSpecialTokens: Bool = false) -> String {
        var out: [UInt8] = []
        var group: [UInt8] = []
        out.reserveCapacity(ids.count * 4)
        func flush() {
            guard !group.isEmpty else { return }
            out.append(contentsOf: String(decoding: group, as: UTF8.self).utf8)
            group.removeAll(keepingCapacity: true)
        }
        tokens.arena.withUnsafeBufferPointer { arena in
            for id in ids {
                guard id >= 0, id < tokenStart.count, tokenStart[id] != UInt32.max else { continue }
                if skipSpecialTokens, isSpecial[id] { continue }
                let token = UnsafeBufferPointer(rebasing: arena[Int(tokenStart[id])..<Int(tokenEnd[id])])
                switch spec.decoder {
                case nil:
                    out.append(contentsOf: token)
                case .byteLevel:
                    if isAdded[id] {
                        flush()
                        out.append(contentsOf: token)
                    } else {
                        ByteLevel.decode(token, into: &group)
                    }
                case .pieces(let replace, _, _):
                    if let byte = Self.byteFallbackValue(token) {
                        group.append(byte)
                    } else {
                        flush()
                        if let replace { Self.replace(token, replace.pattern, replace.content, into: &out) } else { out.append(contentsOf: token) }
                    }
                }
            }
        }
        flush()
        var text = String(decoding: out, as: UTF8.self)
        if case .pieces(_, let start, let stop) = spec.decoder {
            var trimmed = 0
            while trimmed < start, text.first == " " { text.removeFirst(); trimmed += 1 }
            trimmed = 0
            while trimmed < stop, text.last == " " { text.removeLast(); trimmed += 1 }
        }
        return text
    }

    private static func byteFallbackValue(_ token: UnsafeBufferPointer<UInt8>) -> UInt8? {
        guard token.count == 6, token[0] == UInt8(ascii: "<"), token[1] == UInt8(ascii: "0"),
              token[2] == UInt8(ascii: "x"), token[5] == UInt8(ascii: ">"),
              let high = hexValue(token[3]), let low = hexValue(token[4]) else { return nil }
        return high << 4 | low
    }

    private static func hexValue(_ byte: UInt8) -> UInt8? {
        switch byte {
        case 0x30...0x39: byte - 0x30
        case 0x41...0x46: byte - 0x41 + 10
        case 0x61...0x66: byte - 0x61 + 10
        default: nil
        }
    }

    private static func replace(_ token: UnsafeBufferPointer<UInt8>, _ pattern: [UInt8], _ content: [UInt8], into out: inout [UInt8]) {
        var index = 0
        while index < token.count {
            if token[index] == pattern[0], index + pattern.count <= token.count,
               token[index..<index + pattern.count].elementsEqual(pattern) {
                out.append(contentsOf: content)
                index += pattern.count
            } else {
                out.append(token[index])
                index += 1
            }
        }
    }
}

/// Byte-pair merging for long words with a heap, in the same order as the short path.
struct BPEState {
    private var previous: [Int] = []
    private var next: [Int] = []
    private var heap: [UInt64] = []

    mutating func merge(_ symbols: inout [Int32], _ scalars: inout [UInt32], _ merges: PairMap) {
        let count = symbols.count
        previous = Array(-1..<(count - 1))
        next = Array(1...count)
        next[count - 1] = -1
        heap.removeAll(keepingCapacity: true)

        func rank(_ left: Int) -> UInt64 {
            let right = next[left]
            guard right >= 0, symbols[left] >= 0, symbols[right] >= 0 else { return UInt64.max }
            return merges.get(PairMap.key(symbols[left], symbols[right]))
        }
        func push(_ left: Int) {
            let value = rank(left)
            guard value != UInt64.max else { return }
            heap.append((value >> 32) << 32 | UInt64(left))
            var child = heap.count - 1
            while child > 0 {
                let parent = (child - 1) / 2
                if heap[parent] <= heap[child] { break }
                heap.swapAt(parent, child)
                child = parent
            }
        }
        func pop() -> UInt64? {
            guard let top = heap.first else { return nil }
            let last = heap.removeLast()
            if !heap.isEmpty {
                heap[0] = last
                var parent = 0
                while true {
                    let left = 2 * parent + 1, right = left + 1
                    var smallest = parent
                    if left < heap.count, heap[left] < heap[smallest] { smallest = left }
                    if right < heap.count, heap[right] < heap[smallest] { smallest = right }
                    if smallest == parent { break }
                    heap.swapAt(parent, smallest)
                    parent = smallest
                }
            }
            return top
        }

        var alive = [Bool](repeating: true, count: count)
        for index in 0..<(count - 1) { push(index) }
        while let top = pop() {
            let left = Int(top & 0xFFFF_FFFF)
            guard alive[left] else { continue }
            let right = next[left]
            guard right >= 0, alive[right] else { continue }
            let value = rank(left)
            guard value != UInt64.max, value >> 32 == top >> 32 else { continue }
            symbols[left] = Int32(truncatingIfNeeded: value & 0xFFFF_FFFF)
            let after = next[right]
            next[left] = after
            if after >= 0 { previous[after] = left }
            alive[right] = false
            if previous[left] >= 0 { push(previous[left]) }
            push(left)
        }
        var write = 0
        var cursor = 0
        while cursor >= 0 {
            symbols[write] = symbols[cursor]
            scalars[write] = scalars[cursor]
            write += 1
            cursor = next[cursor]
        }
        symbols.removeSubrange(write...)
        scalars.removeSubrange(write...)
    }
}

enum UTF8Decoding {
    static func append(_ bytes: UnsafeBufferPointer<UInt8>, to scalars: inout [UInt32]) {
        var index = 0
        let count = bytes.count
        while index < count {
            let lead = UInt32(bytes[index])
            if lead < 0x80 {
                scalars.append(lead)
                index += 1
            } else if lead < 0xE0 {
                scalars.append((lead & 0x1F) << 6 | UInt32(bytes[index + 1] & 0x3F))
                index += 2
            } else if lead < 0xF0 {
                scalars.append((lead & 0x0F) << 12 | UInt32(bytes[index + 1] & 0x3F) << 6 | UInt32(bytes[index + 2] & 0x3F))
                index += 3
            } else {
                scalars.append((lead & 0x07) << 18 | UInt32(bytes[index + 1] & 0x3F) << 12
                    | UInt32(bytes[index + 2] & 0x3F) << 6 | UInt32(bytes[index + 3] & 0x3F))
                index += 4
            }
        }
    }

    @inline(__always)
    static func forEachByte(of value: UInt32, _ body: (UInt8) -> Void) {
        if value < 0x80 {
            body(UInt8(value))
        } else if value < 0x800 {
            body(UInt8(0xC0 | value >> 6))
            body(UInt8(0x80 | value & 0x3F))
        } else if value < 0x10000 {
            body(UInt8(0xE0 | value >> 12))
            body(UInt8(0x80 | value >> 6 & 0x3F))
            body(UInt8(0x80 | value & 0x3F))
        } else {
            body(UInt8(0xF0 | value >> 18))
            body(UInt8(0x80 | value >> 12 & 0x3F))
            body(UInt8(0x80 | value >> 6 & 0x3F))
            body(UInt8(0x80 | value & 0x3F))
        }
    }
}

/// GPT-2's reversible map from bytes to printable characters.
enum ByteLevel {
    static let scalars: [UInt32] = {
        var printable = Array(0x21...0x7E) + Array(0xA1...0xAC) + Array(0xAE...0xFF)
        var table = [UInt32](repeating: 0, count: 256)
        for byte in printable { table[byte] = UInt32(byte) }
        var extra: UInt32 = 256
        for byte in 0..<256 where !printable.contains(byte) {
            table[byte] = extra
            extra += 1
        }
        printable.removeAll()
        return table
    }()

    static let chars: [[UInt8]] = scalars.map { value in
        var bytes: [UInt8] = []
        UTF8Decoding.forEachByte(of: value) { bytes.append($0) }
        return bytes
    }

    /// Scalar value (below 0x144) to byte, or -1.
    private static let bytesByScalar: [Int16] = {
        var table = [Int16](repeating: -1, count: 0x144)
        for (byte, value) in scalars.enumerated() { table[Int(value)] = Int16(byte) }
        return table
    }()

    static func decode(_ token: UnsafeBufferPointer<UInt8>, into out: inout [UInt8]) {
        var index = 0
        while index < token.count {
            let lead = token[index]
            var value = UInt32(lead)
            var length = 1
            if lead >= 0xC0, lead < 0xE0, index + 1 < token.count {
                value = UInt32(lead & 0x1F) << 6 | UInt32(token[index + 1] & 0x3F)
                length = 2
            } else if lead >= 0xE0 {
                length = lead >= 0xF0 ? 4 : 3
            }
            if length <= 2, value < 0x144, bytesByScalar[Int(value)] >= 0 {
                out.append(UInt8(bytesByScalar[Int(value)]))
            } else {
                out.append(contentsOf: token[index..<min(index + length, token.count)])
            }
            index += length
        }
    }
}
