import CryptoKit
import Foundation
import Testing
@testable import FileIDTokenizer

// Fixtures were recorded from swift-transformers 1.4.0 + swift-jinja 2.5.1 over every tokenizer and
// chat template in the MLX catalog, before FileID replaced them. Fixtures are read with JSONDecoder:
// JSONSerialization drops a leading U+FEFF from strings, and the corpus starts one with it.

private struct ChatGolden: Decodable {
    struct Render: Decodable {
        let template: String
        let style: String
        let repo: String
        let tokens: [String: String]
        let renders: [String: String?]
    }

    struct Message: Decodable {
        let role: String
        let content: Content
    }

    enum Content: Decodable {
        case text(String)
        case parts([[String: String]])

        init(from decoder: Decoder) throws {
            let container = try decoder.singleValueContainer()
            if let text = try? container.decode(String.self) { self = .text(text) } else { self = .parts(try container.decode([[String: String]].self)) }
        }
    }

    let date: String
    let messages: [String: [String: [Message]]]
    let renders: [Render]
}

private struct EncodeGolden: Decodable {
    struct Fixture: Decodable {
        let key: String
        let repo: String
        let special: [Special]
        let lookupIds: [Int?]
        let digests: [String: String]
    }

    enum Special: Decodable, Equatable {
        case none, text(String), id(Int)

        init(from decoder: Decoder) throws {
            let container = try decoder.singleValueContainer()
            if container.decodeNil() { self = .none } else if let id = try? container.decode(Int.self) { self = .id(id) } else { self = .text(try container.decode(String.self)) }
        }
    }

    struct ChatIDs: Decodable {
        let repo: String
        let template: String
        let style: String
        let ids: String
    }

    struct Model: Decodable {
        let repo: String
        let encode: String
        let template: String?
    }

    let corpus: [String]
    let lookups: [String]
    let encode: [Fixture]
    let chatIds: [ChatIDs]
    let models: [Model]
}

private func fixture<T: Decodable>(_ name: String, as type: T.Type) throws -> T {
    let url = try #require(Bundle.module.url(forResource: name, withExtension: "json", subdirectory: "Fixtures"))
    return try JSONDecoder().decode(type, from: Data(contentsOf: url))
}

private func messages(_ list: [ChatGolden.Message]) -> [[String: any Sendable]] {
    list.map { message in
        switch message.content {
        case .text(let text): ["role": message.role, "content": text]
        case .parts(let parts): ["role": message.role, "content": parts]
        }
    }
}

private func fixtureDate(_ day: String) -> Date {
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: "en_US_POSIX")
    formatter.dateFormat = "yyyy-MM-dd HH:mm"
    return formatter.date(from: day + " 12:00")!
}

private func digest(_ parts: [String]) -> String {
    SHA256.hash(data: Data(parts.joined(separator: "\u{1E}").utf8)).map { String(format: "%02x", $0) }.joined().prefix(32).description
}

private func idList(_ ids: [Int]) -> String { ids.map(String.init).joined(separator: ",") }

/// The pinned Mistral Small 3.x template (d99c…) is text-only, so swift-jinja printed image parts as a
/// Python list and the fixtures record that. FileID renders them the way Mistral's own template does,
/// which is exactly what the Devstral Small 2 template (4045…) renders for the same messages.
private let mistralSmall3Template = "d99c0a28fd4eebd7ba2cc0309651f6d7c5486024989bc42f6bb4cc558d553689"
private let devstralTemplate = "4045652eb06390165d37ca4bfb5c88c4b021b74c516a043557d70db9522659e0"

private func expectedRenders(_ render: ChatGolden.Render, in golden: ChatGolden) -> [String: String?] {
    guard render.template == mistralSmall3Template, render.style == "mistral3Parts",
          let devstral = golden.renders.first(where: { $0.template == devstralTemplate && $0.style == render.style }) else { return render.renders }
    return devstral.renders
}

