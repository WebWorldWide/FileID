using System.Diagnostics;

namespace FileID.Sqlite;

public sealed unsafe class SqliteCommand : IDisposable
{
    private const int BusyRetryMilliseconds = 150;

    internal SqliteCommand(SqliteConnection connection)
    {
        Connection = connection;
    }

    public SqliteConnection Connection { get; }

    public string CommandText { get; set; } = string.Empty;

    public SqliteParameters Parameters { get; } = new();

    /// <summary>Runs the statement to its first row. Cancelling <paramref name="cancellationToken"/> interrupts the statement mid-step.</summary>
    public SqliteDataReader ExecuteReader(CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        var native = Connection.Native;
        var registration = Register(cancellationToken);
        SqliteStatement? statement;
        bool single;
        try
        {
            var changes = -1;
            statement = Prepare(native, cancellationToken, ref changes, out single)
                ?? throw new InvalidOperationException("CommandText does not contain a SQL statement.");
        }
        catch
        {
            registration.Dispose();
            throw;
        }
        return SqliteDataReader.Start(native, statement, single, registration, Connection.BusyTimeoutMilliseconds, cancellationToken);
    }

    public ValueTask<SqliteDataReader> ExecuteReaderAsync(CancellationToken cancellationToken = default) =>
        new(ExecuteReader(cancellationToken));

    /// <summary>Rows changed by the write statements in CommandText, or -1 when it holds none.</summary>
    public int ExecuteNonQuery(CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        var native = Connection.Native;
        using var registration = Register(cancellationToken);
        var changes = -1;
        var statement = Prepare(native, cancellationToken, ref changes, out var single);
        if (statement is null) return changes;
        try
        {
            RunToCompletion(native, statement, cancellationToken, ref changes);
        }
        finally
        {
            native.Return(statement, single);
        }
        return changes;
    }

    public ValueTask<int> ExecuteNonQueryAsync(CancellationToken cancellationToken = default) =>
        new(ExecuteNonQuery(cancellationToken));

    /// <summary>The first column of the first row; null when there is no row, DBNull.Value when the value is NULL.</summary>
    public object? ExecuteScalar(CancellationToken cancellationToken = default)
    {
        using var reader = ExecuteReader(cancellationToken);
        return reader.Read() && reader.FieldCount > 0 ? reader.GetValue(0) : null;
    }

    public ValueTask<object?> ExecuteScalarAsync(CancellationToken cancellationToken = default) =>
        new(ExecuteScalar(cancellationToken));

    public void Dispose()
    {
    }

    internal static Exception Failure(int rc, nint db, CancellationToken cancellationToken) =>
        rc == NativeMethods.SQLITE_INTERRUPT && cancellationToken.IsCancellationRequested
            ? new OperationCanceledException(cancellationToken)
            : SqliteException.FromDatabase(rc, db);

    // The busy handler waits out SQLITE_BUSY; this also retries a first step that reports BUSY or LOCKED without consulting it, as the previous binding did.
    internal static int StepFirst(nint statement, int busyTimeoutMilliseconds, CancellationToken cancellationToken)
    {
        var started = Stopwatch.GetTimestamp();
        var rc = NativeMethods.sqlite3_step(statement);
        while (IsBusy(rc)
            && !cancellationToken.IsCancellationRequested
            && Stopwatch.GetElapsedTime(started).TotalMilliseconds < busyTimeoutMilliseconds)
        {
            _ = NativeMethods.sqlite3_reset(statement);
            Thread.Sleep(BusyRetryMilliseconds);
            rc = NativeMethods.sqlite3_step(statement);
        }
        return rc;
    }

    private static bool IsBusy(int rc) => (rc & 0xFF) is NativeMethods.SQLITE_BUSY or NativeMethods.SQLITE_LOCKED;

    private CancellationTokenRegistration Register(CancellationToken cancellationToken) =>
        cancellationToken.CanBeCanceled
            ? cancellationToken.UnsafeRegister(static state => ((SqliteConnection)state!).Interrupt(), Connection)
            : default;

    private void RunToCompletion(SqliteNativeConnection native, SqliteStatement statement, CancellationToken cancellationToken, ref int changes)
    {
        var rc = StepFirst(statement.Ptr, Connection.BusyTimeoutMilliseconds, cancellationToken);
        while (rc == NativeMethods.SQLITE_ROW)
        {
            rc = NativeMethods.sqlite3_step(statement.Ptr);
        }
        if (rc != NativeMethods.SQLITE_DONE)
        {
            throw Failure(rc, native.Db, cancellationToken);
        }
        if (NativeMethods.sqlite3_stmt_readonly(statement.Ptr) == 0)
        {
            changes = Math.Max(changes, 0) + NativeMethods.sqlite3_changes(native.Db);
        }
    }

    /// <summary>Returns the last statement of CommandText bound and unstepped; every earlier statement runs to completion first, so later ones may depend on them.</summary>
    private SqliteStatement? Prepare(SqliteNativeConnection native, CancellationToken cancellationToken, ref int changes, out bool single)
    {
        var cached = native.TakeCached(CommandText);
        if (cached is not null)
        {
            single = true;
            BindOrReturn(native, cached, cacheable: true);
            return cached;
        }

        Span<byte> stack = stackalloc byte[Utf8.StackLimit];
        var utf8 = Utf8.Encode(CommandText, stack, out var rented);
        try
        {
            fixed (byte* sql = utf8)
            {
                var cursor = sql;
                var end = sql + utf8.Length - 1;
                var count = 0;
                while (!Utf8.IsBlankSql(cursor, end))
                {
                    var before = cursor;
                    var statement = PrepareOne(native, cursor, (int)(end - cursor), out cursor, cancellationToken);
                    if (statement is null)
                    {
                        if (cursor == before) break;
                        continue;
                    }
                    count++;
                    if (Utf8.IsBlankSql(cursor, end))
                    {
                        single = count == 1;
                        BindOrReturn(native, statement, single);
                        return statement;
                    }
                    try
                    {
                        Parameters.Bind(statement, native.Db);
                        RunToCompletion(native, statement, cancellationToken, ref changes);
                    }
                    finally
                    {
                        statement.Dispose();
                    }
                }
                single = false;
                return null;
            }
        }
        finally
        {
            Utf8.Return(rented);
        }
    }

    private void BindOrReturn(SqliteNativeConnection native, SqliteStatement statement, bool cacheable)
    {
        try
        {
            Parameters.Bind(statement, native.Db);
        }
        catch
        {
            native.Return(statement, cacheable);
            throw;
        }
    }

    private SqliteStatement? PrepareOne(SqliteNativeConnection native, byte* sql, int byteCount, out byte* tail, CancellationToken cancellationToken)
    {
        var started = Stopwatch.GetTimestamp();
        while (true)
        {
            var rc = NativeMethods.sqlite3_prepare_v3(native.Db, sql, byteCount, NativeMethods.SQLITE_PREPARE_PERSISTENT, out var handle, out tail);
            if (rc == NativeMethods.SQLITE_OK)
            {
                if (handle.IsInvalid)
                {
                    handle.Dispose();
                    return null;
                }
                return new SqliteStatement(handle, CommandText);
            }
            handle.Dispose();
            if (!IsBusy(rc)
                || cancellationToken.IsCancellationRequested
                || Stopwatch.GetElapsedTime(started).TotalMilliseconds >= Connection.BusyTimeoutMilliseconds)
            {
                throw Failure(rc, native.Db, cancellationToken);
            }
            Thread.Sleep(BusyRetryMilliseconds);
        }
    }
}
