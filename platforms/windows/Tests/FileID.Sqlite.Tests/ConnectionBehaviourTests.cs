using System.Diagnostics;
using Xunit;

namespace FileID.Sqlite.Tests;

public sealed class ConnectionBehaviourTests
{
    private const string Endless = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT COUNT(*) FROM c";

    [Fact]
    public void ReadOnlyConnectionsRefuseWrites()
    {
        using var dir = new TempDirectory();
        var path = dir.File("catalog.sqlite");
        using (var writer = Db.Create(path))
        {
            writer.Exec("PRAGMA journal_mode = WAL; CREATE TABLE files(id INTEGER PRIMARY KEY, path TEXT); INSERT INTO files(path) VALUES ('a');");
        }
        using var reader = SqliteConnection.OpenReadOnly(path);
        foreach (var sql in new[] { "INSERT INTO files(path) VALUES ('b')", "CREATE TABLE x(y)", "DELETE FROM files", "PRAGMA user_version = 3" })
        {
            var error = Assert.Throws<SqliteException>(() => reader.Exec(sql));
            Assert.Equal(8, error.SqliteErrorCode);
        }
        Assert.Equal(1L, reader.Scalar("SELECT COUNT(*) FROM files"));
    }

    [Fact]
    public void MissingFileFailsWithCantOpen()
    {
        using var dir = new TempDirectory();
        var error = Assert.Throws<SqliteException>(() => SqliteConnection.OpenReadOnly(dir.File("missing.sqlite")));
        Assert.Equal(14, error.SqliteErrorCode);
        Assert.StartsWith("SQLite Error 14: '", error.Message, StringComparison.Ordinal);
        Assert.False(File.Exists(dir.File("missing.sqlite")));
    }

    [Fact]
    public void NotADatabaseAndSyntaxErrorsCarryTheirCodes()
    {
        using var dir = new TempDirectory();
        var junk = dir.File("junk.sqlite");
        File.WriteAllBytes(junk, Enumerable.Repeat((byte)0x5A, 8192).ToArray());
        using (var connection = SqliteConnection.OpenReadOnly(junk, pooling: false))
        {
            Assert.Equal(26, Assert.Throws<SqliteException>(() => connection.Scalar("SELECT COUNT(*) FROM sqlite_master")).SqliteErrorCode);
        }
        using var db = Db.Create(":memory:");
        var syntax = Assert.Throws<SqliteException>(() => db.Exec("SELEC 1"));
        Assert.Equal(1, syntax.SqliteErrorCode);
        Assert.Equal("SQLite Error 1: 'near \"SELEC\": syntax error'.", syntax.Message);
        Assert.Equal(1, Assert.Throws<SqliteException>(() => db.Scalar("SELECT * FROM nope")).SqliteErrorCode);
    }

    [Fact]
    public void WalReaderSeesOnlyCommittedRows()
    {
        using var dir = new TempDirectory();
        var path = dir.File("wal.sqlite");
        using var writer = Db.Create(path);
        writer.Exec("PRAGMA journal_mode = WAL; CREATE TABLE t(v); INSERT INTO t VALUES (1);");
        using var reader = SqliteConnection.OpenReadOnly(path);
        writer.Exec("BEGIN; INSERT INTO t VALUES (2);");
        Assert.Equal(1L, reader.Scalar("SELECT COUNT(*) FROM t"));
        writer.Exec("COMMIT;");
        Assert.Equal(2L, reader.Scalar("SELECT COUNT(*) FROM t"));
    }

