import CoreImage
import Foundation
import MLX
import MLXLMCommon
import MLXVLM
import Testing
@testable import FileIDVLMCore

private let mistralTokenizerFolder: URL? = {
    let root = ProcessInfo.processInfo.environment["FILEID_TOKENIZER_MODELS"]
        ?? FileManager.default.homeDirectoryForCurrentUser.appending(path: "FileIDDev/models-dev/tokenizers").path
    let folder = URL(fileURLWithPath: root).appending(path: "repos/mlx-community__Mistral-Small-3.2-24B-Instruct-2506-4bit")
    return FileManager.default.fileExists(atPath: folder.appending(path: "tokenizer.json").path) ? folder : nil
}()

private func metallibBesideTests() -> Bool {
    var info = Dl_info()
    guard dladdr(#dsohandle, &info) != 0, let name = info.dli_fname else { return false }
    let folder = URL(fileURLWithPath: String(cString: name)).deletingLastPathComponent()
    return FileManager.default.fileExists(atPath: folder.appendingPathComponent("mlx.metallib").path)
}

@Suite("Mistral3 image prompts")
struct Mistral3PromptProcessorTests {
    @Test func expandsTheSingleImageToken() {
        #expect(Mistral3PromptProcessor.expanding([1, 3, 10, 5, 4], imageToken: 10, count: 3) == [1, 3, 10, 10, 10, 5, 4])
        #expect(Mistral3PromptProcessor.expanding([1, 3, 5, 4], imageToken: 10, count: 3) == nil)
        #expect(Mistral3PromptProcessor.expanding([1, 10, 10, 4], imageToken: 10, count: 3) == nil)
        #expect(Mistral3PromptProcessor.expanding([1, 10, 4], imageToken: 10, count: 0) == nil)
    }

    /// Pixtral's processor settings as Mistral ships them for Mistral Small 3.x and Devstral Small 2.
    static let configuration = #"""
    {"image_processor": {"image_mean": [0.48145466, 0.4578275, 0.40821073], "image_std": [0.26862954, 0.26130258, 0.27577711],
     "patch_size": 14, "size": {"longest_edge": 1540}, "do_normalize": true, "do_rescale": true, "do_resize": true,
     "rescale_factor": 0.00392156862745098},
     "image_token": "[IMG]", "image_break_token": "[IMG_BREAK]", "image_end_token": "[IMG_END]",
     "patch_size": 14, "spatial_merge_size": 2, "processor_class": "Mistral3Processor"}
    """#

    @Test(.enabled(if: mistralTokenizerFolder != nil && metallibBesideTests()))
    func imagePromptHasOneBOSAndTheImageInsideTheInstruction() async throws {
        let tokenizer = try await ModelFolderTokenizerLoader().load(from: mistralTokenizerFolder!)
        let configuration = try JSONDecoder.json5().decode(Mistral3VLMProcessorConfiguration.self, from: Data(Self.configuration.utf8))
        let processor = Mistral3PromptProcessor(base: Mistral3VLMProcessor(configuration, tokenizer: tokenizer), tokenizer: tokenizer, imageTokenID: 10)

        let system = "Describe files for an organizer."
        let prompt = "Describe this image and propose a filename."
        let image = CIImage(color: CIColor(red: 1, green: 0, blue: 0)).cropped(to: CGRect(x: 0, y: 0, width: 56, height: 84))
        let input = UserInput(chat: [.system(system), .user(prompt, images: [.ciImage(image)], videos: [])],
                              additionalContext: ["enable_thinking": false])
        let prepared = try await processor.prepare(input: input)
        let tokens = prepared.text.tokens.asArray(Int.self)

        let patches = (84 / 14 / 2) * (56 / 14 / 2)
        let systemIDs: [Int] = tokenizer.encode(text: system, addSpecialTokens: false)
        let promptIDs: [Int] = tokenizer.encode(text: prompt, addSpecialTokens: false)
        let head: [Int] = [1, 17] + systemIDs + [18, 3]
        let expected: [Int] = head + Array(repeating: 10, count: patches) + promptIDs + [4]
        #expect(tokens == expected)
        #expect(prepared.text.mask?.shape == prepared.text.tokens.shape)

        let upstream = try await processor.base.prepare(input: input)
        let pixels = try #require(prepared.image?.pixels)
        let upstreamPixels = try #require(upstream.image?.pixels)
        #expect(pixels.shape == upstreamPixels.shape)
        #expect(all(pixels .== upstreamPixels).item(Bool.self))
        #expect(prepared.image?.frames?.map { [$0.t, $0.h, $0.w] } == upstream.image?.frames?.map { [$0.t, $0.h, $0.w] })

        let textOnly = try await processor.prepare(input: UserInput(chat: [.system(system), .user(prompt, images: [], videos: [])],
                                                                    additionalContext: ["enable_thinking": false]))
        let textOnlyExpected: [Int] = head + promptIDs + [4]
        #expect(textOnly.text.tokens.asArray(Int.self) == textOnlyExpected)
    }
}
