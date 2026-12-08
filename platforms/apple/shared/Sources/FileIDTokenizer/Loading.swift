import Foundation

struct AddedTokenEntry {
    let content: [UInt8]
    let id: Int
    let special: Bool
    let characterCount: Int
}

/// `tokenizer.json`, read in one pass: the vocabulary and merges go straight into hash tables.
struct ParsedTokenizer {
    var table = TokenTable(capacity: 1 << 15)
    var addedTokens: [AddedTokenEntry] = []
    var merges = PairMap(capacity: 1 << 15)
    var spec: TokenizerSpec
    private var pendingMerges: [UInt8] = []
    private var pendingSpans: [(Int, Int, Int)] = []

    init(spec: TokenizerSpec) { self.spec = spec }

    mutating func resolvePendingMerges(table: TokenTable) throws {
        merges = PairMap(capacity: pendingSpans.count)
        try pendingMerges.withUnsafeBufferPointer { bytes in
            for (rank, (start, leftCount, rightCount)) in pendingSpans.enumerated() {
                let left = UnsafeBufferPointer(rebasing: bytes[start..<start + leftCount])
                let right = UnsafeBufferPointer(rebasing: bytes[start + leftCount..<start + leftCount + rightCount])
                let both = UnsafeBufferPointer(rebasing: bytes[start..<start + leftCount + rightCount])
                guard let leftID = table.lookup(left), let rightID = table.lookup(right), let mergedID = table.lookup(both) else {
                    throw TokenizerError("merge \(String(decoding: left, as: UTF8.self)) \(String(decoding: right, as: UTF8.self)) uses a token outside the vocabulary")
                }
                merges.set(PairMap.key(Int32(leftID), Int32(rightID)), UInt64(rank) << 32 | UInt64(UInt32(mergedID)))
            }
        }
        pendingMerges = []
        pendingSpans = []
    }
}

extension ModelTokenizer {
    static func readConfig(_ data: Data) throws -> [String: JSONValue] {
        let wanted: Set<String> = ["bos_token", "eos_token", "unk_token", "sep_token", "pad_token", "cls_token", "mask_token", "chat_template"]
        var config: [String: JSONValue] = [:]
        try data.withUnsafeBytes { raw in
            var reader = JSONReader(raw.bindMemory(to: UInt8.self))
            try reader.readObject { reader, key in
                let name = String(decoding: key, as: UTF8.self)
                if wanted.contains(name) { config[name] = try reader.readValue() } else { try reader.skipValue() }
            }
        }
        return config
    }

    static func readTokenizer(_ data: Data) throws -> ParsedTokenizer {
        try data.withUnsafeBytes { raw in
            var reader = JSONReader(raw.bindMemory(to: UInt8.self))
            var sections: [String: JSONValue] = [:]
            var model: [String: JSONValue] = [:]
            var table = TokenTable(capacity: 1 << 15)
            var mergeBytes: [UInt8] = []
            var mergeSpans: [(Int, Int, Int)] = []
            var addedTokens: [AddedTokenEntry] = []

            try reader.readObject { reader, key in
                switch String(decoding: key, as: UTF8.self) {
                case "normalizer", "pre_tokenizer", "post_processor", "decoder":
                    sections[String(decoding: key, as: UTF8.self)] = try reader.readValue()
                case "added_tokens":
                    guard case .array(let entries) = try reader.readValue() else { throw TokenizerError("added_tokens is not a list") }
                    for entry in entries {
                        guard let id = entry["id"]?.int, let content = entry["content"]?.string else { continue }
                        if entry["lstrip"]?.bool == true || entry["rstrip"]?.bool == true {
                            throw TokenizerError("unsupported added token option lstrip/rstrip on \(content)")
                        }
                        addedTokens.append(AddedTokenEntry(content: Array(content.utf8), id: id,
                                                           special: entry["special"]?.bool ?? false, characterCount: content.count))
                    }
                case "model":
                    try reader.readObject { reader, key in
                        switch String(decoding: key, as: UTF8.self) {
                        case "vocab":
                            if let type = model["type"]?.string, type != "BPE" {
                                throw TokenizerError("unsupported tokenizer model \(type); only BPE is implemented")
                            }
                            try reader.readObject { reader, token in
                                table.insert(token, id: try reader.readInt())
                            }
                        case "merges":
                            var left: [UInt8] = [], right: [UInt8] = []
                            try reader.readArray { reader in
                                left.removeAll(keepingCapacity: true)
                                right.removeAll(keepingCapacity: true)
                                if try reader.peek() == UInt8(ascii: "[") {
                                    var parts = 0
                                    try reader.readArray { reader in
                                        if parts == 0 { try reader.readString(into: &left) } else if parts == 1 { try reader.readString(into: &right) } else { try reader.skipValue() }
                                        parts += 1
                                    }
                                    guard parts >= 2 else { return }
                                } else {
                                    var line: [UInt8] = []
                                    try reader.readString(into: &line)
                                    let fields = line.split(separator: UInt8(ascii: " "), omittingEmptySubsequences: false)
                                    guard fields.count >= 2 else { throw TokenizerError("malformed merge \(String(decoding: line, as: UTF8.self))") }
                                    left.append(contentsOf: fields[0])
                                    right.append(contentsOf: fields[1])
                                }
                                let start = mergeBytes.count
                                mergeBytes.append(contentsOf: left)
                                mergeBytes.append(contentsOf: right)
                                mergeSpans.append((start, left.count, right.count))
                            }
                        default:
                            model[String(decoding: key, as: UTF8.self)] = try reader.readValue()
                        }
                    }
                default:
                    try reader.skipValue()
                }
            }

            let spec = try TokenizerSpec(normalizer: sections["normalizer"], preTokenizer: sections["pre_tokenizer"],
                                         postProcessor: sections["post_processor"], decoder: sections["decoder"], model: model)
            var parsed = ParsedTokenizer(spec: spec)
            parsed.table = table
            parsed.addedTokens = addedTokens
            parsed.setPending(mergeBytes, mergeSpans)
            return parsed
        }
    }
}

extension ParsedTokenizer {
    fileprivate mutating func setPending(_ bytes: [UInt8], _ spans: [(Int, Int, Int)]) {
        pendingMerges = bytes
        pendingSpans = spans
    }
}
