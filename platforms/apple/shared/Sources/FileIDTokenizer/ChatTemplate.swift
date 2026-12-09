import CryptoKit
import Foundation

public enum ChatTemplateError: Error, CustomStringConvertible, Equatable {
    /// The model folder has no chat template.
    case missing
    /// The template is not one FileID's catalog ships; FileID renders known templates in Swift.
    case unrecognised(sha256: String)
    /// The conversation uses something the recognised template's Swift renderer does not cover.
    case unsupported(String)
    /// The template itself rejects the conversation, with its own message.
    case rejected(String)

    public var description: String {
        switch self {
        case .missing: "the model has no chat template"
        case .unrecognised(let hash): "unrecognised chat template (sha256 \(hash)); FileID supports only its catalog's templates"
        case .unsupported(let reason): "chat template: \(reason)"
        case .rejected(let message): "chat template rejected the conversation: \(message)"
        }
    }
}

enum ChatTemplate: Sendable {
    case missing
    case unrecognised(String)
    case known(ChatFamily)

    init(_ template: String?) {
        guard let template else {
            self = .missing
            return
        }
        self.init(sha256: SHA256.hash(data: Data(template.utf8)).map { String(format: "%02x", $0) }.joined())
    }

    init(sha256 hash: String) {
        if let family = ChatFamily.catalog[hash] { self = .known(family) } else { self = .unrecognised(hash) }
    }
}

enum Thinking: Sendable {
    /// The template ignores `enable_thinking`.
    case none
    /// Qwen3: an empty think block when `enable_thinking` is false.
    case emptyWhenDisabled
    /// Qwen3 thinking models always open a think block.
    case open
    /// Qwen3.5: FileID always disables thinking; other settings are not covered.
    case disabledOnly
}

enum ChatFamily: Sendable {
    case chatML(defaultSystem: String?, thinking: Thinking, vision: Bool, trim: Bool)
    case gemma3
    case gemma4(thoughtChannel: Bool)
    case smolVLM
    case olmo2(bos: Bool)
    case mistralV7
    case mistralWriter
    case mistralV3
    case devstral
    case mistralSmall4
    case granite3
    case granite4(defaultSystem: String?)
    case deepSeekR1

    static let qwenSystem = "You are Qwen, created by Alibaba Cloud. You are a helpful assistant."
    static let helpfulSystem = "You are a helpful assistant."