@Suite struct ChatTemplateGoldenTests {
    @Test func everyCatalogTemplateRendersLikeSwiftJinja() throws {
        let golden = try fixture("chat-golden", as: ChatGolden.self)
        let now = fixtureDate(golden.date)
        var compared = 0
        for render in golden.renders {
            let template = ChatTemplate(sha256: render.template)
            guard case .known = template else {
                Issue.record("template \(render.template) is not in the catalog table")
                continue
            }
            let renders = expectedRenders(render, in: golden)
            for (shape, list) in try #require(golden.messages[render.style]) {
                guard let expected = renders[shape] else { continue }
                let context: [String: any Sendable]? = shape == "probe" ? nil : ["enable_thinking": false]
                do {
                    let rendered = try template.render(messages: messages(list), tools: nil, context: context, tokens: render.tokens, now: now)
                    #expect(rendered == expected, "\(render.repo) \(render.template.prefix(12)) \(shape)")
                } catch {
                    #expect(expected == nil, "\(render.repo) \(render.template.prefix(12)) \(shape) threw \(error)")
                }
                compared += 1
            }
        }
        #expect(compared == 257)
        // SmolVLM-Instruct's template (a00a…) differs from SmolVLM2's only in `.capitalize()` versus
        // `| capitalize`; mlx-swift-lm's Idefics3 never applies a chat template, so it has no golden.
        let idefics3 = "a00a4331268a4fe8999d0d56538f0dcb8978d0412a336d63569b3fca87beebc6"
        #expect(Set(golden.renders.map(\.template)) == Set(ChatFamily.catalog.keys).subtracting([idefics3]))
    }

    @Test func unknownTemplatesAndConversationsFailClearly() throws {
        let user: [[String: any Sendable]] = [["role": "user", "content": "hi"]]
        #expect(throws: ChatTemplateError.missing) { try ChatTemplate(nil).render(messages: user, tools: nil, context: nil, tokens: [:], now: Date()) }
        let unknown = ChatTemplate("{{ messages }}")
        #expect {
            _ = try unknown.render(messages: user, tools: nil, context: nil, tokens: [:], now: Date())
        } throws: { error in
            if case ChatTemplateError.unrecognised(let hash) = error { hash.count == 64 } else { false }
        }

        let qwen = ChatTemplate(sha256: "3636d0f0bd6bef02654cdffdc447b79cb2cef8ab02cc75267345946291a489e4")
        let cases: [([[String: any Sendable]], [[String: any Sendable]]?, [String: any Sendable]?)] = [
            (user + [["role": "assistant", "content": "x"]], nil, nil),
            (user, [["type": "function"]], nil),
            (user, nil, ["reasoning_effort": "high"]),
            ([["role": "user", "content": [["type": "video"]]]], nil, nil),
            ([["role": "user", "content": "hi", "name": "x"]], nil, nil),
        ]
        for (conversation, tools, context) in cases {
            #expect {
                _ = try qwen.render(messages: conversation, tools: tools, context: context, tokens: [:], now: Date())
            } throws: { error in
                if case ChatTemplateError.unsupported = error { true } else { false }
            }
        }
    }
}

@Suite struct TokenizerUnitTests {
    /// A byte-level BPE with merges for "ab" and "abc", one special and one plain added token.
    private func byteLevel(extraAdded: String = "") throws -> ModelTokenizer {
        var vocab: [String] = []
        for scalar in ByteLevel.scalars { vocab.append(String(Unicode.Scalar(scalar)!)) }
        vocab += ["ab", "abc", "Ġab"]
        let entries = vocab.enumerated().map { "\(jsonString($0.element)): \($0.offset)" }.joined(separator: ",")
        let tokenizer = """
        {"added_tokens": [{"id": 259, "content": "<|end|>", "special": true}, {"id": 260, "content": "<x>", "special": false}\(extraAdded)],
         "normalizer": null,
         "pre_tokenizer": {"type": "ByteLevel", "add_prefix_space": false, "use_regex": true},
         "decoder": {"type": "ByteLevel"},
         "post_processor": {"type": "TemplateProcessing", "single": [{"SpecialToken": {"id": "<|end|>"}}, {"Sequence": {"id": "A"}}]},
         "model": {"type": "BPE", "vocab": {\(entries), "<|end|>": 259, "<x>": 260}, "merges": [["a", "b"], "ab c", ["Ġ", "ab"]]}}
        """
        return try ModelTokenizer(tokenizerJSON: Data(tokenizer.utf8), configJSON: Data(#"{"eos_token": "<|end|>"}"#.utf8))
    }

    private func jsonString(_ value: String) -> String {
        String(decoding: try! JSONEncoder().encode(value), as: UTF8.self)
    }

    @Test func byteLevelRoundTrip() throws {
        let tokenizer = try byteLevel()
        let ids = tokenizer.encode("abc ab<|end|>é<x>", addSpecialTokens: false)
        #expect(ids == [257, 258, 259, 195, 169, 260])
        #expect(tokenizer.encode("ab", addSpecialTokens: true) == [259, 256])
        #expect(tokenizer.decode(ids) == "abc ab<|end|>é<x>")
        #expect(tokenizer.decode(ids, skipSpecialTokens: true) == "abc abé<x>")
        #expect(tokenizer.decode([195]) == "\u{FFFD}")
        #expect(tokenizer.eosTokenID == 259)
        #expect(tokenizer.id(for: "abc") == 257)
        #expect(tokenizer.id(for: "missing") == nil)
        #expect(tokenizer.token(for: 258) == "Ġab")
        #expect(tokenizer.token(for: 9999) == nil)
    }

    @Test func unsupportedComponentsFailToLoad() {
        let model = #""model": {"type": "Unigram", "vocab": [["a", 0.0]]}"#
        #expect(throws: TokenizerError.self) {
            try ModelTokenizer(tokenizerJSON: Data("{\(model)}".utf8), configJSON: Data("{}".utf8))
        }
        let pre = #"{"pre_tokenizer": {"type": "Whitespace"}, "model": {"type": "BPE", "vocab": {"a": 0}, "merges": []}}"#
        #expect(throws: TokenizerError.self) {
            try ModelTokenizer(tokenizerJSON: Data(pre.utf8), configJSON: Data("{}".utf8))
        }
    }
}