    [Fact]
    public void CancellationInterruptsARunningStatement()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = Endless;
        using var cts = new CancellationTokenSource(TimeSpan.FromMilliseconds(100));
        var watch = Stopwatch.StartNew();
        Assert.ThrowsAny<OperationCanceledException>(() => command.ExecuteScalar(cts.Token));
        Assert.True(watch.Elapsed < TimeSpan.FromSeconds(5), $"interrupt took {watch.Elapsed}");
        Assert.Equal(1L, db.Scalar("SELECT 1"));
    }

    [Fact]
    public async Task CancellationInterruptsBetweenAndDuringRows()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT x FROM c";
        using var cts = new CancellationTokenSource();
        using var reader = await command.ExecuteReaderAsync(cts.Token);
        Assert.True(await reader.ReadAsync(cts.Token));
        cts.Cancel();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(async () => await reader.ReadAsync(cts.Token));
        Assert.ThrowsAny<OperationCanceledException>(() =>
        {
            while (reader.Read())
            {
            }
        });
    }

    [Fact]
    public void ExplicitInterruptReportsSqliteInterrupt()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = Endless;
        using var timer = new Timer(_ => db.Interrupt(), null, 100, Timeout.Infinite);
        Assert.Equal(9, Assert.Throws<SqliteException>(() => command.ExecuteScalar()).SqliteErrorCode);
    }

    [Fact]
    public void CancelledTokenNeverReachesTheDatabase()
    {
        using var db = Db.Create(":memory:");
        using var command = db.CreateCommand();
        command.CommandText = "SELECT 1";
        Assert.Throws<OperationCanceledException>(() => command.ExecuteReader(new CancellationToken(true)));
        Assert.Equal(1L, command.ExecuteScalar());
    }

    [Fact]
    public void LateCancellationDoesNotLeakIntoThePooledConnection()
    {
        using var dir = new TempDirectory();
        var path = dir.File("pool.sqlite");
        using (var writer = Db.Create(path)) writer.Exec("CREATE TABLE t(v); INSERT INTO t VALUES (1);");
        using var cts = new CancellationTokenSource();
        using (var connection = SqliteConnection.OpenReadOnly(path))
        {
            using var command = connection.CreateCommand();
            command.CommandText = "SELECT v FROM t";
            using var reader = command.ExecuteReader(cts.Token);
            Assert.True(reader.Read());
        }
        cts.Cancel();
        using var again = SqliteConnection.OpenReadOnly(path);
        Assert.Equal(1L, again.Scalar("SELECT v FROM t"));
    }

    [Fact]
    public void BusyTimeoutWaitsThenFailsWithBusy()
    {
        using var dir = new TempDirectory();
        var path = dir.File("busy.sqlite");
        using var writer = Db.Create(path);
        writer.Exec("CREATE TABLE t(v); INSERT INTO t VALUES (1); BEGIN EXCLUSIVE; INSERT INTO t VALUES (2);");
        using var reader = SqliteConnection.OpenReadOnly(path, pooling: false);
        reader.BusyTimeoutMilliseconds = 300;
        var watch = Stopwatch.StartNew();
        var error = Assert.Throws<SqliteException>(() => reader.Scalar("SELECT COUNT(*) FROM t"));
        Assert.Equal(5, error.SqliteErrorCode);
        Assert.InRange(watch.ElapsedMilliseconds, 250, 10_000);
        writer.Exec("ROLLBACK");
    }

    [Fact]
    public async Task BusyTimeoutRidesOutAShortLock()
    {
        using var dir = new TempDirectory();
        var path = dir.File("busy-short.sqlite");
        using var writer = Db.Create(path);
        writer.Exec("CREATE TABLE t(v); INSERT INTO t VALUES (1); BEGIN EXCLUSIVE; INSERT INTO t VALUES (2);");
        using var reader = SqliteConnection.OpenReadOnly(path, pooling: false);
        Assert.Equal(SqliteConnection.DefaultBusyTimeoutMilliseconds, reader.BusyTimeoutMilliseconds);
        var read = Task.Run(() => reader.Scalar("SELECT COUNT(*) FROM t"));
        await Task.Delay(300);
        writer.Exec("COMMIT");
        Assert.Equal(2L, await read.WaitAsync(TimeSpan.FromSeconds(20)));
    }

    [Fact]
    public void PoolReusesHandlesAndClearReleasesTheFile()
    {
        using var dir = new TempDirectory();
        var path = dir.File("pooled.sqlite");
        using (var writer = Db.Create(path)) writer.Exec("PRAGMA journal_mode = WAL; CREATE TABLE t(v); INSERT INTO t VALUES (1);");
        SqliteConnection.ClearAllPools();
        nint first;
        using (var connection = SqliteConnection.OpenReadOnly(path))
        {
            first = connection.Native.Db;
            Assert.Equal(1L, connection.Scalar("SELECT v FROM t"));
        }
        Assert.Equal(1, SqlitePool.IdleCount);
        using (var connection = SqliteConnection.OpenReadOnly(path))
        {
            Assert.Equal(first, connection.Native.Db);
            Assert.Equal(1, connection.Native.CachedStatementCount);
            Assert.Equal(1L, connection.Scalar("SELECT v FROM t"));
        }
        using (var unpooled = SqliteConnection.OpenReadOnly(path, pooling: false))
        {
            Assert.NotEqual(first, unpooled.Native.Db);
        }
        Assert.Equal(1, SqlitePool.IdleCount);
        SqliteConnection.ClearAllPools();
        Assert.Equal(0, SqlitePool.IdleCount);
        foreach (var file in Directory.GetFiles(dir.Path)) File.Delete(file);
        Assert.Empty(Directory.GetFiles(dir.Path));
    }

    [Fact]
    public void ConnectionWithAnOpenReaderIsNotPooled()
    {
        using var dir = new TempDirectory();
        var path = dir.File("leak.sqlite");
        using (var writer = Db.Create(path)) writer.Exec("CREATE TABLE t(v); INSERT INTO t VALUES (1), (2);");
        SqliteConnection.ClearAllPools();
        var connection = SqliteConnection.OpenReadOnly(path);
        var command = connection.CreateCommand();
        command.CommandText = "SELECT v FROM t";
        var reader = command.ExecuteReader();
        Assert.True(reader.Read());
        connection.Dispose();
        Assert.Equal(0, SqlitePool.IdleCount);
        reader.Dispose();
    }

    [Fact]
    public void StatementCacheReusesPreparedStatements()
    {
        using var db = Db.Create(":memory:");
        db.Exec("CREATE TABLE t(v)");
        for (var i = 0; i < 100; i++)
        {
            using var insert = db.CreateCommand();
            insert.CommandText = "INSERT INTO t(v) VALUES ($v)";
            insert.Parameters.AddWithValue("$v", i);
            Assert.Equal(1, insert.ExecuteNonQuery());
        }
        Assert.Equal(2, db.Native.CachedStatementCount);
        for (var i = 0; i < SqliteNativeConnection.MaxCachedStatements + 10; i++)
        {
            Assert.Equal((long)i, db.Scalar($"SELECT {i}"));
        }
        Assert.Equal(SqliteNativeConnection.MaxCachedStatements, db.Native.CachedStatementCount);
        Assert.Equal(4950L, db.Scalar("SELECT SUM(v) FROM t"));
    }

    [Fact]
    public void TwoReadersOfTheSameSqlDoNotShareAStatement()
    {
        using var db = Db.Create(":memory:");
        db.Exec("CREATE TABLE t(v); INSERT INTO t VALUES (1), (2), (3);");
        using var a = db.CreateCommand();
        a.CommandText = "SELECT v FROM t ORDER BY v";
        using var b = db.CreateCommand();
        b.CommandText = a.CommandText;
        using var first = a.ExecuteReader();
        using var second = b.ExecuteReader();
        Assert.True(first.Read());
        Assert.True(second.Read());
        Assert.True(second.Read());
        Assert.Equal(1L, first.GetInt64(0));
        Assert.Equal(2L, second.GetInt64(0));
    }

    [Fact]
    public void MultiStatementTextRunsInOrder()
    {
        using var db = Db.Create(":memory:");
        Assert.Equal(3, db.Exec("""
            CREATE TABLE a(x); -- comment
            /* block */ INSERT INTO a VALUES (1), (2);
            INSERT INTO a SELECT x + 10 FROM a WHERE x = 1;
            """));
        Assert.Equal(-1, db.Exec("SELECT 1"));
        using var command = db.CreateCommand();
        command.CommandText = "CREATE TABLE b(y); INSERT INTO b VALUES (5); SELECT y FROM b;";
        using var reader = command.ExecuteReader();
        Assert.True(reader.Read());
        Assert.Equal(5L, reader.GetInt64(0));
        Assert.Equal(-1, db.Exec("  -- nothing \n ;"));
        using var blank = db.CreateCommand();
        blank.CommandText = " ; ";
        Assert.Throws<InvalidOperationException>(() => blank.ExecuteReader());
    }

    [Fact]
    public void ConcurrentReadersOnSeparateConnections()
    {
        using var dir = new TempDirectory();
        var path = dir.File("concurrent.sqlite");
        using (var writer = Db.Create(path))
        {
            writer.Exec("PRAGMA journal_mode = WAL; CREATE TABLE t(v INTEGER); WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 10000) INSERT INTO t SELECT x FROM c;");
        }
        Parallel.For(0, 64, new ParallelOptions { MaxDegreeOfParallelism = 8 }, _ =>
        {
            using var connection = SqliteConnection.OpenReadOnly(path);
            Assert.Equal(50005000L, connection.Scalar("SELECT SUM(v) FROM t"));
        });
        Assert.InRange(SqlitePool.IdleCount, 1, SqlitePool.MaxIdlePerDatabase);
    }

    [Fact]
    public void Utf8DatabasePathsOpen()
    {
        using var dir = new TempDirectory("写真 😀 Ünï");
        var path = dir.File("目录 🎉.sqlite");
        using (var writer = Db.Create(path)) writer.Exec("CREATE TABLE t(v); INSERT INTO t VALUES ('ok');");
        Assert.True(File.Exists(path));
        using var reader = SqliteConnection.OpenReadOnly(path);
        Assert.Equal("ok", reader.Scalar("SELECT v FROM t"));
    }
}
