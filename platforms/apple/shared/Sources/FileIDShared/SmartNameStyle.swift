import Foundation

/// Saved smart-name styles built only from stored catalog evidence. Lockstep
/// with Rust `util/smart_name_style.rs`; both run
/// `shared/test-corpus/naming/style-cases.json`. Text is compared per Unicode
/// scalar, never by Swift's canonical equivalence, so both engines produce
/// byte-identical names.
public enum SmartNameStyle {

    public typealias Key = [Unicode.Scalar]

    public struct Evidence: Sendable {
        public var originalStem: String
        public var chapter: String?
        public var storedName: String?
        public var description: String?
        public var tags: [String]
        public var personWords: Set<Key>
        public var people: [String]
        public var event: String?
        public var date: String?
        public init(originalStem: String, chapter: String? = nil, storedName: String? = nil, description: String? = nil, tags: [String] = [],
                    personWords: Set<Key> = [], people: [String] = [], event: String? = nil, date: String? = nil) {
            self.originalStem = originalStem; self.chapter = chapter; self.storedName = storedName; self.description = description
            self.tags = tags; self.personWords = personWords; self.people = people; self.event = event; self.date = date
        }
    }

    public struct Outcome: Sendable, Equatable {
        public let stem: String?
        public let reason: String
        public var source: String
        public var learned: [String]
        public init(stem: String?, reason: String, source: String, learned: [String] = []) {
            self.stem = stem; self.reason = reason; self.source = source; self.learned = learned
        }
    }

    public static let minLength = 4
    public static let maxLength = 120
    static let maxTags = 3

    static let stop: Set<String> = [
        "a", "an", "the", "of", "in", "on", "at", "to", "for", "with", "and", "or", "but", "from", "by",
        "into", "onto", "over", "under", "near", "while", "during", "after", "before", "about", "above",
        "below", "between", "through", "across", "around", "along", "against", "its", "his", "her",
        "their", "our", "my", "your", "this", "that", "these", "those", "it", "as", "some", "there",
        "here", "who", "which", "what", "whose", "is", "are", "was", "were", "be", "being", "been",
        "has", "have", "had", "does", "do", "did", "can", "will", "very", "also", "just", "photo",
        "photograph", "photos", "picture", "pictures", "image", "images", "video", "videos", "clip",
        "file", "files", "document", "documents", "untitled", "filename", "screenshot", "shows",
        "show", "showing", "shown", "depicts", "depicting", "depicted", "displays", "displaying",
        "displayed", "features", "featuring", "captured", "taken", "scene", "view", "close",
        "closeup", "up", "front", "background", "foreground", "side", "top", "bottom", "center",
        "middle", "person", "people", "someone", "something",
    ]
    static let reserved: Set<String> = Set(["con", "prn", "aux", "nul"] + (0...9).flatMap { ["com\($0)", "lpt\($0)"] })

    public static func key(_ text: String) -> Key { Array(text.unicodeScalars) }

    public static func lower(_ text: String) -> String {
        var view = String.UnicodeScalarView()
        for scalar in text.unicodeScalars { view.append(contentsOf: scalar.properties.lowercaseMapping.unicodeScalars) }
        return String(view)
    }

    public static func upper(_ text: String) -> String {
        var view = String.UnicodeScalarView()
        for scalar in text.unicodeScalars { view.append(contentsOf: scalar.properties.uppercaseMapping.unicodeScalars) }
        return String(view)
    }

    static func isNumeric(_ s: Unicode.Scalar) -> Bool {
        switch s.properties.generalCategory {
        case .decimalNumber, .letterNumber, .otherNumber: return true
        default: return false
        }
    }

    static func isMark(_ s: Unicode.Scalar) -> Bool {
        switch s.value {
        case 0x0300...0x036F, 0x1AB0...0x1AFF, 0x1DC0...0x1DFF, 0x20D0...0x20FF, 0xFE20...0xFE2F: return true
        default: return false
        }
    }

    static func isWordScalar(_ s: Unicode.Scalar) -> Bool { s.properties.isAlphabetic || isNumeric(s) || isMark(s) }

    static func split(_ text: String, where separator: (Unicode.Scalar) -> Bool) -> [[Unicode.Scalar]] {
        var parts: [[Unicode.Scalar]] = [[]]
        for scalar in text.unicodeScalars {
            if separator(scalar) { parts.append([]) } else { parts[parts.count - 1].append(scalar) }
        }
        return parts
    }

    static func trimmed(_ text: String) -> String {
        var scalars = Array(text.unicodeScalars)
        while let first = scalars.first, first.properties.isWhitespace { scalars.removeFirst() }
        while let last = scalars.last, last.properties.isWhitespace { scalars.removeLast() }
        return string(scalars)
    }

    static func string(_ scalars: [Unicode.Scalar]) -> String {
        var view = String.UnicodeScalarView()
        view.append(contentsOf: scalars)
        return String(view)
    }

    public static func rawWords(_ text: String) -> [String] {
        let apostrophe: Unicode.Scalar = "'"
        let lowered = lower(text).unicodeScalars.map { $0 == "\u{2019}" ? apostrophe : $0 }
        return split(string(lowered)) { !(isWordScalar($0) || $0 == apostrophe) }.compactMap { token -> String? in
            var token = token
            while token.first == apostrophe { token.removeFirst() }
            while token.last == apostrophe { token.removeLast() }
            if token.count >= 2, token[token.count - 2] == apostrophe, token[token.count - 1] == "s" { token.removeLast(2) }
            token.removeAll { $0 == apostrophe }
            return token.isEmpty ? nil : string(token)
        }
    }

    public static func words(_ text: String, personWords: Set<Key>) -> [String] {
        var seen = Set<Key>()
        return rawWords(text).filter { word in
            let scalars = key(word)
            let singleASCII = scalars.count == 1 && scalars[0].isASCII
            return !singleASCII && !stop.contains(word) && !scalars.allSatisfy(isNumeric)
                && !personWords.contains(scalars) && seen.insert(scalars).inserted
        }
    }

    public static func splitName(_ name: String) -> (stem: String, ext: String) {
        let scalars = Array(name.unicodeScalars)
        if let dot = scalars.lastIndex(of: "."), dot > 0, dot + 1 < scalars.count {
            return (string(Array(scalars[..<dot])), string(Array(scalars[(dot + 1)...])))
        }
        return (name, "")
    }

}
