using FileID.IpcSchema;
using FileID.Services;
using FileID.Sqlite;
using FileID.ViewModels;
using Xunit;

namespace FileID.App.Tests;

public sealed class LibraryReadinessTests
{
    private static readonly ScanPhase?[] NotScanning = { null, ScanPhase.Idle, ScanPhase.Completed, ScanPhase.Cancelled, ScanPhase.Failed };
    private static readonly ScanPhase[] Scanning = { ScanPhase.Discovering, ScanPhase.Tagging, ScanPhase.PostScan };

    [Fact]
    public void NoCataloguedFilesAndNoScanAsksForAScanAndKeepsChatClosed()
    {
        foreach (var phase in NotScanning)
        {
            var readiness = LibraryReadinessPolicy.From(0, phase);
            Assert.Equal(LibraryReadiness.NeedsScan, readiness);
            Assert.False(readiness.HasFiles());
            Assert.Equal("Scan a folder first", readiness.ChatComposerPlaceholder());
            Assert.Null(readiness.ReadingNote());
        }
        Assert.Equal("Scan a folder to start chatting", LibraryReadiness.NeedsScan.ChatTitle());
        Assert.StartsWith("Chat answers questions about the files FileID has scanned.", LibraryReadiness.NeedsScan.ChatMessage(null), StringComparison.Ordinal);
    }

    [Fact]
    public void NoLibraryAndNoFolderAsksToChooseOne()
    {
        Assert.Equal(
            "Chat answers questions about the files FileID has scanned. Choose a folder and FileID reads it on this PC. Nothing is moved or changed.",
            LibraryReadiness.NeedsScan.ChatMessage(null));
        Assert.Equal("Choose a folder to scan", LibraryReadinessPolicy.ScanButtonTitle(null));
        Assert.Equal("Opens the folder picker. FileID reads the folder you choose.", LibraryReadinessPolicy.ScanButtonHelp(null));
    }

    [Fact]
    public void AChosenButUnscannedFolderIsNamedAndTheButtonScansIt()
    {
        Assert.Equal("Scan Eckerts 10-4-26", LibraryReadinessPolicy.ScanButtonTitle("Eckerts 10-4-26"));
        var chosen = LibraryReadiness.NeedsScan.ChatMessage("Eckerts 10-4-26");
        Assert.Equal(
            "Chat answers questions about the files FileID has scanned. FileID hasn't read Eckerts 10-4-26 yet. Scan it and FileID reads it on this PC. Nothing is moved or changed.",
            chosen);
        Assert.Equal("FileID reads this folder. Nothing in it is moved or changed.", LibraryReadinessPolicy.ScanButtonHelp("Eckerts 10-4-26"));
        var none = LibraryReadiness.NeedsScan.ChatMessage(null);
        Assert.Contains("Choose a folder", none, StringComparison.Ordinal);
        Assert.DoesNotContain("hasn't read", none, StringComparison.Ordinal);
    }

    [Fact]
    public void TheFirstScanWithNothingReadYetWaitsThenOpensOnTheFirstFiles()
    {
        foreach (var phase in Scanning)
        {
            var waiting = LibraryReadinessPolicy.From(0, phase);
            Assert.Equal(LibraryReadiness.Reading, waiting);
            Assert.False(waiting.HasFiles());
            Assert.Equal("Chat opens when the first files are read", waiting.ChatComposerPlaceholder());
            Assert.Equal("Reading your files", waiting.ChatTitle());
            Assert.Equal("FileID is reading your files. Chat opens as soon as the first files are read, and answers cover the files read so far.", waiting.ChatMessage("Christine"));
            Assert.Null(waiting.ReadingNote());

            var open = LibraryReadinessPolicy.From(1, phase);
            Assert.Equal(LibraryReadiness.ReadyWhileReading, open);
            Assert.True(open.HasFiles());
            Assert.Null(open.ChatComposerPlaceholder());
            Assert.Equal("FileID is still reading your files. Answers cover the files read so far.", open.ReadingNote());
        }
    }

    [Fact]
    public void AScannedLibraryIsOpenWithNoNote()
    {
        var readiness = LibraryReadinessPolicy.From(1200, ScanPhase.Completed);
        Assert.Equal(LibraryReadiness.Ready, readiness);
        Assert.True(readiness.HasFiles());
        Assert.Null(readiness.ReadingNote());
        Assert.Null(readiness.ChatComposerPlaceholder());
        Assert.Equal(string.Empty, readiness.ChatMessage("Christine"));
        Assert.Equal(LibraryReadiness.Ready, LibraryReadinessPolicy.From(5, null));
    }