    /// Every chat template in the MLX catalog, by the SHA-256 of its text.
    static let catalog: [String: ChatFamily] = [
        "cd8e9439f0570856fd70470bf8889ebd8b5d1107207f67a5efb46e342330527f": .chatML(defaultSystem: qwenSystem, thinking: .none, vision: false, trim: false),
        "d5495a1e5db0611132a97e46a65dbb64a642a499421228b9c8b93229097fa9a4": .chatML(defaultSystem: qwenSystem, thinking: .none, vision: false, trim: false),
        "44d5f08f3f72b837eaad09f13a54c1f9f4eb58d75240334548b7fd52a5437fa5": .chatML(defaultSystem: helpfulSystem, thinking: .none, vision: false, trim: false),
        "89d726e7795b101935db5c909c75a7d403a47deedad53a64947e9b079ba94def": .chatML(defaultSystem: helpfulSystem, thinking: .none, vision: false, trim: false),
        "153280e3ff55d19da1398bdb3914ee2a51b80429bfaedde11d7d216c39db80f3": .chatML(defaultSystem: nil, thinking: .none, vision: false, trim: false),
        "872be49dbb638044ad01b60388f48d469ff2980e5f0dccdc22ec907db54d0788": .chatML(
            defaultSystem: "You are a helpful AI assistant named SmolLM, trained by Hugging Face", thinking: .none, vision: false, trim: false),
        "87a2728cb8dc9fe424d624542f6060ec05a1d285ebbec578bb078900e33396b5": .chatML(defaultSystem: nil, thinking: .emptyWhenDisabled, vision: false, trim: false),
        "5595e8741bb5500f9d395e05a0aefe6ca1e8d54c5dd8b98bcf7760d895fdc6e6": .chatML(defaultSystem: nil, thinking: .emptyWhenDisabled, vision: false, trim: false),
        "a55ee1b1660128b7098723e0abcd92caa0788061051c62d51cbe87d9cf1974d8": .chatML(defaultSystem: nil, thinking: .emptyWhenDisabled, vision: false, trim: false),
        "8428c815ac94d82064e35ff1e841dcbe260e7e53a8d0bd3b94afa2eefa9bccab": .chatML(defaultSystem: nil, thinking: .emptyWhenDisabled, vision: false, trim: false),
        "40c21f34cf67d8c760ef72f8ad3ae5afad514299d4b06e91dd9a8d705af7b541": .chatML(defaultSystem: nil, thinking: .none, vision: false, trim: false),
        "64f85b198065d0fba2a81f37e10ed68161ce2c19a754c7100e67e0ca2ee9c326": .chatML(defaultSystem: nil, thinking: .none, vision: false, trim: false),
        "672e747c77e990320152343b0a4951222e40de5645297905d89afba05586d827": .chatML(defaultSystem: nil, thinking: .none, vision: false, trim: false),
        "5a38bfa05833266240066aedc497decc9b00cc0d3e3b8cceea98cf530196ab06": .chatML(defaultSystem: nil, thinking: .none, vision: false, trim: false),
        "3802169b2a02b81e6adb7ab4f64f91ff02db753c8c3a64a01c35192d3a61d8d7": .chatML(defaultSystem: nil, thinking: .open, vision: false, trim: false),
        "a0bc6f6fc7a29a80017a433e8f03a1cc1236e838a944a2d034295a60c4f2fddb": .chatML(defaultSystem: helpfulSystem, thinking: .none, vision: true, trim: false),
        "3636d0f0bd6bef02654cdffdc447b79cb2cef8ab02cc75267345946291a489e4": .chatML(defaultSystem: nil, thinking: .none, vision: true, trim: false),
        "273d8e0e683b885071fb17e08d71e5f2a5ddfb5309756181681de4f5a1822d80": .chatML(defaultSystem: nil, thinking: .disabledOnly, vision: true, trim: true),
        "a4aee8afcf2e0711942cf848899be66016f8d14a889ff9ede07bca099c28f715": .chatML(defaultSystem: nil, thinking: .disabledOnly, vision: true, trim: true),
        "e84f32a23fdda27689f868aa4a1a5621f41133e51a48d7f3efcbea2839574259": .chatML(defaultSystem: nil, thinking: .disabledOnly, vision: true, trim: true),
        "c3cf9e34abf4f9e36c2d72165aa9c132d3e2a725b6c2586aaa3a8af9d7a81041": .chatML(defaultSystem: nil, thinking: .disabledOnly, vision: true, trim: true),
        "24f80538d671112a7a2505f931f7219f4af3d8d143cb587c8135e29b6f3d5cfd": .chatML(defaultSystem: nil, thinking: .disabledOnly, vision: true, trim: true),
        "7de1c58e208eda46e9c7f86397df37ec49883aeece39fb961e0a6b24088dd3c4": .gemma3,
        "36e3a42e5cf14cd0020e72d92e1fdd9970f59b82170e421f0cbe1bb42bead3f0": .gemma4(thoughtChannel: true),
        "ae53464bf3be25802b3a5b37def7fd89667067d7577049b3b2d74c4d8de4c6d4": .gemma4(thoughtChannel: true),
        "94899c0f917d93f6fe81c95744d1e8ddab2d21d39228d2e4aec1fb2a25bff413": .gemma4(thoughtChannel: true),
        "0a2c8073c878ab1da004bee933a998606537bbb62016310352c7285c3f01c5b5": .gemma4(thoughtChannel: false),
        "33204f1acb5bd0002713e16a593847f24ceeafe711ed88bda2a352dc996a3373": .gemma4(thoughtChannel: false),
        "830005085ddd94cec605b6e21b885b28ffad6e3f82ee6a212c523533e8f04f01": .smolVLM,
        "a00a4331268a4fe8999d0d56538f0dcb8978d0412a336d63569b3fca87beebc6": .smolVLM,
        "fe689ffbd6a4e2d0532d7480696b065b10e0e1eff3f9b9fc4bea415761e4bf4a": .olmo2(bos: true),
        "ac7498a36a719da630e99d48e6ebc4409de85a77556c2b6159eeb735bcbd11df": .olmo2(bos: false),
        "d99c0a28fd4eebd7ba2cc0309651f6d7c5486024989bc42f6bb4cc558d553689": .mistralV7,
        "3934d199bfe5b6fab5cba1b5f8ee475e8d5738ac315f21cb09545b4e665cc005": .mistralWriter,
        "e16746b40344d6c5b5265988e0328a0bf7277be86f1c335156eae07e29c82826": .mistralV3,
        "4045652eb06390165d37ca4bfb5c88c4b021b74c516a043557d70db9522659e0": .devstral,
        "de56319deee1deb2b88cf576cf20bdc57a8789723f7ff75f9c54acd740d15ecb": .mistralSmall4,
        "8a58e18acd9ca00a43a285fe6ba3760efbda06b5ab7fb57875bfacd72957ed5e": .granite3,
        "fed2756d2d24e127b951dcf139d0b03ab7db8ef23a456128ebc9c2db4901d476": .granite4(defaultSystem: nil),
        "9524df67b77a7b25a2dfee898f75b316a157eb9d855b51e32aeac79d7c8a83ce": .granite4(
            defaultSystem: "You are a helpful assistant. Please ensure responses are professional, accurate, and safe."),
        "56a1447ad31926fdc21fb07e56e5642bd9c850c4f52d8c8af7bbe5f079a84f5f": .deepSeekR1,
    ]
}

