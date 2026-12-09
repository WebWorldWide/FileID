using System.Text;
using Xunit;

namespace FileID.Sqlite.Tests;

public sealed class BindingAndReadingTests
{
    [Fact]
    public void LinkedLibraryHasTheFeaturesTheAppQueriesUse()
    {
        using var db = Db.Create(":memory:");
        Assert.Equal(1L, db.Scalar("SELECT sqlite_compileoption_used('ENABLE_FTS5')"));
        Assert.Equal("b", db.Scalar("SELECT json_extract('[\"a\",\"b\"]', '$[1]')"));
        Assert.Equal(2L, db.Scalar("SELECT COUNT(*) FROM json_each('[[1],[2]]')"));
        db.Exec("CREATE VIRTUAL TABLE t USING fts5(body); INSERT INTO t(rowid, body) VALUES (7, 'sunset over the harbour');");
        Assert.Equal(7L, db.Scalar("SELECT rowid FROM t WHERE t MATCH $m", ("$m", "\"harb\"*")));
        Assert.Matches(@"^3\.\d+\.\d+", SqliteConnection.NativeVersion);
    }

    [BundledSqliteFact]
    public void LinkedLibraryIsTheEnginesVendoredSqlite()
    {
        using var db = Db.Create(":memory:");
        Assert.Equal("3.54.1", db.Scalar("SELECT sqlite_version()"));
        Assert.Equal("3.54.1", SqliteConnection.NativeVersion);
        var options = new HashSet<string>();
        using (var command = db.CreateCommand())
        {
            command.CommandText = "PRAGMA compile_options";
            using var reader = command.ExecuteReader();
            while (reader.Read()) options.Add(reader.GetString(0));
        }
        HashSet<string> engineFlags =
        [
            "DEFAULT_FOREIGN_KEYS", "DEFAULT_MEMSTATUS=0", "ENABLE_API_ARMOR", "ENABLE_FTS5", "ENABLE_STAT4",
            "HAVE_ISNAN", "THREADSAFE=1", "USE_URI",
        ];
        Assert.Subset(options, engineFlags);
        string[] dropped =
        [
            "ENABLE_COLUMN_METADATA", "ENABLE_DBSTAT_VTAB", "ENABLE_FTS3", "ENABLE_FTS3_PARENTHESIS",
            "ENABLE_LOAD_EXTENSION", "ENABLE_RTREE", "SOUNDEX",
        ];
        Assert.Empty(options.Intersect(dropped));
        if (OperatingSystem.IsWindows())
        {
            Assert.Contains(options, option => option.StartsWith("COMPILER=msvc-", StringComparison.Ordinal));
        }
    }

