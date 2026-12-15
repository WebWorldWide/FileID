using System.Globalization;
using FileID.IpcSchema;
using FileID.ViewModels;
using Xunit;

namespace FileID.App.Tests;

public sealed class SidebarBadgePolicyTests
{
    private static readonly string RepoRoot = FindRepoRoot();

    [Fact]
    public void RelaunchWithPersistedCatalog_ShowsCatalogCountWhenLastScanProcessedIsZero()
    {
        var previous = CultureInfo.CurrentCulture;
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        try
        {
            Assert.Equal(("1,234", false), SidebarBadgePolicy.LibraryBadge(null, null, 0, 1234));
            Assert.Equal(("12k", false), SidebarBadgePolicy.LibraryBadge(ScanPhase.Idle, null, 0, 12345));
        }
        finally
        {
            CultureInfo.CurrentCulture = previous;
        }
    }

    [Fact]
    public void EmptyCatalogWithNoScan_ShowsNoLibraryBadge()
    {
        Assert.Equal((null, false), SidebarBadgePolicy.LibraryBadge(null, null, 0, 0));
        Assert.Equal((null, false), SidebarBadgePolicy.LibraryBadge(ScanPhase.Idle, null, 0, 0));
    }

    [Fact]
    public void LiveScanOverridesPersistedAndLastScanCounts()
    {
        var progress = new ScanProgress(
            SessionId: "s1",
            Phase: ScanPhase.Tagging,
            Discovered: 100,
            Processed: 42,
            Total: 100,
            Failed: 0,
            FilesPerSecond: 10,
            EtaSeconds: 5,
            ResidentMb: 120,
            AvailableMb: 4096);
        Assert.Equal(("42%", true), SidebarBadgePolicy.LibraryBadge(ScanPhase.Tagging, progress, 90, 500));
        Assert.Equal(("…", true), SidebarBadgePolicy.LibraryBadge(ScanPhase.Discovering, null, 90, 500));
    }

    [Fact]
    public void CompletedScanPrefersLastScanProcessedFilesAndFallsBackToCatalog()
    {
        var previous = CultureInfo.CurrentCulture;
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        try
        {
            Assert.Equal(("550", false), SidebarBadgePolicy.LibraryBadge(ScanPhase.Completed, null, 550, 500));
            Assert.Equal(("500", false), SidebarBadgePolicy.LibraryBadge(ScanPhase.Completed, null, 0, 500));
        }
        finally
        {
            CultureInfo.CurrentCulture = previous;
        }
    }

    [Fact]
    public void SidebarTabList_SeedsPersistedCatalogCountAndResetsOnWipe()
    {
        var tabList = File.ReadAllText(Path.Combine(
            RepoRoot, "platforms", "windows", "src", "FileID.App", "Views", "Sidebar", "SidebarTabList.xaml.cs"));
        Assert.Contains("ReadStore.CatalogedFileCountAsync", tabList, StringComparison.Ordinal);
        Assert.Contains("SidebarBadgePolicy.LibraryBadge", tabList, StringComparison.Ordinal);
        Assert.Contains("nameof(EngineClient.LastLibraryWiped)", tabList, StringComparison.Ordinal);
        Assert.Contains("nameof(EngineClient.LastBulkAction)", tabList, StringComparison.Ordinal);

        var commands = File.ReadAllText(Path.Combine(
            RepoRoot, "platforms", "windows", "src", "FileID.App", "ViewModels", "EngineClient.Commands.cs"));
        var start = commands.IndexOf("public void ResetForWipe()", StringComparison.Ordinal);
        var end = commands.IndexOf("private void ResetProcessBoundScanState()", start, StringComparison.Ordinal);
        Assert.True(start >= 0 && end > start);
        Assert.Contains("LastScanProcessedFiles = 0;", commands[start..end], StringComparison.Ordinal);
    }

    private static string FindRepoRoot()
    {
        for (var directory = new DirectoryInfo(AppContext.BaseDirectory); directory is not null; directory = directory.Parent)
        {
            if (File.Exists(Path.Combine(directory.FullName, "LICENSE"))
                && Directory.Exists(Path.Combine(directory.FullName, "platforms", "windows")))
            {
                return directory.FullName;
            }
        }
        throw new InvalidOperationException("Could not find the repository root.");
    }
}