/// A message's content: a plain string, or the typed parts mlx-swift-lm's message generators build.
enum ChatContent {
    case text(String)
    case parts([ChatPart])
}

enum ChatPart {
    case text(String)
    case image

    var type: String {
        switch self {
        case .text: "text"
        case .image: "image"
        }
    }
}

/// The conversations FileID sends: an optional system message, then at most one user message.
struct ChatTurns {
    var system: ChatContent?
    var user: ChatContent?
    var thinking: Bool?

    init(messages: [[String: any Sendable]], tools: [[String: any Sendable]]?, context: [String: any Sendable]?) throws {
        if let tools, !tools.isEmpty { throw ChatTemplateError.unsupported("tools are not supported") }
        for (key, value) in context ?? [:] {
            guard key == "enable_thinking", let flag = value as? Bool else {
                throw ChatTemplateError.unsupported("template context key \(key) is not supported")
            }
            thinking = flag
        }
        let roles = messages.map { $0["role"] as? String ?? "?" }
        guard roles == ["system"] || roles == ["user"] || roles == ["system", "user"] else {
            throw ChatTemplateError.unsupported("only an optional system message followed by one user message is supported, not \(roles)")
        }
        for message in messages {
            if let extra = message.keys.first(where: { $0 != "role" && $0 != "content" }) {
                throw ChatTemplateError.unsupported("message field \(extra) is not supported")
            }
            let content = try Self.content(message["content"])
            if message["role"] as? String == "system" { system = content } else { user = content }
        }
    }

