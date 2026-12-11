using System.Globalization;
using FileID.ViewModels;
using Xunit;

namespace FileID.App.Tests;

public sealed class RecentScanTextTests
{
    [Fact]
    public void EachReasonIsNamedWithItsCountEmptyFilesFirst()
    {
        var text = RecentScanText.SkippedText("""{"hidden":2,"empty":24,"unsupported":1,"cloudOnly":3,"folders":4}""");
        Assert.Equal("Left out: 24 empty files, 2 hidden files, 1 file of a kind FileID does not read, 3 files not downloaded from the cloud, 4 hidden, system or tool folders", text);
    }

    [Fact]
    public void TheFilesSeenAndTheFilesInTheLibraryAreStated()
    {
        var previous = CultureInfo.CurrentCulture;
        CultureInfo.CurrentCulture = CultureInfo.InvariantCulture;
        try
        {
            Assert.Equal("Saw 130,108 files; 130,100 are in the library", RecentScanText.SeenText("""{"seen":130108,"catalogued":130100,"empty":8}"""));
            Assert.Equal("Saw 1 file; 1 is in the library", RecentScanText.SeenText("""{"seen":1,"catalogued":1}"""));
            Assert.Null(RecentScanText.SeenText("""{"empty":3}"""));
            Assert.Null(RecentScanText.SeenText(null));
            Assert.Equal("130,108 files read", RecentScanText.FilesText(130108, """{"seen":130108,"catalogued":130100}"""));
            Assert.Equal("12 files", RecentScanText.FilesText(12, null));
        }
        finally
        {
            CultureInfo.CurrentCulture = previous;
        }
    }

    [Fact]
    public void AScanThatLeftNothingOutShowsNoLine()
    {
        Assert.Null(RecentScanText.SkippedText(null));
        Assert.Null(RecentScanText.SkippedText("{}"));
        Assert.Null(RecentScanText.SkippedText("not json"));
    }
}
