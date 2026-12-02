import Foundation
import FileIDShared

/// Which face grouping card People and Settings show, from what is installed and whether the note was accepted.
enum FaceGroupingCard: Equatable {
    case offer
    case installing
    case ready
    /// The models were installed before face grouping became opt-in: ask once to keep or remove them.
    case choose

    /// `accepted` is nil until the engine has answered; an install is then treated as ready rather than asking early.
    static func resolve(installed: Bool, accepted: Bool?, installing: Bool) -> FaceGroupingCard {
        if installed { return accepted == false ? .choose : .ready }
        return installing ? .installing : .offer
    }

    /// Without face grouping the People page is the card alone.
    var hidesGroups: Bool { self == .offer || self == .installing }
}

/// The engine's description of the face grouping download, read from its model catalog (role `faces`).
struct FaceGroupingStatus: Equatable, Sendable {
    static let itemID = "face_grouping"

    let note: String
    let installed: Bool
    let accepted: Bool
    let downloadBytes: Int64

    init?(_ catalog: ModelCatalog) {
        guard let item = catalog.models.first(where: { $0.id == Self.itemID }),
              let note = item.termsText, !note.isEmpty else { return nil }
        self.note = note
        installed = item.installed
        accepted = item.termsAccepted ?? false
        downloadBytes = item.downloadBytes
    }
}

enum FaceGroupingText {
    static let title = "Face grouping"
    static let summary = "Groups photos by who is in them, on this Mac."
    static let removeTitle = "Remove face grouping?"
    static let removeMessage = "This deletes the face models and every face vector, person and name FileID made from your photos. Your photos and other tags are not touched. You can turn face grouping on again later."
    static let existingUsersMessage = "Your faces and people are still here. Keep them, or remove them now."

    static func existingUsersTitle() -> String { title }
}
