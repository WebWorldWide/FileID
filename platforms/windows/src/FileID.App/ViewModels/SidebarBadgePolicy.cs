using FileID.IpcSchema;

namespace FileID.ViewModels;

/// <summary>Computes the Library sidebar row's trailing badge text and whether it uses the active-scan accent.</summary>
internal static class SidebarBadgePolicy
{
    public static (string? Text, bool IsActiveScan) LibraryBadge(
        ScanPhase? phase,
        ScanProgress? progress,
        ulong lastScanProcessedFiles,
        int catalogFiles)
    {
        if (phase is ScanPhase.Discovering or ScanPhase.Tagging)
        {
            var total = progress is null ? 0UL : Math.Max(progress.Total, progress.Discovered);
            var text = progress is not null && total > 0
                ? $"{(int)Math.Round(100.0 * progress.Processed / total)}%"
                : "…";
            return (text, true);
        }

        ulong count = lastScanProcessedFiles > 0
            ? lastScanProcessedFiles
            : catalogFiles > 0 ? (ulong)catalogFiles : 0UL;

        return count > 0 ? (Compact(count), false) : (null, false);
    }

    public static string Compact(ulong n) =>
        n >= 10_000 ? $"{n / 1000.0:F0}k" : n.ToString("N0");
}
