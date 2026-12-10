using System.Text.Json;

namespace FileID.ViewModels;

/// <summary>Recent-scan wording from the engine's per-session counts JSON (<c>scan_sessions.skipped</c>), matching the macOS Settings rows.</summary>
internal static class RecentScanText
{
    private static readonly (string Key, string One, string Many)[] s_reasons =
    {
        ("empty", "empty file", "empty files"),
        ("hidden", "hidden file", "hidden files"),
        ("system", "system or tool file", "system or tool files"),
        ("unsupported", "file of a kind FileID does not read", "files of a kind FileID does not read"),
        ("cloudOnly", "file not downloaded from the cloud", "files not downloaded from the cloud"),
        ("folders", "hidden, system or tool folder", "hidden, system or tool folders"),
    };

    /// <summary>The row's file count, read as "files read" when the scan also says how many it saw.</summary>
    public static string FilesText(long total, string? json) => $"{total:N0} files{(SeenText(json) is null ? "" : " read")}";

    /// <summary>"Saw 130,108 files; 130,100 are in the library"; null for a scan recorded before the engine counted them.</summary>
    public static string? SeenText(string? json)
    {
        if (DecodedCounts(json) is not { } counts || !counts.TryGetValue("seen", out var seen) || seen <= 0) return null;
        var inLibrary = counts.GetValueOrDefault("catalogued");
        return $"Saw {Noun(seen, "file", "files")}; {inLibrary:N0} {(inLibrary == 1 ? "is" : "are")} in the library";
    }

    /// <summary>"Left out: 24 empty files, 2 hidden files, 3 folders"; null when nothing was left out.</summary>
    public static string? SkippedText(string? json)
    {
        if (DecodedCounts(json) is not { } counts) return null;
        var parts = s_reasons
            .Where(r => counts.TryGetValue(r.Key, out var count) && count > 0)
            .Select(r => Noun(counts[r.Key], r.One, r.Many))
            .ToList();
        return parts.Count == 0 ? null : "Left out: " + string.Join(", ", parts);
    }

    private static string Noun(long count, string one, string many) => $"{count:N0} {(count == 1 ? one : many)}";

    private static Dictionary<string, long>? DecodedCounts(string? json)
    {
        if (json is null) return null;
        try { return JsonSerializer.Deserialize<Dictionary<string, long>>(json); }
        catch (JsonException) { return null; }
    }
}
