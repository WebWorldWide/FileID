using FileID.Sqlite;
using FileID.ViewModels;
using Xunit;

namespace FileID.App.Tests;

public sealed class PeopleContentTests
{
    [Fact]
    public void WithoutTheFaceModelAndNoPeopleThePageIsTheCard()
    {
        Assert.Equal(new PeopleContent(PeopleContentKind.ModelMissing, true), PeopleContent.Resolve(modelInstalled: false, people: 0, faces: 0));
        Assert.Equal(new PeopleContent(PeopleContentKind.ModelMissing, true), PeopleContent.Resolve(modelInstalled: false, people: 0, faces: 12));
    }

    [Fact]
    public void PeopleStayVisibleWithTheCardAboveThemWhenTheModelIsMissing()
    {
        Assert.Equal(new PeopleContent(PeopleContentKind.People, true), PeopleContent.Resolve(modelInstalled: false, people: 3, faces: 40));
        Assert.Equal(new PeopleContent(PeopleContentKind.People, false), PeopleContent.Resolve(modelInstalled: true, people: 3, faces: 40));
    }

    [Fact]
    public void WithTheModelAnEmptyCatalogIsEmptyAndLooseFacesAreUngrouped()
    {
        Assert.Equal(new PeopleContent(PeopleContentKind.Empty, false), PeopleContent.Resolve(modelInstalled: true, people: 0, faces: 0));
        Assert.Equal(new PeopleContent(PeopleContentKind.Ungrouped, false), PeopleContent.Resolve(modelInstalled: true, people: 0, faces: 7));
    }

    [Theory]
    [InlineData(0, 0, 0, false, "")]
    [InlineData(0, 0, 0, true, "")]
    [InlineData(0, 0, 1, false, "1 face detected · not grouped yet")]
    [InlineData(0, 0, 1234, false, "1,234 faces detected · not grouped yet")]
    [InlineData(0, 0, 5, true, "5 faces · grouping…")]
    [InlineData(1, 0, 5, false, "1 person · all named")]
    [InlineData(4, 2, 30, false, "4 people · 2 still unnamed")]
    [InlineData(4, 0, 30, true, "4 people · all named · still grouping faces")]
    [InlineData(4, 1, 30, true, "4 people · 1 still unnamed · still grouping faces")]
    public void CountLineMatchesMac(int people, int unnamed, long faces, bool grouping, string expected)
        => Assert.Equal(expected, PeopleHeaderText.CountLine(people, unnamed, faces, grouping));

    [Fact]
    public void EmptyStateSaysNoFacesFoundOncePhotosWereScanned()
    {
        Assert.Equal("No people yet", PeopleHeaderText.EmptyTitle(0));
        Assert.Equal("Scan a folder with photos. Faces are detected as the scan runs and grouped into people you can name.", PeopleHeaderText.EmptyMessage(0));
        Assert.Equal("No faces found", PeopleHeaderText.EmptyTitle(3000));
        Assert.Equal("FileID looked at 3,000 photos in this library and didn't find any faces. People appear here when a scanned photo has one.", PeopleHeaderText.EmptyMessage(3000));
        Assert.Equal("FileID looked at 1 photo in this library and didn't find any faces. People appear here when a scanned photo has one.", PeopleHeaderText.EmptyMessage(1));
    }

    [Fact]
    public void UngroupedStateOffersGroupFacesUntilGroupingRuns()
    {
        Assert.Equal("1 face found", PeopleHeaderText.UngroupedTitle(1));
        Assert.Equal("12 faces found", PeopleHeaderText.UngroupedTitle(12));
        Assert.StartsWith("Press Group faces", PeopleHeaderText.UngroupedMessage(grouping: false), StringComparison.Ordinal);
        Assert.StartsWith("FileID is sorting them", PeopleHeaderText.UngroupedMessage(grouping: true), StringComparison.Ordinal);
    }

    [Fact]
    public void HeaderActionsHideUntilThereIsSomethingToActOn()
    {
        Assert.False(PeopleHeaderText.ShowsHeader(0, 0, selecting: false, review: 0, deferredFaces: null));
        Assert.False(PeopleHeaderText.ShowsHeader(0, 0, selecting: false, review: 0, deferredFaces: 0));
        Assert.True(PeopleHeaderText.ShowsHeader(1, 0, false, 0, null));
        Assert.True(PeopleHeaderText.ShowsHeader(0, 4, false, 0, null));
        Assert.True(PeopleHeaderText.ShowsHeader(0, 0, true, 0, null));
        Assert.True(PeopleHeaderText.ShowsHeader(0, 0, false, 2, null));
        Assert.True(PeopleHeaderText.ShowsHeader(0, 0, false, 0, 3));
    }

