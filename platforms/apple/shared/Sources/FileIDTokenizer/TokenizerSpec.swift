import Foundation

public struct TokenizerError: Error, CustomStringConvertible, Equatable {
    public let description: String
    init(_ description: String) { self.description = description }
}

enum NormalizerStep: Sendable {
    case nfc
    case replace(pattern: [UInt32], content: [UInt32])
    case prepend([UInt32])
}

enum PreTokenizerStep: Sendable {
    case split(SplitPattern)
    /// A literal one-scalar `Split`, isolating each occurrence.
    case splitScalar(UInt32)
    case metaspace(replacement: UInt32, prependAlways: Bool, prependFirst: Bool)
}

enum DecoderKind: Sendable {
    /// GPT-2 byte-level: added tokens pass through, every other run of tokens is mapped back to bytes.
    case byteLevel
    /// SentencePiece-style: `▁` becomes a space, `<0xHH>` runs become bytes, then up to `stripStart`
    /// leading and `stripStop` trailing spaces are removed.
    case pieces(replace: (pattern: [UInt8], content: [UInt8])?, stripStart: Int, stripStop: Int)
}

/// The parts of `tokenizer.json` other than the vocabulary and merges.
struct TokenizerSpec {
    var normalizer: [NormalizerStep] = []
    var preTokenizer: [PreTokenizerStep] = []
    var byteLevelWords = false
    var decoder: DecoderKind?
    /// `nil` entries stand for the input sequence.
    var postProcessor: [String?]?
    var byteFallback = false
    var ignoreMerges = false
    var fuseUnknown = false

    static func scalars(_ string: String) -> [UInt32] { string.unicodeScalars.map(\.value) }

    init(normalizer: JSONValue?, preTokenizer: JSONValue?, postProcessor: JSONValue?, decoder: JSONValue?, model: [String: JSONValue]) throws {
        if let normalizer, !normalizer.isNull { self.normalizer = try Self.normalizerSteps(normalizer) }
        if let preTokenizer, !preTokenizer.isNull { try readPreTokenizer(preTokenizer) }
        if let decoder, !decoder.isNull { self.decoder = try Self.decoderKind(decoder) }
        if let postProcessor, !postProcessor.isNull { self.postProcessor = try Self.postProcessorItems(postProcessor) }

        guard model["type"]?.string ?? "BPE" == "BPE" else {
            throw TokenizerError("unsupported tokenizer model \(model["type"]?.string ?? "?"); only BPE is implemented")
        }
        for key in ["continuing_subword_prefix", "end_of_word_suffix"] {
            if let value = model[key], !value.isNull, value.string != "" {
                throw TokenizerError("unsupported BPE option \(key)")
            }
        }
        if let dropout = model["dropout"], !dropout.isNull { throw TokenizerError("unsupported BPE dropout") }
        byteFallback = model["byte_fallback"]?.bool ?? false
        ignoreMerges = model["ignore_merges"]?.bool ?? false
        fuseUnknown = model["fuse_unk"]?.bool ?? false
    }

    private static func normalizerSteps(_ config: JSONValue) throws -> [NormalizerStep] {
        switch config["type"]?.string {
        case "Sequence":
            return try (config["normalizers"]?.array ?? []).flatMap(normalizerSteps)
        case "NFC":
            return [.nfc]
        case "Replace":
            guard let pattern = config["pattern"]?["String"]?.string, let content = config["content"]?.string, !pattern.isEmpty else {
                throw TokenizerError("unsupported Replace normalizer: only literal string patterns are implemented")
            }
            return [.replace(pattern: scalars(pattern), content: scalars(content))]
        case "Prepend":
            return [.prepend(scalars(config["prepend"]?.string ?? ""))]
        case let other:
            throw TokenizerError("unsupported normalizer \(other ?? "?")")
        }
    }