    private static func content(_ value: (any Sendable)?) throws -> ChatContent {
        if let string = value as? String { return .text(string) }
        let items: [[String: any Sendable]]
        if let typed = value as? [[String: String]] {
            items = typed.map { $0.mapValues { $0 as any Sendable } }
        } else if let typed = value as? [[String: any Sendable]] {
            items = typed
        } else if let list = value as? [any Sendable] {
            items = try list.map { item in
                guard let dictionary = item as? [String: any Sendable] else { throw ChatTemplateError.unsupported("message content items must be objects") }
                return dictionary
            }
        } else {
            throw ChatTemplateError.unsupported("message content must be a string or a list of parts")
        }
        return .parts(try items.map { item in
            switch item["type"] as? String {
            case "text":
                guard let text = item["text"] as? String, item.count == 2 else { throw ChatTemplateError.unsupported("malformed text part") }
                return .text(text)
            case "image":
                guard item.count == 1 else { throw ChatTemplateError.unsupported("image parts with extra fields are not supported") }
                return .image
            case let other:
                throw ChatTemplateError.unsupported("content part type \(other ?? "?") is not supported")
            }
        })
    }
}

extension ModelTokenizer {
    /// Renders `messages` with the model's chat template and encodes the result without added special tokens.
    public func applyChatTemplate(messages: [[String: any Sendable]], tools: [[String: any Sendable]]? = nil,
                                  context: [String: any Sendable]? = nil, now: Date = Date()) throws -> [Int] {
        encode(try renderChatTemplate(messages: messages, tools: tools, context: context, now: now), addSpecialTokens: false)
    }

    public func renderChatTemplate(messages: [[String: any Sendable]], tools: [[String: any Sendable]]? = nil,
                                   context: [String: any Sendable]? = nil, now: Date = Date()) throws -> String {
        try chat.render(messages: messages, tools: tools, context: context, tokens: templateTokens, now: now)
    }
}

extension ChatTemplate {
    /// `tokens` are the special-token strings from `tokenizer_config.json` the templates read (`bos_token`, ...).
    func render(messages: [[String: any Sendable]], tools: [[String: any Sendable]]?, context: [String: any Sendable]?,
                tokens: [String: String], now: Date) throws -> String {
        switch self {
        case .missing: throw ChatTemplateError.missing
        case .unrecognised(let hash): throw ChatTemplateError.unrecognised(sha256: hash)
        case .known(let family):
            let turns = try ChatTurns(messages: messages, tools: tools, context: context)
            return try ChatRenderer(family: family, turns: turns, tokens: tokens, now: now).render()
        }
    }
}

private struct ChatRenderer {
    let family: ChatFamily
    let turns: ChatTurns
    let tokens: [String: String]
    let now: Date

    var bos: String { tokens["bos_token"] ?? "" }