    [Fact]
    public void TheWordsAreTheMacWords()
    {
        var mac = File.ReadAllText(Path.Combine(FindRepoRoot(), "platforms", "apple", "app", "Sources", "FileID", "Views", "PeopleView.swift"))
            .Replace('’', '\'');
        Assert.Contains(PeopleHeaderText.UngroupedMessage(grouping: false), mac, StringComparison.Ordinal);
        Assert.Contains(PeopleHeaderText.UngroupedMessage(grouping: true), mac, StringComparison.Ordinal);
        Assert.Contains(PeopleHeaderText.EmptyMessage(0), mac, StringComparison.Ordinal);
        Assert.Contains("in this library and didn't find any faces. People appear here when a scanned photo has one.", mac, StringComparison.Ordinal);
        Assert.Contains(PeopleHeaderText.UngroupedSecondary, mac, StringComparison.Ordinal);
        Assert.Contains("\"No faces found\" : \"No people yet\"", mac, StringComparison.Ordinal);
        Assert.Contains("detected · not grouped yet", mac, StringComparison.Ordinal);
        Assert.Contains("still unnamed", mac, StringComparison.Ordinal);
    }

    [Fact]
    public void ThePageCentresItsEmptyStateInsteadOfPinningALineToTheFooter()
    {
        var xaml = ReadSource("Views", "People", "PeopleView.xaml");
        var code = ReadSource("Views", "People", "PeopleView.xaml.cs");
        Assert.Contains("<views:EmptyStateView x:Name=\"PeopleEmptyState\"", xaml, StringComparison.Ordinal);
        Assert.DoesNotContain("Grid.RowSpan=\"4\"", xaml, StringComparison.Ordinal);
        Assert.DoesNotContain("No people yet", code, StringComparison.Ordinal);
        Assert.Contains("PeopleContent.Resolve(", code, StringComparison.Ordinal);
        Assert.Contains("_modelMissing = FaceGroupingCard.ModelMissing(FaceGroupingController.State());", code, StringComparison.Ordinal);
    }

    [Fact]
    public void ClusterRowsSayWhetherAPersonHasAName()
    {
        using var connection = new SqliteConnection(":memory:", SqliteOpenMode.ReadWriteCreate);
        connection.Open();
        using var seed = connection.CreateCommand();
        seed.CommandText = """
            CREATE TABLE persons (id INTEGER PRIMARY KEY, name TEXT, title TEXT, first_name TEXT, middle_name TEXT,
                last_name TEXT, suffix TEXT, representative_face_id INTEGER, is_unknown INTEGER);
            CREATE TABLE files (id INTEGER PRIMARY KEY, kind TEXT, failed INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE face_prints (id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL, person_id INTEGER, face_quality REAL,
                excluded INTEGER DEFAULT 0, bbox TEXT, embedding_model TEXT, processing_version TEXT, source_revision TEXT);
            INSERT INTO persons (id, name, first_name, last_name, is_unknown) VALUES
                (1, NULL, NULL, NULL, 0), (2, 'Ada', NULL, NULL, 0), (3, NULL, NULL, 'Lovelace', 0), (4, NULL, NULL, NULL, 1), (5, '  ', NULL, NULL, 0);
            INSERT INTO files (id, kind, failed) VALUES (1, 'image', 0), (2, 'image', 0), (3, 'image', 0), (4, 'image', 0), (5, 'image', 0), (6, 'image', 1), (7, 'pdf', 0);
            INSERT INTO face_prints (id, file_id, person_id) VALUES (1, 1, 1), (2, 2, 2), (3, 3, 3), (4, 4, 4), (5, 5, 5), (6, 5, NULL);
            """;
        seed.ExecuteNonQuery();

        using var query = connection.CreateCommand();
        query.CommandText = PeopleViewModel.ClusterQuery(false);
        var named = new Dictionary<long, bool>();
        using (var reader = query.ExecuteReader())
        {
            while (reader.Read()) named[reader.GetInt64(0)] = reader.GetInt64(5) != 0;
        }
        Assert.False(named[1]);
        Assert.True(named[2]);
        Assert.True(named[3]);
        Assert.True(named[4]);
        Assert.False(named[5]);

        Assert.Equal(6L, Scalar(connection, PeopleViewModel.TotalFacesQuery));
        Assert.Equal(5L, Scalar(connection, PeopleViewModel.TotalImagesQuery));
    }

    private static long Scalar(SqliteConnection connection, string sql)
    {
        using var cmd = connection.CreateCommand();
        cmd.CommandText = sql;
        return Convert.ToInt64(cmd.ExecuteScalar());
    }

    private static string ReadSource(params string[] parts) =>
        File.ReadAllText(Path.Combine(FindRepoRoot(), "platforms", "windows", "src", "FileID.App", Path.Combine(parts)));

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
