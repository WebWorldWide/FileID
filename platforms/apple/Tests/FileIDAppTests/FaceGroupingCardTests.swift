import Foundation
import Testing
import FileIDShared
@testable import FileID

@Suite("Face grouping card")
struct FaceGroupingCardTests {
    @Test func theOfferShowsUntilTheModelsAreInstalledAndAcceptedAndInstallingShowsProgress() {
        #expect(FaceGroupingCard.resolve(installed: false, accepted: false, installing: false) == .offer)
        #expect(FaceGroupingCard.resolve(installed: false, accepted: true, installing: false) == .offer)
        #expect(FaceGroupingCard.resolve(installed: false, accepted: nil, installing: true) == .installing)
        #expect(FaceGroupingCard.resolve(installed: true, accepted: true, installing: false) == .ready)
    }

    @Test func modelsFromBeforeTheOptInAskKeepOrRemoveOnlyOnceTheEngineSaysTheNoteWasNotAccepted() {
        #expect(FaceGroupingCard.resolve(installed: true, accepted: false, installing: false) == .choose)
        #expect(FaceGroupingCard.resolve(installed: true, accepted: nil, installing: false) == .ready)
        #expect(FaceGroupingCard.resolve(installed: true, accepted: true, installing: true) == .ready)
    }

    @Test func peopleShowsTheCardInsteadOfGroupsOnlyWhenFaceGroupingIsOffOrInstalling() {
        #expect(FaceGroupingCard.offer.hidesGroups)
        #expect(FaceGroupingCard.installing.hidesGroups)
        #expect(!FaceGroupingCard.ready.hidesGroups)
        #expect(!FaceGroupingCard.choose.hidesGroups)
    }

    private func catalog(_ items: String) throws -> ModelCatalog {
        let json = """
        {"requestID":"faces-1","physicalMemoryGB":16,"availableMemoryMB":8000,"vramMB":0,"models":[\(items)]}
        """
        return try JSONDecoder().decode(ModelCatalog.self, from: Data(json.utf8))
    }

    private func item(id: String, installed: Bool, accepted: Bool?, note: String?) -> String {
        let acceptedField = accepted.map { ",\"termsAccepted\":\($0)" } ?? ""
        let noteField = note.map { ",\"termsText\":\"\($0)\"" } ?? ""
        return """
        {"id":"\(id)","name":"Face grouping","family":"Face grouping","upstream":"opencv/face_recognition_sface","role":"faces","format":"onnx","quantization":"fp32","license":"Apache-2.0","termsRequired":true,"downloadBytes":38900000,"estimatedResidentGB":0.1,"tier":"tiny","status":"curated","runnable":true,"installed":\(installed),"fits":true,"fitsNow":true\(noteField)\(acceptedField)}
        """
    }

    @Test func theStatusReadsTheNoteAndAcceptanceFromTheEnginesCatalogItem() throws {
        let status = try #require(FaceGroupingStatus(catalog(item(id: "face_grouping", installed: true, accepted: false, note: "The note."))))
        #expect(status == FaceGroupingStatus(try catalog(item(id: "face_grouping", installed: true, accepted: false, note: "The note.")))!)
        #expect(status.note == "The note.")
        #expect(status.installed)
        #expect(!status.accepted)
        #expect(status.downloadBytes == 38_900_000)
    }

    @Test func aCatalogWithoutTheFaceItemOrItsNoteGivesNoStatusSoNothingOffersADownloadWithoutTheNote() throws {
        #expect(FaceGroupingStatus(try catalog("")) == nil)
        #expect(FaceGroupingStatus(try catalog(item(id: "other", installed: false, accepted: nil, note: "x"))) == nil)
        #expect(FaceGroupingStatus(try catalog(item(id: "face_grouping", installed: false, accepted: nil, note: nil))) == nil)
    }

    @Test func aMissingAcceptanceCountsAsNotAccepted() throws {
        let status = try #require(FaceGroupingStatus(catalog(item(id: "face_grouping", installed: false, accepted: nil, note: "n"))))
        #expect(!status.accepted)
    }

    @Test func removalWarnsThatFacesPeopleAndNamesGoWhilePhotosStay() {
        #expect(FaceGroupingText.removeMessage.contains("face vector"))
        #expect(FaceGroupingText.removeMessage.contains("Your photos"))
        #expect(FaceGroupingText.existingUsersMessage.contains("Keep"))
    }
}