/// Runs against the catalog's real tokenizer files when they are on disk (`FILEID_TOKENIZER_MODELS`,
/// default `~/FileIDDev/models-dev/tokenizers`, laid out as `repos/<owner>__<name>/`).
@Suite struct TokenizerGoldenTests {
    static let models: URL? = {
        let path = ProcessInfo.processInfo.environment["FILEID_TOKENIZER_MODELS"]
            ?? FileManager.default.homeDirectoryForCurrentUser.appending(path: "FileIDDev/models-dev/tokenizers").path
        let url = URL(fileURLWithPath: path).appending(path: "repos")
        return FileManager.default.fileExists(atPath: url.path) ? url : nil
    }()

    private func folder(_ repo: String) -> URL { Self.models!.appending(path: repo.replacingOccurrences(of: "/", with: "__")) }

    @Test(.enabled(if: models != nil)) func encodeAndDecodeMatchSwiftTransformers() throws {
        let golden = try fixture("encode-golden", as: EncodeGolden.self)
        let fixed = [0, 1, 2, 3, 4, 5, 100, 1000, 10000, 32000, 49151, 100000, 131071, 151642, 151643, 151644, 151645, 151646,
                     248043, 248044, 248050, 262143, 262144, -1, 999_999]
        for entry in golden.encode {
            let tokenizer = try ModelTokenizer(folder: folder(entry.repo))
            let special: [EncodeGolden.Special] = [tokenizer.bosToken, tokenizer.eosToken, tokenizer.unknownToken].map { $0.map(EncodeGolden.Special.text) ?? .none }
                + [tokenizer.bosTokenID, tokenizer.eosTokenID, tokenizer.unknownTokenID].map { $0.map(EncodeGolden.Special.id) ?? .none }
            #expect(special == entry.special, "\(entry.repo) special tokens")

            let ids = golden.corpus.map { tokenizer.encode($0, addSpecialTokens: false) }
            let decoded = ids.map { tokenizer.decode($0) }
            var probe = Set(fixed)
            for list in ids.prefix(40) { probe.formUnion(list) }
            var mixes = ids.filter { $0.count >= 3 }.prefix(10).map { Array($0.dropFirst()) }
            let emoji = tokenizer.encode("😀👨‍👩‍👧", addSpecialTokens: false)
            mixes.append(emoji.reversed())
            mixes.append(emoji + [tokenizer.eosTokenID ?? 0] + emoji)

            let actual: [String: String] = [
                "ids": digest(ids.map(idList)),
                "decode": digest(decoded),
                "decodeSkip": digest(ids.map { tokenizer.decode($0, skipSpecialTokens: true) }),
                "withSpecial": digest(golden.corpus.prefix(5).map { idList(tokenizer.encode($0)) }),
                "probe": digest(probe.sorted().map { id in
                    (tokenizer.token(for: id) ?? "\u{2}") + "\u{1F}" + tokenizer.decode([id]) + "\u{1F}" + tokenizer.decode([id], skipSpecialTokens: true)
                }),
                "mix": digest(mixes.map { tokenizer.decode($0) + "\u{1F}" + tokenizer.decode($0, skipSpecialTokens: true) }),
            ]
            #expect(actual == entry.digests, "\(entry.repo) (\(entry.key))")
            #expect(golden.lookups.map { tokenizer.id(for: $0) } == entry.lookupIds, "\(entry.repo) lookups")
        }
    }

