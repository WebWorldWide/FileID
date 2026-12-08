import Foundation
import MLX
import MLXLMCommon
import MLXVLM

/// mlx-swift-lm's Mistral3 processor decodes the rendered prompt and re-encodes the text on each side
/// of `[IMG]` with special tokens, so the prompt gains a second BOS at the start and a third after the
/// image. This keeps its image preprocessing and builds the prompt from the chat template's token IDs,
/// with the one `[IMG]` repeated once per image patch.
struct Mistral3PromptProcessor: UserInputProcessor {
    let base: Mistral3VLMProcessor
    let tokenizer: any Tokenizer
    let imageTokenID: Int

    static func register() async {
        await VLMProcessorTypeRegistry.shared.registerProcessorType("Mistral3Processor") { data, tokenizer in
            let configuration = try JSONDecoder.json5().decode(Mistral3VLMProcessorConfiguration.self, from: data)
            return Mistral3PromptProcessor(base: Mistral3VLMProcessor(configuration, tokenizer: tokenizer), tokenizer: tokenizer,
                                           imageTokenID: tokenizer.convertTokenToId(configuration.imageToken) ?? 10)
        }
    }

    func prepare(input: UserInput) async throws -> LMInput {
        let prepared = try await base.prepare(input: input)
        guard let image = prepared.image, case .chat(let chat) = input.prompt,
              chat.allSatisfy({ $0.images.allSatisfy { $0.label == nil } }) else { return prepared }
        let template = try tokenizer.applyChatTemplate(messages: Mistral3MessageGenerator().generate(from: input),
                                                       tools: input.tools, additionalContext: input.additionalContext)
        let patches = prepared.text.tokens.asArray(Int.self).count { $0 == imageTokenID }
        guard let tokens = Self.expanding(template, imageToken: imageTokenID, count: patches) else { return prepared }
        let array = MLXArray(tokens).expandedDimensions(axis: 0)
        return LMInput(text: .init(tokens: array, mask: ones(like: array)), image: image)
    }

    /// `template` with its single image token repeated `count` times; nil unless it holds exactly one.
    static func expanding(_ template: [Int], imageToken: Int, count: Int) -> [Int]? {
        guard count > 0, let index = template.firstIndex(of: imageToken), template.lastIndex(of: imageToken) == index else { return nil }
        var tokens = template
        tokens.replaceSubrange(index...index, with: repeatElement(imageToken, count: count))
        return tokens
    }
}