    func render() throws -> String {
        switch family {
        case let .chatML(defaultSystem, thinking, vision, trim): return try chatML(defaultSystem, thinking, vision, trim)
        case .gemma3: return try gemma3()
        case .gemma4(let channel): return try gemma4(channel)
        case .smolVLM: return try smolVLM()
        case .olmo2(let withBOS):
            var out = withBOS ? bos : ""
            if let system = turns.system { out += "<|system|>\n" + (try plain(system)) + "\n" }
            if let user = turns.user { out += "<|user|>\n" + (try plain(user)) + "\n" }
            return out + "<|assistant|>\n"
        case .mistralV7:
            var out = bos
            if let system = turns.system { out += "[SYSTEM_PROMPT]" + (try mistralBlocks(system, images: false)) + "[/SYSTEM_PROMPT]" }
            if let user = turns.user { out += "[INST]" + (try mistralBlocks(user, images: true)) + "[/INST]" }
            return out
        case .mistralWriter:
            let system = try turns.system.map(plain) ?? ChatDefaults.mistralSmall3Writer.replacingOccurrences(of: "{DATE}", with: strftime("yyyy-MM-dd"))
            var out = bos + "[SYSTEM_PROMPT]" + system + "[/SYSTEM_PROMPT]"
            if let user = turns.user { out += "[INST]" + (try plain(user)) + "[/INST]" }
            return out
        case .mistralV3:
            guard let user = turns.user else { return bos }
            let prefix = try turns.system.map { try plain($0) + "\n\n" } ?? ""
            return bos + "[INST] " + prefix + (try plain(user)) + "[/INST]"
        case .devstral: return try devstral()
        case .mistralSmall4:
            var out = bos + "[SYSTEM_PROMPT]" + (try turns.system.map(plain) ?? ChatDefaults.mistralSmall4) + "[/SYSTEM_PROMPT]"
            if let user = turns.user {
                out += #"[MODEL_SETTINGS]{"reasoning_effort": "none"}[/MODEL_SETTINGS]"# + "[INST]" + (try plain(user)) + "[/INST]"
            }
            return out
        case .granite3:
            let system = try turns.system.map(plain)
                ?? " Knowledge Cutoff Date: April 2024.\n Today's Date: \(strftime("MMMM dd, yyyy")). You are Granite, developed by IBM. You are a helpful AI assistant."
            var out = "<|start_of_role|>system<|end_of_role|>" + system + "<|end_of_text|>\n"
            if let user = turns.user {
                out += "<|start_of_role|>user<|end_of_role|>" + (try plain(user)) + "<|end_of_text|>\n<|start_of_role|>assistant<|end_of_role|>"
            }
            return out
        case .granite4(let defaultSystem):
            var out = ""
            if let system = try turns.system.map(plain) ?? defaultSystem {
                out += "<|start_of_role|>system<|end_of_role|>" + system + "<|end_of_text|>\n"
            }
            if let user = turns.user { out += "<|start_of_role|>user<|end_of_role|>" + (try plain(user)) + "<|end_of_text|>\n" }
            return out + "<|start_of_role|>assistant<|end_of_role|>"
        case .deepSeekR1:
            var out = bos + (try turns.system.map(plain) ?? "")
            if let user = turns.user { out += "<｜User｜>" + (try plain(user)) }
            return out + "<｜Assistant｜><think>\n"
        }
    }

    private func plain(_ content: ChatContent) throws -> String {
        guard case .text(let text) = content else { throw ChatTemplateError.unsupported("this template takes text-only messages") }
        return text
    }

    private func trimmed(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func strftime(_ format: String) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = format
        return formatter.string(from: now)
    }

    private func requireThinkingOff(_ allowAbsent: Bool) throws {
        if turns.thinking == true || (!allowAbsent && turns.thinking == nil) {
            throw ChatTemplateError.unsupported("only enable_thinking = false is supported for this template")
        }
    }

    private func chatML(_ defaultSystem: String?, _ thinking: Thinking, _ vision: Bool, _ trim: Bool) throws -> String {
        func body(_ content: ChatContent, system: Bool) throws -> String {
            var text: String
            switch content {
            case .text(let string): text = string
            case .parts(let parts):
                guard vision else { throw ChatTemplateError.unsupported("this template takes text-only messages") }
                text = ""
                for part in parts {
                    switch part {
                    case .text(let string): text += string
                    case .image:
                        guard !system else { throw ChatTemplateError.unsupported("images in the system message are not supported") }
                        text += "<|vision_start|><|image_pad|><|vision_end|>"
                    }
                }
            }
            return trim ? trimmed(text) : text
        }
        if thinking == .disabledOnly {
            guard turns.user != nil else { throw ChatTemplateError.rejected("No user query found in messages.") }
            try requireThinkingOff(false)
        }
        if thinking == .emptyWhenDisabled { try requireThinkingOff(true) }
        var out = ""
        if let system = turns.system {
            out += "<|im_start|>system\n" + (try body(system, system: true)) + "<|im_end|>\n"
        } else if let defaultSystem {
            out += "<|im_start|>system\n" + defaultSystem + "<|im_end|>\n"
        }
        if let user = turns.user { out += "<|im_start|>user\n" + (try body(user, system: false)) + "<|im_end|>\n" }
        out += "<|im_start|>assistant\n"
        switch thinking {
        case .none: break
        case .emptyWhenDisabled: if turns.thinking == false { out += "<think>\n\n</think>\n\n" }
        case .open: out += "<think>\n"
        case .disabledOnly: out += "<think>\n\n</think>\n\n"
        }
        return out
    }