    @Test(.enabled(if: models != nil)) func chatTemplateIDsMatchSwiftTransformers() throws {
        let golden = try fixture("encode-golden", as: EncodeGolden.self)
        let chat = try fixture("chat-golden", as: ChatGolden.self)
        let now = fixtureDate(chat.date)
        for entry in golden.chatIds {
            let tokenizer = try ModelTokenizer(folder: folder(entry.repo))
            let shapes = try #require(chat.messages[entry.style])
            if entry.template == mistralSmall3Template, entry.style == "mistral3Parts" {
                let devstral = try #require(chat.renders.first { $0.template == devstralTemplate && $0.style == entry.style })
                for shape in shapes.keys.sorted() {
                    let ids = try tokenizer.applyChatTemplate(messages: messages(shapes[shape]!), context: shape == "probe" ? nil : ["enable_thinking": false], now: now)
                    let rendered = try #require(devstral.renders[shape] ?? nil)
                    #expect(ids == tokenizer.encode(rendered, addSpecialTokens: false), "\(entry.repo) \(shape)")
                }
                continue
            }
            let parts = shapes.keys.sorted().map { shape -> String in
                let context: [String: any Sendable]? = shape == "probe" ? nil : ["enable_thinking": false]
                guard let ids = try? tokenizer.applyChatTemplate(messages: messages(shapes[shape]!), context: context, now: now) else {
                    return shape + ":error"
                }
                return shape + ":" + idList(ids)
            }
            #expect(digest(parts) == entry.ids, "\(entry.repo) \(entry.template.prefix(12)) \(entry.style)")
        }
    }

    @Test(.enabled(if: models != nil)) func everyCatalogModelLoads() throws {
        let golden = try fixture("encode-golden", as: EncodeGolden.self)
        var seen = Set<String>()
        for model in golden.models where seen.insert(model.encode + (model.template ?? "")).inserted {
            let tokenizer = try ModelTokenizer(folder: folder(model.repo))
            if model.template != nil {
                if case .known = tokenizer.chat {} else { Issue.record("\(model.repo): chat template not recognised") }
            }
        }
    }
}

@Suite struct MistralImagePromptTests {
    @Test(.enabled(if: TokenizerGoldenTests.models != nil)) func mistralSmall3ImagePromptUsesMistralLayout() throws {
        let folder = TokenizerGoldenTests.models!.appending(path: "mlx-community__Mistral-Small-3.2-24B-Instruct-2506-4bit")
        let tokenizer = try ModelTokenizer(folder: folder)
        let system = "Describe files for an organizer."
        let prompt = "Describe this image and propose a filename."
        let messages: [[String: any Sendable]] = [
            ["role": "system", "content": [["type": "text", "text": system]]],
            ["role": "user", "content": [["type": "image"], ["type": "text", "text": prompt]]],
        ]
        let ids = try tokenizer.applyChatTemplate(messages: messages, context: ["enable_thinking": false])
        let bos = try #require(tokenizer.bosTokenID)
        let (systemOpen, systemClose, inst, instClose, image) = (17, 18, 3, 4, 10)
        #expect([tokenizer.id(for: "[SYSTEM_PROMPT]"), tokenizer.id(for: "[/SYSTEM_PROMPT]"), tokenizer.id(for: "[INST]"),
                 tokenizer.id(for: "[/INST]"), tokenizer.id(for: "[IMG]")] == [systemOpen, systemClose, inst, instClose, image])
        let expected = [bos, systemOpen] + tokenizer.encode(system, addSpecialTokens: false) + [systemClose, inst, image]
            + tokenizer.encode(prompt, addSpecialTokens: false) + [instClose]
        #expect(ids == expected)
        #expect(ids.filter { $0 == bos }.count == 1)

        let imageInSystem: [[String: any Sendable]] = [["role": "system", "content": [["type": "image"]]]]
        #expect(throws: ChatTemplateError.self) { try tokenizer.applyChatTemplate(messages: imageInSystem) }
    }
}
