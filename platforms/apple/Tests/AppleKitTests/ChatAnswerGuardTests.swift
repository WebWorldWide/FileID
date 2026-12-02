import Testing
import Foundation
@testable import FileIDVLMCore

@Suite("Chat answer decoding")
struct ChatAnswerGuardTests {
    @Test("a sentence written twice is cut at its second copy")
    func repeatedSentenceIsCut() {
        let text = "The Raven was written by Poe [1]. It was published in 1845. The Raven was written by Poe [1]. It was"
        #expect(DeepAnalyze.withoutRepeatedSentence(text) == "The Raven was written by Poe [1]. It was published in 1845.")
        #expect(DeepAnalyze.repeatsSentence(text))
    }

    @Test("short repeated sentences and distinct answers are kept")
    func distinctAnswersAreKept() {
        let text = "Yes. Yes. The key is golden [1]. The bottle says drink me [2]."
        #expect(!DeepAnalyze.repeatsSentence(text))
        #expect(DeepAnalyze.withoutRepeatedSentence(text) == text)
    }

    @Test("a running answer is not flagged until its repeat is finished")
    func unfinishedRepeatWaits() {
        #expect(!DeepAnalyze.repeatsSentence("Poe wrote The Raven [1]. Poe wrote The Raven"))
        #expect(DeepAnalyze.repeatsSentence("Poe wrote The Raven [1]. Poe wrote The Raven [1]."))
    }

    @Test("an answer that starts copying the evidence block stops there")
    func evidenceEchoIsCut() {
        let text = "Poe wrote it [1].\n    Text: Once upon a midnight dreary"
        #expect(DeepAnalyze.withoutEvidenceEcho(text) == "Poe wrote it [1].")
        #expect(DeepAnalyze.endsAnswer(text))
        #expect(!DeepAnalyze.endsAnswer("Poe wrote it [1]. The text says so."))
        #expect(DeepAnalyze.withoutEvidenceEcho("Matches found: 2") == "")
    }

    @Test("chat decoding defaults to a short answer with the loop guard on, and the environment can change it")
    func tuning() {
        let defaults = DeepAnalyze.chatTune(environment: [:])
        #expect(defaults.maxTokens == 128 && defaults.loopGuard && defaults.repetition == nil)
        let tuned = DeepAnalyze.chatTune(environment: ["FILEID_CHAT_TUNE": "max=64,rep=1.1,guard=0"])
        #expect(tuned.maxTokens == 64 && !tuned.loopGuard && tuned.repetition == 1.1)
    }
}
