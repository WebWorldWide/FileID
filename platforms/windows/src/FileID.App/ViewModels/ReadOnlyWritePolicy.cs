using System.Globalization;
using FileID.IpcSchema;

namespace FileID.ViewModels;

/// <summary>Which cataloged paths sit under a location listRoots reports read-only (macOS ReadOnlyGate). A prefix match, so a view can ask per file without touching the disk; the most specific location decides, as in OfflineRoots. Views disable, never hide, a write whose targets are all read-only; the engine stays the authority and refuses the write itself.</summary>
internal sealed class ReadOnlyWritePolicy
{
    private readonly (string Path, string? Drive)[] _entries;

    public static ReadOnlyWritePolicy None { get; } = new(Array.Empty<(string, string?)>());

    private ReadOnlyWritePolicy((string Path, string? Drive)[] entries) => _entries = entries;

    public static ReadOnlyWritePolicy From(IEnumerable<LibraryRoot> roots)
    {
        var list = roots.ToArray();
        if (!list.Any(r => r.ReadOnly == true)) return None;
        var entries = list
            .Select(r => (Path: OfflineRoots.Normalize(r.Path), Drive: r.ReadOnly == true ? DriveName(r) : null))
            .Where(e => e.Path.Length > 0)
            .OrderByDescending(e => e.Path.Length)
            .ToArray();
        return new ReadOnlyWritePolicy(entries);
    }

    public bool IsEmpty => _entries.Length == 0;

    public string? Drive(string? path)
    {
        if (_entries.Length == 0 || string.IsNullOrEmpty(path)) return null;
        var normalized = path.Replace('\\', '/');
        foreach (var (root, drive) in _entries)
        {
            if (OfflineRoots.Contains(root, normalized)) return drive;
        }
        return null;
    }

    /// <summary>The reason sentence when there is at least one target and every one is read-only; null when any can be changed.</summary>
    public string? ReasonIfAll(IEnumerable<string?> paths)
    {
        string? first = null;
        foreach (var path in paths)
        {
            if (Drive(path) is not { } drive) return null;
            first ??= drive;
        }
        return first is null ? null : Sentence(first);
    }

    public static string Sentence(string drive) => $"“{drive}” is a read-only drive. {LocationPresentation.ReadOnlyTooltip}";

    public static string MoveNote(string reason, int moves) =>
        string.Create(CultureInfo.CurrentCulture, $"{reason} The {moves:N0} {(moves == 1 ? "move" : "moves")} in this plan can’t run. You can look at the plan, but Move is off.");

    private static string DriveName(LibraryRoot root)
    {
        if (!string.IsNullOrWhiteSpace(root.Display)) return root.Display;
        var trimmed = OfflineRoots.Normalize(root.Path);
        var slash = trimmed.LastIndexOf('/');
        var leaf = slash >= 0 ? trimmed[(slash + 1)..] : trimmed;
        return leaf.Length > 0 ? leaf : root.Path;
    }
}