    private func gemma3() throws -> String {
        var prefix = ""
        if let system = turns.system {
            switch system {
            case .text(let text): prefix = text + "\n\n"
            case .parts(let parts):
                guard case .text(let text)? = parts.first else { throw ChatTemplateError.unsupported("the system message must start with text") }
                prefix = text + "\n\n"
            }
        }
        var out = bos
        if let user = turns.user {
            out += "<start_of_turn>user\n" + prefix
            switch user {
            case .text(let text): out += trimmed(text)
            case .parts(let parts):
                for part in parts {
                    switch part {
                    case .text(let text): out += trimmed(text)
                    case .image: out += "<start_of_image>"
                    }
                }
            }
            out += "<end_of_turn>\n"
        }
        return out + "<start_of_turn>model\n"
    }

    private func gemma4(_ channel: Bool) throws -> String {
        try requireThinkingOff(true)
        var out = bos
        if let system = turns.system {
            guard case .text(let text) = system else { throw ChatTemplateError.unsupported("the system message must be a string") }
            out += "<|turn>system\n" + trimmed(text) + "<turn|>\n"
        }
        if let user = turns.user {
            out += "<|turn>user\n"
            switch user {
            case .text(let text): out += trimmed(text)
            case .parts(let parts):
                for part in parts {
                    switch part {
                    case .text(let text): out += trimmed(text)
                    case .image: out += "<|image|>"
                    }
                }
            }
            out += "<turn|>\n"
        }
        out += "<|turn>model\n"
        if channel { out += "<|channel>thought\n<channel|>" }
        return out
    }

    private func smolVLM() throws -> String {
        func turn(_ role: String, _ content: ChatContent) throws -> String {
            guard case .parts(let parts) = content, let first = parts.first else {
                throw ChatTemplateError.unsupported("this template takes a list of parts in every message")
            }
            var out = role + (first.type == "image" ? ":" : ": ")
            for part in parts {
                switch part {
                case .text(let text): out += text
                case .image: out += "<image>"
                }
            }
            return out + "<end_of_utterance>\n"
        }
        var out = "<|im_start|>"
        if let system = turns.system { out += try turn("System", system) }
        if let user = turns.user { out += try turn("User", user) }
        return out + "Assistant:"
    }

    private func devstral() throws -> String {
        var out = bos
        if let system = turns.system {
            out += "[SYSTEM_PROMPT]"
            switch system {
            case .text(let text): out += text
            case .parts(let parts):
                for part in parts {
                    guard case .text(let text) = part else {
                        throw ChatTemplateError.rejected("Only text chunks are supported in system message contents.")
                    }
                    out += text
                }
            }
            out += "[/SYSTEM_PROMPT]"
        }
        if let user = turns.user {
            switch user {
            case .text(let text): out += "[INST]" + text + "[/INST]"
            case .parts(var parts):
                guard !parts.isEmpty else { throw ChatTemplateError.rejected("User message must have a string or a list of chunks in content") }
                if parts.count == 2, parts[0].type > parts[1].type { parts.swapAt(0, 1) }
                out += "[INST]"
                for part in parts {
                    switch part {
                    case .text(let text): out += text
                    case .image: out += "[IMG]"
                    }
                }
                out += "[/INST]"
            }
        }
        return out
    }

    /// The pinned Mistral Small 3.x template is text-only: swift-jinja printed a list of parts as its
    /// Python-style description, so the processor found no `[IMG]`. Parts follow Mistral's own template
    /// instead: text as written, each image as `[IMG]`, in message order.
    private func mistralBlocks(_ content: ChatContent, images: Bool) throws -> String {
        guard case .parts(let parts) = content else { return try plain(content) }
        return try parts.map { part in
            switch part {
            case .text(let text): return text
            case .image:
                guard images else { throw ChatTemplateError.unsupported("images in the system message are not supported") }
                return "[IMG]"
            }
        }.joined()
    }
}