    private mutating func readPreTokenizer(_ config: JSONValue) throws {
        let steps = config["type"]?.string == "Sequence" ? config["pretokenizers"]?.array ?? [] : [config]
        for (index, step) in steps.enumerated() {
            guard !byteLevelWords else { throw TokenizerError("unsupported pre-tokenizer after ByteLevel") }
            switch step["type"]?.string {
            case "Split":
                if let regex = step["pattern"]?["Regex"]?.string {
                    guard let pattern = SplitPattern.recognise(regex) else {
                        throw TokenizerError("unsupported Split pre-tokenizer pattern \(regex)")
                    }
                    preTokenizer.append(.split(pattern))
                } else if let literal = step["pattern"]?["String"]?.string, literal.unicodeScalars.count == 1 {
                    preTokenizer.append(.splitScalar(literal.unicodeScalars.first!.value))
                } else {
                    throw TokenizerError("unsupported Split pre-tokenizer pattern")
                }
            case "Digits":
                preTokenizer.append(.split(.digits(individual: step["individual_digits"]?.bool ?? false)))
            case "ByteLevel":
                if step["add_prefix_space"]?.bool == true { throw TokenizerError("unsupported ByteLevel add_prefix_space") }
                if step["use_regex"]?.bool ?? true { preTokenizer.append(.split(.gpt2)) }
                byteLevelWords = true
            case "Metaspace":
                guard steps.count == 1, index == 0 else { throw TokenizerError("unsupported Metaspace inside a pre-tokenizer sequence") }
                let replacement = step["replacement"]?.string ?? " "
                guard replacement.unicodeScalars.count == 1 else { throw TokenizerError("unsupported Metaspace replacement") }
                let scheme: String
                if let explicit = step["prepend_scheme"]?.string {
                    scheme = ["first", "never", "always"].contains(explicit) ? explicit : "always"
                } else {
                    scheme = step["add_prefix_space"]?.bool ?? true ? "always" : "never"
                }
                preTokenizer.append(.metaspace(replacement: replacement.unicodeScalars.first!.value,
                                               prependAlways: scheme == "always", prependFirst: scheme == "first"))
            case let other:
                throw TokenizerError("unsupported pre-tokenizer \(other ?? "?")")
            }
        }
    }

    private static func decoderKind(_ config: JSONValue) throws -> DecoderKind {
        if config["type"]?.string == "ByteLevel" { return .byteLevel }
        guard config["type"]?.string == "Sequence", let steps = config["decoders"]?.array else {
            throw TokenizerError("unsupported decoder \(config["type"]?.string ?? "?")")
        }
        let types = steps.map { $0["type"]?.string ?? "" }
        guard types == ["Replace", "ByteFallback", "Fuse"] || types == ["Replace", "ByteFallback", "Fuse", "Strip"],
              let pattern = steps[0]["pattern"]?["String"]?.string, !pattern.isEmpty,
              let content = steps[0]["content"]?.string else {
            throw TokenizerError("unsupported decoder sequence \(types)")
        }
        var start = 0, stop = 0
        if types.count == 4 {
            guard steps[3]["content"]?.string == " ", let first = steps[3]["start"]?.int, let last = steps[3]["stop"]?.int else {
                throw TokenizerError("unsupported Strip decoder")
            }
            start = first
            stop = last
        }
        return .pieces(replace: (Array(pattern.utf8), Array(content.utf8)), stripStart: start, stripStop: stop)
    }

    private static func postProcessorItems(_ config: JSONValue) throws -> [String?]? {
        switch config["type"]?.string {
        case "ByteLevel": return nil
        case "TemplateProcessing":
            guard let single = config["single"]?.array else { throw TokenizerError("TemplateProcessing without `single`") }
            return try single.compactMap { item -> String?? in
                if let special = item["SpecialToken"]?["id"]?.string { return .some(special) }
                if item["Sequence"]?["id"]?.string == "A" { return .some(nil) }
                if item["Sequence"] != nil { return nil }
                throw TokenizerError("unsupported TemplateProcessing item")
            }
        case let other:
            throw TokenizerError("unsupported post-processor \(other ?? "?")")
        }
    }
}