    [Fact]
    public void BindsEveryValueKindAndPrefix()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = "SELECT $i, @l, :d, $s, $b, $t, $n, $o, typeof($n), typeof($o), $bare";
        command.Parameters.AddWithValue("$i", 42);
        command.Parameters.AddWithValue("@l", long.MinValue);
        command.Parameters.AddWithValue(":d", 0.1);
        command.Parameters.AddWithValue("$s", "text");
        command.Parameters.AddWithValue("$b", new byte[] { 1, 2, 3 });
        command.Parameters.AddWithValue("$t", true);
        command.Parameters.AddWithValue("$n", (string?)null);
        command.Parameters.AddWithValue("$o", DBNull.Value);
        command.Parameters.AddWithValue("bare", 5);
        using var reader = command.ExecuteReader();
        Assert.True(reader.Read());
        Assert.Equal(42, reader.GetInt32(0));
        Assert.Equal(long.MinValue, reader.GetInt64(1));
        Assert.Equal(0.1, reader.GetDouble(2));
        Assert.Equal("text", reader.GetString(3));
        Assert.Equal(new byte[] { 1, 2, 3 }, reader.GetBlob(4));
        Assert.Equal(1L, reader.GetValue(5));
        Assert.True(reader.IsDBNull(6));
        Assert.True(reader.IsDBNull(7));
        Assert.Equal("null", reader.GetString(8));
        Assert.Equal("null", reader.GetString(9));
        Assert.Equal(5L, reader.GetInt64(10));
        Assert.False(reader.Read());
        Assert.False(reader.Read());
    }

    [Fact]
    public void MissingParameterNamesEveryUnboundOne()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = "SELECT $a, $b, $c";
        command.Parameters.AddWithValue("$b", 1);
        command.Parameters.AddWithValue("$unused", 1);
        var error = Assert.Throws<InvalidOperationException>(() => command.ExecuteReader());
        Assert.Equal("Must add values for the following parameters: $a, $c", error.Message);
        command.Parameters.Clear();
        command.Parameters.AddWithValue("$a", 1);
        command.Parameters.AddWithValue("$b", 2);
        command.Parameters.AddWithValue("$c", 3);
        Assert.Equal(1L, command.ExecuteScalar());
    }

    [Fact]
    public void ManyParametersBindByName()
    {
        using var db = Db.Create(":memory:");
        db.Exec("CREATE TABLE f(id INTEGER PRIMARY KEY)");
        using (var insert = db.CreateCommand())
        {
            insert.CommandText = "INSERT INTO f(id) VALUES ($id)";
            for (var i = 1; i <= 600; i++)
            {
                insert.Parameters.Clear();
                insert.Parameters.AddWithValue("$id", i);
                Assert.Equal(1, insert.ExecuteNonQuery());
            }
        }
        using var command = db.CreateCommand();
        var names = new string[500];
        for (var i = 0; i < names.Length; i++)
        {
            names[i] = "$id" + i;
            command.Parameters.AddWithValue(names[i], i * 2L + 1);
        }
        command.CommandText = $"SELECT COUNT(*), SUM(id) FROM f WHERE id IN ({string.Join(",", names)})";
        using var reader = command.ExecuteReader();
        Assert.True(reader.Read());
        Assert.Equal(300, reader.GetInt32(0));
        Assert.Equal(90000L, reader.GetInt64(1));
    }

    [Fact]
    public void NullsReadLikeTheOldBinding()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = "SELECT NULL, 1";
        using var reader = command.ExecuteReader();
        Assert.Throws<InvalidOperationException>(() => reader.GetInt64(0));
        Assert.True(reader.Read());
        Assert.True(reader.IsDBNull(0));
        Assert.Same(DBNull.Value, reader.GetValue(0));
        Assert.Same(DBNull.Value, reader[0]);
        var error = Assert.Throws<InvalidOperationException>(() => reader.GetString(0));
        Assert.Equal("The data is NULL at ordinal 0. This method can't be called on NULL values. Check using IsDBNull before calling.", error.Message);
        Assert.Throws<InvalidOperationException>(() => reader.GetInt64(0));
        Assert.Throws<InvalidOperationException>(() => reader.GetDouble(0));
        Assert.Throws<ArgumentOutOfRangeException>(() => reader.GetInt64(2));
        Assert.Equal(2, reader.FieldCount);
        Assert.Equal("1", reader.GetName(1));

        Assert.Null(db.Scalar("SELECT 1 WHERE 0"));
        Assert.Same(DBNull.Value, db.Scalar("SELECT NULL"));
    }

    [Fact]
    public void ConversionsFollowSqliteRules()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = "SELECT 3000000000, '12', 2.5, 7";
        using var reader = command.ExecuteReader();
        Assert.True(reader.Read());
        Assert.Throws<OverflowException>(() => reader.GetInt32(0));
        Assert.Equal(12L, reader.GetInt64(1));
        Assert.Equal("2.5", reader.GetString(2));
        Assert.Equal(7.0, reader.GetDouble(3));
        Assert.IsType<long>(reader.GetValue(0));
        Assert.IsType<string>(reader.GetValue(1));
        Assert.IsType<double>(reader.GetValue(2));
    }

    [Fact]
    public void LargeAndEmptyBlobsRoundTrip()
    {
        using var db = Db.Create(":memory:");
        db.Exec("CREATE TABLE b(id INTEGER PRIMARY KEY, data BLOB, text TEXT)");
        var large = new byte[16 * 1024 * 1024 + 3];
        new Random(7).NextBytes(large);
        using (var insert = db.CreateCommand())
        {
            insert.CommandText = "INSERT INTO b(id, data, text) VALUES ($id, $data, $text)";
            insert.Parameters.AddWithValue("$id", 1);
            insert.Parameters.AddWithValue("$data", large);
            insert.Parameters.AddWithValue("$text", new string('x', 100_000));
            insert.ExecuteNonQuery();
            insert.Parameters.Clear();
            insert.Parameters.AddWithValue("$id", 2);
            insert.Parameters.AddWithValue("$data", Array.Empty<byte>());
            insert.Parameters.AddWithValue("$text", string.Empty);
            insert.ExecuteNonQuery();
        }
        using var command = db.CreateCommand();
        command.CommandText = "SELECT data, text, typeof(data), typeof(text) FROM b ORDER BY id";
        using var reader = command.ExecuteReader();
        Assert.True(reader.Read());
        Assert.True(reader.GetBlobSpan(0).SequenceEqual(large));
        Assert.Equal(large, (byte[])reader.GetValue(0));
        Assert.Equal(100_000, reader.GetString(1).Length);
        Assert.True(reader.Read());
        Assert.Equal("blob", reader.GetString(2));
        Assert.Equal("text", reader.GetString(3));
        Assert.Empty(reader.GetBlob(0));
        Assert.Equal(0, reader.GetBlobSpan(0).Length);
        Assert.Equal(string.Empty, reader.GetString(1));
        Assert.False(reader.IsDBNull(0));
        Assert.False(reader.IsDBNull(1));
    }

    [Theory]
    [InlineData("plain.jpg")]
    [InlineData("家族の写真/東京タワー.jpg")]
    [InlineData("😀🎉 party/👨‍👩‍👧 family.heic")]
    [InlineData("Ελληνικά/ünïcödé ñ.png")]
    [InlineData("Å combining (NFD).jpg")]
    [InlineData("한국어/파일.png")]
    public void Utf8TextRoundTripsByteForByte(string value)
    {
        using var db = Db.Create(":memory:");
        db.Exec("CREATE TABLE p(path TEXT)");
        using (var insert = db.CreateCommand())
        {
            insert.CommandText = "INSERT INTO p(path) VALUES ($p)";
            insert.Parameters.AddWithValue("$p", value);
            insert.ExecuteNonQuery();
        }
        Assert.Equal(value, db.Scalar("SELECT path FROM p"));
        Assert.Equal((long)Encoding.UTF8.GetByteCount(value), db.Scalar("SELECT length(CAST(path AS BLOB)) FROM p"));
        Assert.Equal(value, db.Scalar("SELECT path FROM p WHERE path LIKE $like", ("$like", "%" + value[^6..] + "%")));
    }

    [Fact]
    public void LongTextParametersUsePooledBuffers()
    {
        using var db = Db.Create(":memory:");
        var text = string.Concat(Enumerable.Repeat("日本語😀", 5000));
        Assert.Equal(text, db.Scalar("SELECT $t", ("$t", text)));
    }

    [Fact]
    public void ReaderBeforeReadAndAfterDisposeThrows()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = "SELECT 1";
        var reader = command.ExecuteReader();
        Assert.True(reader.HasRows);
        Assert.Throws<InvalidOperationException>(() => reader.GetInt64(0));
        reader.Dispose();
        Assert.Throws<ObjectDisposedException>(() => reader.Read());
        reader.Dispose();
    }
}
