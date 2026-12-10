namespace FileID.ViewModels;

internal enum PeopleContentKind
{
    ModelMissing,
    Empty,
    Ungrouped,
    People,
}

/// <summary>What the People page shows, from whether face grouping is installed and how many people and faces the catalog holds. Mirrors macOS PeopleContent.</summary>
internal readonly record struct PeopleContent(PeopleContentKind Kind, bool ModelMissing)
{
    internal static PeopleContent Resolve(bool modelInstalled, int people, long faces)
    {
        if (people > 0) return new(PeopleContentKind.People, !modelInstalled);
        if (!modelInstalled) return new(PeopleContentKind.ModelMissing, true);
        return new(faces == 0 ? PeopleContentKind.Empty : PeopleContentKind.Ungrouped, false);
    }
}

/// <summary>The People page's header line and empty-state words. Mirrors macOS PeopleHeaderText and the PeopleView empty states.</summary>
internal static class PeopleHeaderText
{
    internal const string UngroupedSecondary = "Then click a card to type that person's name.";
    internal const string GroupFacesAction = "Group faces";
    internal const string GroupingProgress = "Grouping faces…";

    internal static string Noun(long count, string one, string many) => $"{count:N0} {(count == 1 ? one : many)}";

    internal static string UngroupedMessage(bool grouping) => grouping
        ? "FileID is sorting them into one card per person. This can take a few minutes for a large library."
        : "Press Group faces to sort them into one card per person. This can take a few minutes for a large library.";

    internal static string CountLine(int people, int unnamed, long faces, bool grouping)
    {
        if (people == 0 && faces == 0) return string.Empty;
        if (people == 0) return grouping ? $"{Noun(faces, "face", "faces")} · grouping…" : $"{Noun(faces, "face", "faces")} detected · not grouped yet";
        var named = unnamed > 0 ? $"{Noun(people, "person", "people")} · {unnamed:N0} still unnamed" : $"{Noun(people, "person", "people")} · all named";
        return grouping ? named + " · still grouping faces" : named;
    }

    internal static string EmptyTitle(long images) => images > 0 ? "No faces found" : "No people yet";

    internal static string EmptyMessage(long images) => images > 0
        ? $"FileID looked at {images:N0} photo{(images == 1 ? "" : "s")} in this library and didn't find any faces. People appear here when a scanned photo has one."
        : "Scan a folder with photos. Faces are detected as the scan runs and grouped into people you can name.";

    internal static string UngroupedTitle(long faces) => $"{Noun(faces, "face", "faces")} found";

    internal static bool ShowsHeader(int people, long faces, bool selecting, long review, ulong? deferredFaces) =>
        people > 0 || faces > 0 || selecting || review > 0 || deferredFaces is > 0;
}