    [Fact]
    public void AnUnknownCountCountsAsALibraryWithFilesNeverAsEmpty()
    {
        foreach (var phase in NotScanning)
        {
            var readiness = LibraryReadinessPolicy.From(null, phase);
            Assert.Equal(LibraryReadiness.Ready, readiness);
            Assert.True(readiness.HasFiles());
            Assert.Null(readiness.ChatComposerPlaceholder());
        }
        foreach (var phase in Scanning) Assert.Equal(LibraryReadiness.ReadyWhileReading, LibraryReadinessPolicy.From(null, phase));
        Assert.Equal(LibraryReadiness.NeedsScan, LibraryReadinessPolicy.From(0, null));
    }
}

public sealed class ScanCounterThrottleTests
{
    private static readonly DateTime Start = new(2026, 1, 1, 0, 0, 0, DateTimeKind.Utc);
    private static readonly bool[] OncePerInterval = { true, false, false, true, false };
    private static readonly ScanPhase?[] NotScanning = { null, ScanPhase.Idle, ScanPhase.Completed, ScanPhase.Cancelled, ScanPhase.Failed };

    private static bool Ask(ScanCounterThrottle throttle, ScanPhase? phase, double seconds) =>
        throttle.ShouldRefresh(phase, Start.AddSeconds(seconds));

    [Fact]
    public void RefreshesAtMostOncePerIntervalWhileAScanRuns()
    {
        var throttle = new ScanCounterThrottle();
        bool[] asked =
        [
            Ask(throttle, ScanPhase.Tagging, 0),
            Ask(throttle, ScanPhase.Tagging, 0.5),
            Ask(throttle, ScanPhase.Tagging, 1.99),
            Ask(throttle, ScanPhase.Tagging, 2),
            Ask(throttle, ScanPhase.PostScan, 3),
        ];
        Assert.Equal(OncePerInterval, asked);
    }

    [Fact]
    public void NeverRefreshesWhenNoScanIsRunningAndTheNextScanRefreshesAtOnce()
    {
        var throttle = new ScanCounterThrottle();
        Assert.True(Ask(throttle, ScanPhase.Discovering, 0));
        Assert.All(NotScanning, phase => Assert.False(Ask(throttle, phase, 0.1)));
        Assert.True(Ask(throttle, ScanPhase.Discovering, 0.2));
    }
}

public sealed class CatalogedFileCountTests : IDisposable
{
    private readonly string _dbPath = Path.Combine(Path.GetTempPath(), $"fileid-readiness-test-{Guid.NewGuid():N}.sqlite");

    public void Dispose()
    {
        SqliteConnection.ClearAllPools();
        try { if (File.Exists(_dbPath)) File.Delete(_dbPath); }
        catch (IOException) { }
    }

    private void Build(string sql)
    {
        using var connection = new SqliteConnection(_dbPath, SqliteOpenMode.ReadWriteCreate);
        connection.Open();
        using var command = connection.CreateCommand();
        command.CommandText = sql;
        command.ExecuteNonQuery();
    }

    [Fact]
    public async Task NoCatalogYetCountsAsAnEmptyLibrary()
    {
        Assert.Equal(0, await ReadStore.CatalogedFileCountAsync(_dbPath, CancellationToken.None));
    }

    [Fact]
    public async Task RowsTheEngineHidAreLeftOutOfTheCount()
    {
        Build("""
            CREATE TABLE files (id INTEGER PRIMARY KEY, path_text TEXT, failed INTEGER NOT NULL DEFAULT 0, error_message TEXT);
            INSERT INTO files VALUES
                (1, 'C:\lib\a.jpg', 0, NULL),
                (2, 'C:\lib\gone.jpg', 1, 'File is no longer present under the completed scan root.'),
                (3, 'C:\lib\empty.txt', 1, 'File is zero bytes and has no indexable content.'),
                (4, 'C:\lib\broken.jpg', 1, 'Could not decode image.');
            """);
        Assert.Equal(2, await ReadStore.CatalogedFileCountAsync(_dbPath, CancellationToken.None));
    }

    [Fact]
    public async Task AnEmptyCatalogCountsZero()
    {
        Build("CREATE TABLE files (id INTEGER PRIMARY KEY, error_message TEXT);");
        Assert.Equal(0, await ReadStore.CatalogedFileCountAsync(_dbPath, CancellationToken.None));
    }

    [Fact]
    public async Task ACatalogThatCannotBeReadIsUnknownNotEmpty()
    {
        Build("CREATE TABLE unrelated (id INTEGER PRIMARY KEY);");
        Assert.Null(await ReadStore.CatalogedFileCountAsync(_dbPath, CancellationToken.None));
    }
}
