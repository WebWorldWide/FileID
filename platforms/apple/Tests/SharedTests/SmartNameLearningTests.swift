import Testing
@testable import FileIDShared

@Suite("Smart name learning")
struct SmartNameLearningTests {
    @Test func reasonsTagAndSplit() {
        #expect(SmartNameLearning.tagged("tags", []) == "tags")
        #expect(SmartNameLearning.tagged("tags", ["case", "separator"]) == "tags|learned:case,separator")
        #expect(SmartNameLearning.splitReason("tags|learned:case,separator") == ("tags", ["case", "separator"]))
        #expect(SmartNameLearning.splitReason("collision") == ("collision", []))
    }
}
