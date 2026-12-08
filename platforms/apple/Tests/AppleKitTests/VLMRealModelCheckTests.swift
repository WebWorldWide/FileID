import CoreImage
import FileIDModelInfo
import Foundation
import MLXLMCommon
import Testing
@testable import FileIDVLMCore

/// Deep Analyze describe on real photos with an installed model, for comparing builds.
/// Runs only when `FILEID_VLM_CHECK_OUT` names a JSON-lines output file; also needs
/// `FILEID_VLM_CHECK_KIND` (an `AIModelKind` raw value), `FILEID_VLM_CHECK_PHOTOS`
/// (a file with one photo path per line) and `FILEID_HF_CACHE_ROOT` holding the model.
@Suite("Real-model Deep Analyze check", .serialized)
struct VLMRealModelCheckTests {
    static let environment = ProcessInfo.processInfo.environment

    struct Record: Encodable {
        let path: String
        let promptTokens: [Int]
        let prompt: String
        let streamed: String
        let description: String
        let proposedName: String?
        let tags: [String]
    }

    @Test(.enabled(if: environment["FILEID_VLM_CHECK_OUT"] != nil))
    func describePhotos() async throws {
        let env = Self.environment
        let outputPath = try #require(env["FILEID_VLM_CHECK_OUT"])
        let output = URL(fileURLWithPath: outputPath)
        let kindName = try #require(env["FILEID_VLM_CHECK_KIND"])
        let kind = try #require(AIModelKind(rawValue: kindName))
        let listPath = try #require(env["FILEID_VLM_CHECK_PHOTOS"])
        let list = try String(contentsOfFile: listPath, encoding: .utf8)
        let photos = list.split(separator: "\n").map { URL(fileURLWithPath: String($0)) }
        #expect(env["FILEID_HF_CACHE_ROOT"] != nil)

        VLMCoreHost.install(fetchRepo: { repo, root, _ in
            let config = root.appendingPathComponent("models/\(repo)/config.json")
            guard FileManager.default.fileExists(atPath: config.path) else { throw CocoaError(.fileNoSuchFile) }
        })
        let deep = DeepAnalyze.shared
        try await deep.ensureLoaded(kind: kind)
        let loaded = await deep.loadedContainer
        let container = try #require(loaded)

        FileManager.default.createFile(atPath: output.path, contents: nil)
        let handle = try FileHandle(forWritingTo: output)
        defer { try? handle.close() }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]

        let format = DeepAnalyze.replyFormat(model: kind)
        let mergedTags = DeepAnalyze.mergedTagsEnabled()
        for photo in photos {
            let ext = photo.pathExtension
            let decoded = await DeepAnalyze.loadCGImage(url: photo, maxPixelSize: 768)
            let cg = try #require(decoded)
            let image = CIImage(cgImage: cg)
            let system = DeepAnalyze.analysisSystemPrompt(mediaKind: .image, fileExtension: ext, hasRaster: true, faceNames: [],
                                                          proposeFilename: true, includeTags: mergedTags, format: format)
            let user = DeepAnalyze.analysisUserPrompt(mediaKind: .image, fileExtension: ext, documentText: nil)
            let side = DeepAnalyze.analysisImageSide()
            let box = ImageHandle(value: image)
            let (tokens, prompt) = try await container.perform { (context: ModelContext) -> ([Int], String) in
                var input = UserInput(chat: [.system(system), .user(user, images: [.ciImage(box.value)], videos: [])],
                                      additionalContext: DeepAnalyze.templateContext)
                if DeepAnalyze.acceptsResize(context) { input.processing.resize = .init(width: side, height: side) }
                let prepared = try await context.processor.prepare(input: input)
                let ids = prepared.text.tokens.reshaped(-1).asArray(Int.self)
                return (ids, context.tokenizer.decode(tokenIds: ids, skipSpecialTokens: false))
            }
            let streamed = StreamedText()
            let result = await deep.analyze(imageURL: photo, onToken: { await streamed.append($0) })
            let record = Record(path: photo.path, promptTokens: tokens, prompt: prompt, streamed: await streamed.text,
                                description: result.description, proposedName: result.proposedName, tags: result.tags)
            try handle.write(contentsOf: try encoder.encode(record) + Data([0x0A]))
            #expect(!result.description.hasPrefix("Inference failed"), "\(photo.lastPathComponent): \(result.description)")
        }
        await deep.unload()
    }
}

private struct ImageHandle: @unchecked Sendable {
    let value: CIImage
}

private actor StreamedText {
    var text = ""
    func append(_ chunk: String) { text += chunk }
}
