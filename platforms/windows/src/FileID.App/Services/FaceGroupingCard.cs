namespace FileID.Services;

internal enum FaceGroupingCardState
{
    /// <summary>Not installed: the card offers the download behind its note.</summary>
    Offer,
    Installing,
    Ready,
    /// <summary>Installed before face grouping was opt-in and not yet accepted: ask once to keep or remove.</summary>
    Choose,
}

/// <summary>The opt-in face grouping card: which state it is in, and the words it uses. The note matches the engine's.</summary>
internal static class FaceGroupingCard
{
    internal const string PolicyKey = "FaceGrouping";
    internal const string ReviewedAt = "2026-12-02";
    internal const string Title = "Face grouping";
    internal const string Summary = "Groups photos by who is in them, on this PC.";
    internal const string Note = "Face grouping finds the same person across your photos. The face model it uses was trained by its authors on public research datasets whose terms do not clearly allow commercial use. FileID runs it only on this device, and nothing about your photos or faces leaves it. You can remove face grouping at any time in Settings, which also deletes the face data it made.";
    internal const string RemoveTitle = "Remove face grouping?";
    internal const string RemoveWarning = "This deletes the face models and every face vector, person and name FileID made from your photos. Your photos and other tags are not touched. You can turn face grouping on again later.";
    internal const string ExistingUsersMessage = "Your faces and people are still here. Keep them, or remove them now. Remove face data deletes the face models and everything made from them.";
    internal const string RequestRemoveAction = "removeFaceGrouping";

    internal static FaceGroupingCardState Resolve(bool installed, bool accepted, bool installing)
    {
        if (installed) return accepted ? FaceGroupingCardState.Ready : FaceGroupingCardState.Choose;
        return installing ? FaceGroupingCardState.Installing : FaceGroupingCardState.Offer;
    }

    /// <summary>Face grouping is not installed yet: People shows the card, above any people already found.</summary>
    internal static bool ModelMissing(FaceGroupingCardState state) =>
        state is FaceGroupingCardState.Offer or FaceGroupingCardState.Installing;
}
