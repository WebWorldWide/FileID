using FileID.IpcSchema;

namespace FileID.ViewModels;

/// <summary>What Chat needs before it opens: at least one scanned file. The engine answers during a scan, so Chat opens on the first files read.</summary>
internal enum LibraryReadiness
{
    NeedsScan,
    Reading,
    Ready,
    ReadyWhileReading,
}

internal static class LibraryReadinessPolicy
{
    public const string NeedsScanPlaceholder = "Scan a folder first";
    public const string ReadingPlaceholder = "Chat opens when the first files are read";
    public const string StillReadingNote = "FileID is still reading your files. Answers cover the files read so far.";
    private const string Lead = "Chat answers questions about the files FileID has scanned.";

    /// <summary><paramref name="catalogedFiles"/> is null while the count is unknown (not read yet, or the reader failed). Unknown counts as a library with files: a library that has files must not flash "Scan a folder" at launch, and the engine can answer even when the app's reader cannot open the catalog.</summary>
    public static LibraryReadiness From(int? catalogedFiles, ScanPhase? scanPhase) =>
        ((catalogedFiles ?? 1) > 0, IsScanRunning(scanPhase)) switch
        {
            (false, false) => LibraryReadiness.NeedsScan,
            (false, true) => LibraryReadiness.Reading,
            (true, false) => LibraryReadiness.Ready,
            (true, true) => LibraryReadiness.ReadyWhileReading,
        };

    public static bool IsScanRunning(ScanPhase? phase) =>
        phase is ScanPhase.Discovering or ScanPhase.Tagging or ScanPhase.PostScan;

    public static bool HasFiles(this LibraryReadiness readiness) =>
        readiness is LibraryReadiness.Ready or LibraryReadiness.ReadyWhileReading;

    public static string? ChatComposerPlaceholder(this LibraryReadiness readiness) => readiness switch
    {
        LibraryReadiness.NeedsScan => NeedsScanPlaceholder,
        LibraryReadiness.Reading => ReadingPlaceholder,
        _ => null,
    };

    public static string ChatTitle(this LibraryReadiness readiness) =>
        readiness == LibraryReadiness.Reading ? "Reading your files" : "Scan a folder to start chatting";

    public static string ChatMessage(this LibraryReadiness readiness, string? chosenFolder) => readiness switch
    {
        LibraryReadiness.NeedsScan when chosenFolder is not null =>
            $"{Lead} FileID hasn't read {chosenFolder} yet. Scan it and FileID reads it on this PC. Nothing is moved or changed.",
        LibraryReadiness.NeedsScan => $"{Lead} Choose a folder and FileID reads it on this PC. Nothing is moved or changed.",
        LibraryReadiness.Reading => "FileID is reading your files. Chat opens as soon as the first files are read, and answers cover the files read so far.",
        _ => string.Empty,
    };

    public static string ScanButtonTitle(string? chosenFolder) =>
        chosenFolder is null ? "Choose a folder to scan" : $"Scan {chosenFolder}";

    public static string ScanButtonHelp(string? chosenFolder) =>
        chosenFolder is null
            ? "Opens the folder picker. FileID reads the folder you choose."
            : "FileID reads this folder. Nothing in it is moved or changed.";

    public static string? ReadingNote(this LibraryReadiness readiness) =>
        readiness == LibraryReadiness.ReadyWhileReading ? StillReadingNote : null;
}

/// <summary>Decides when to re-count the catalog during a scan so Chat can open on the files read so far. The count runs off the UI thread; this only limits how often it is asked for.</summary>
internal sealed class ScanCounterThrottle
{
    public static readonly TimeSpan Interval = TimeSpan.FromSeconds(2);
    private DateTime? _lastRefresh;

    public bool ShouldRefresh(ScanPhase? scanPhase, DateTime now)
    {
        if (!LibraryReadinessPolicy.IsScanRunning(scanPhase))
        {
            _lastRefresh = null;
            return false;
        }
        if (_lastRefresh is { } last && now - last < Interval) return false;
        _lastRefresh = now;
        return true;
    }
}
