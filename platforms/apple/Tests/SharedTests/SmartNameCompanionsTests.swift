import Foundation
import Testing
@testable import FileIDShared

@Suite("Smart name companions")
struct SmartNameCompanionsTests {
    typealias C = SmartNameCompanions

    @Test func groupsRawJpegLivePhotosAndSidecars() {
        let folder = [
            "DSC_0012.ARW", "DSC_0012.JPG", "DSC_0012.xmp", "DSC_0012.ARW.xmp", ".DSC_0012.JPG.fileid-tags.json",
            "DSC_0012.txt", "IMG_0001.HEIC", "IMG_0001.MOV", "IMG_0001.AAE", "DSC_0013.ARW", "notes.xmp", "report.pdf",
            "report.docx",
        ]
        let pair = C.members("DSC_0012.JPG", listing: folder)
        #expect(pair.map(\.name) == ["DSC_0012.JPG", "DSC_0012.ARW", "DSC_0012.ARW.xmp", "DSC_0012.xmp"])
        #expect(pair[2].suffix == ".ARW.xmp")
        #expect(C.members("DSC_0012.xmp", listing: folder).map(\.name) == pair.map(\.name))
        #expect(C.members("IMG_0001.MOV", listing: folder).map(\.name) == ["IMG_0001.HEIC", "IMG_0001.MOV", "IMG_0001.AAE"])
        #expect(C.members("DSC_0013.ARW", listing: folder).isEmpty)
        #expect(C.members("notes.xmp", listing: ["notes.xmp", "notes.aae"]).isEmpty)
        #expect(C.members("report.pdf", listing: folder).isEmpty)
        #expect(C.members("a.jpg", listing: ["A.CR3"]).map(\.name) == ["a.jpg", "A.CR3"])
        #expect(C.role("\u{212A}DC") == nil)
    }

}
