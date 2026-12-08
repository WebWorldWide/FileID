import FileIDTokenizer
import Foundation
import MLXLMCommon

/// Loads the tokenizer from the model folder FileID already installed
/// (`tokenizer.json`, `tokenizer_config.json`, chat template); nothing is fetched.
struct ModelFolderTokenizerLoader: MLXLMCommon.TokenizerLoader {
    func load(from directory: URL) async throws -> any MLXLMCommon.Tokenizer {
        ModelFolderTokenizer(base: try ModelTokenizer(folder: directory))
    }
}

private struct ModelFolderTokenizer: MLXLMCommon.Tokenizer {
    let base: ModelTokenizer

    func encode(text: String, addSpecialTokens: Bool) -> [Int] {
        base.encode(text, addSpecialTokens: addSpecialTokens)
    }

    func decode(tokenIds: [Int], skipSpecialTokens: Bool) -> String {
        base.decode(tokenIds, skipSpecialTokens: skipSpecialTokens)
    }

    func convertTokenToId(_ token: String) -> Int? { base.id(for: token) }
    func convertIdToToken(_ id: Int) -> String? { base.token(for: id) }

    var bosToken: String? { base.bosToken }
    var eosToken: String? { base.eosToken }
    var unknownToken: String? { base.unknownToken }

    func applyChatTemplate(
        messages: [[String: any Sendable]],
        tools: [[String: any Sendable]]?,
        additionalContext: [String: any Sendable]?
    ) throws -> [Int] {
        do {
            return try base.applyChatTemplate(messages: messages, tools: tools, context: additionalContext)
        } catch ChatTemplateError.missing {
            throw MLXLMCommon.TokenizerError.missingChatTemplate
        }
    }
}
