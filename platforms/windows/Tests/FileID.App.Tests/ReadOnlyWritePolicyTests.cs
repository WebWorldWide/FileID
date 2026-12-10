using FileID.IpcSchema;
using FileID.ViewModels;
using Xunit;

namespace FileID.App.Tests;

public sealed class ReadOnlyWritePolicyTests
{
    private const string AdlonReason = "\u201cAdlon\u201d is a read-only drive. FileID can show and search these files but can\u2019t change them.";
    private static readonly string[] Empty = Array.Empty<string>();
    private static readonly string[] WritablePhoto = { @"C:\Users\you\Pictures\a.jpg" };
    private static readonly string[] Mixed = { @"E:\Camera\a.jpg", @"C:\Users\you\Pictures\b.jpg" };
    private static readonly string[] AllOnAdlon = { @"E:\Camera\a.jpg", @"e:/camera/2024/b.CR3", @"E:\" };
    private static readonly string?[] WithMissingPath = { @"E:\Camera\a.jpg", null };

    private static LibraryRoot Root(string path, string display, bool? readOnly) =>
        new(1, path, display, "external", true, true, 10, 1024, ReadOnly: readOnly);

    private static ReadOnlyWritePolicy Adlon() => ReadOnlyWritePolicy.From(new[]
    {
        Root(@"E:\", "Adlon", true),
        Root(@"C:\Users\you\Pictures\", "Pictures", false),
        Root(@"C:\Users\you\Documents", "Documents", null),
    });

    [Fact]
    public void WithoutReadOnlyLocationsNothingIsGated()
    {
        var gate = ReadOnlyWritePolicy.From(new[] { Root(@"C:\Pics", "Pics", false), Root(@"D:\Docs", "Docs", null) });
        Assert.Same(ReadOnlyWritePolicy.None, gate);
        Assert.True(gate.IsEmpty);
        Assert.Null(gate.Drive(@"C:\Pics\a.jpg"));
        Assert.Null(gate.ReasonIfAll(WritablePhoto));
    }

    [Fact]
    public void ReasonIsNullForNoTargetsOrAnyWritableTarget()
    {
        var gate = Adlon();
        Assert.False(gate.IsEmpty);
        Assert.Null(gate.ReasonIfAll(Empty));
        Assert.Null(gate.ReasonIfAll(WritablePhoto));
        Assert.Null(gate.ReasonIfAll(Mixed));
        Assert.Null(gate.ReasonIfAll(WithMissingPath));
    }

    [Fact]
    public void ReasonNamesTheDriveWhenEveryTargetIsReadOnly()
    {
        Assert.Equal(AdlonReason, Adlon().ReasonIfAll(AllOnAdlon));
        Assert.Equal(AdlonReason, ReadOnlyWritePolicy.Sentence("Adlon"));
    }

    [Fact]
    public void SegmentBoundariesCaseAndTheMostSpecificLocationDecide()
    {
        var gate = ReadOnlyWritePolicy.From(new[]
        {
            Root("/Volumes/Adlon", "Adlon", true),
            Root("/Volumes/Adlon/Mirror///", "Mirror", false),
            Root(@"F:\Archive", "Archive", true),
            Root(@"F:\Archive\Sub\", "Sub", true),
        });
        Assert.Equal("Adlon", gate.Drive("/Volumes/Adlon"));
        Assert.Equal("Adlon", gate.Drive("/Volumes/Adlon/Camera/IMG_1.CR2"));
        Assert.Null(gate.Drive("/Volumes/Adlon/Mirror/a.jpg"));
        Assert.Null(gate.Drive("/Volumes/Adlon2/a.jpg"));
        Assert.Equal("Archive", gate.Drive(@"f:\archive\a.jpg"));
        Assert.Equal("Sub", gate.Drive(@"F:\Archive\Sub\note.txt"));
        Assert.Null(gate.Drive(@"F:\Archive Old\a.jpg"));
        Assert.Null(gate.Drive(null));
    }

    [Fact]
    public void ABlankDisplayNameFallsBackToTheFolderName()
    {
        var gate = ReadOnlyWritePolicy.From(new[] { Root(@"G:\Shoots\Wedding\", " ", true), Root("/", "", true) });
        Assert.Equal("Wedding", gate.Drive(@"G:\Shoots\Wedding\a.jpg"));
        Assert.Equal("/", gate.Drive("/home/you/a.jpg"));
    }

    [Fact]
    public void RestructureNoteCountsTheMoves()
    {
        Assert.Equal(AdlonReason + " The 1 move in this plan can\u2019t run. You can look at the plan, but Move is off.", ReadOnlyWritePolicy.MoveNote(AdlonReason, 1));
        Assert.EndsWith("The 3 moves in this plan can\u2019t run. You can look at the plan, but Move is off.", ReadOnlyWritePolicy.MoveNote(AdlonReason, 3), StringComparison.Ordinal);
    }

    [Fact]
    public void CleanupGatesOnlyWhenEveryChosenCopyIsReadOnly()
    {
        var gate = ReadOnlyWritePolicy.From(new[] { Root("C:/lib/ro", "Adlon", true) });
        var readOnly = Group("ro", "C:/lib/ro", 1, 2);
        var writable = Group("rw", "C:/lib/rw", 3, 4);

        Assert.Equal(AdlonReason, CleanupSelectionPolicy.ReadOnlyReason(readOnly, gate));
        Assert.Null(CleanupSelectionPolicy.ReadOnlyReason(writable, gate));
        Assert.Null(CleanupSelectionPolicy.ReadOnlyReason(new[] { readOnly, writable }, gate));

        writable.IsSkipped = true;
        Assert.Equal(AdlonReason, CleanupSelectionPolicy.ReadOnlyReason(new[] { readOnly, writable }, gate));

        foreach (var member in readOnly.Members) member.IsKeeper = true;
        Assert.Null(CleanupSelectionPolicy.ReadOnlyReason(new[] { readOnly, writable }, gate));
    }

    [Fact]
    public void BestTakesGatesOnTheTriesThatWouldMove()
    {
        var gate = ReadOnlyWritePolicy.From(new[] { Root(@"C:\shoot", "Adlon", true) });
        var qualities = new[] { Quality(1, @"C:\shoot\IMG_1.jpg"), Quality(2, @"C:\shoot\IMG_2.jpg"), Quality(3, @"D:\elsewhere\IMG_3.jpg") };

        Assert.Equal(AdlonReason, TakeReviewPolicy.ReadOnlyReason(qualities, new HashSet<long> { 3 }, gate));
        Assert.Null(TakeReviewPolicy.ReadOnlyReason(qualities, new HashSet<long> { 1 }, gate));
        Assert.Null(TakeReviewPolicy.ReadOnlyReason(qualities, new HashSet<long> { 1, 2, 3 }, gate));
        Assert.Null(TakeReviewPolicy.ReadOnlyReason(qualities, new HashSet<long> { 3 }, ReadOnlyWritePolicy.None));
    }

    private static DuplicateGroup Group(string hash, string folder, params long[] ids)
    {
        var members = ids.Select(id => new DuplicateMember { Id = id, Path = $"{folder}/{id}.jpg", FileName = $"{id}.jpg", SizeBytes = 4, GroupKey = hash }).ToList();
        return new DuplicateGroup { ContentHash = hash, Members = members };
    }

    private static CatalogTakeQuality Quality(long id, string path) =>
        new(id, new[] { id }, path, 1.0, (int)id, id == 1, Array.Empty<string>(), Array.Empty<CatalogTakeBox>());
}
