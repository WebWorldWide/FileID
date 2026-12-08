namespace FileID.Sqlite;

public enum SqliteOpenMode
{
    ReadOnly,
    ReadWrite,
    ReadWriteCreate,
}

/// <summary>A connection to one SQLite file. Not thread-safe: one caller at a time, as with every ADO.NET connection.</summary>
public sealed unsafe class SqliteConnection : IDisposable, IAsyncDisposable
{
    /// <summary>How long a statement waits on a locked database before SQLITE_BUSY, matching the 30 s command timeout the app had before.</summary>
    public const int DefaultBusyTimeoutMilliseconds = 30_000;

    private const string Memory = ":memory:";

    private readonly SqliteOpenMode _mode;
    private readonly bool _pooling;
    private SqliteNativeConnection? _native;
    private int _busyTimeout = DefaultBusyTimeoutMilliseconds;

    public SqliteConnection(string dataSource, SqliteOpenMode mode = SqliteOpenMode.ReadOnly, bool pooling = true)
    {
        ArgumentException.ThrowIfNullOrEmpty(dataSource);
        DataSource = dataSource;
        _mode = mode;
        _pooling = pooling && mode == SqliteOpenMode.ReadOnly && dataSource != Memory;
    }

    public string DataSource { get; }

    public bool IsOpen => _native is not null;

    /// <summary>The linked SQLite library version, for example "3.53.3".</summary>
    public static string NativeVersion => Utf8.Read(NativeMethods.sqlite3_libversion());

    public int BusyTimeoutMilliseconds
    {
        get => _busyTimeout;
        set
        {
            ArgumentOutOfRangeException.ThrowIfNegative(value);
            _busyTimeout = value;
            if (_native is not null) _ = NativeMethods.sqlite3_busy_timeout(_native.Db, value);
        }
    }

    internal SqliteNativeConnection Native => _native ?? throw new InvalidOperationException("The connection is not open.");

    public static SqliteConnection OpenReadOnly(string path, bool pooling = true)
    {
        var connection = new SqliteConnection(path, SqliteOpenMode.ReadOnly, pooling);
        try
        {
            connection.Open();
            return connection;
        }
        catch
        {
            connection.Dispose();
            throw;
        }
    }

    /// <summary>Closes every idle pooled handle so the database files can be deleted or replaced.</summary>
    public static void ClearAllPools() => SqlitePool.Clear();

    public void Open()
    {
        if (_native is not null) return;
        var path = DataSource == Memory ? Memory : Path.GetFullPath(DataSource);
        var poolKey = _pooling ? path : null;
        var native = poolKey is null ? null : SqlitePool.Rent(poolKey);
        native ??= OpenNative(path, _mode, poolKey);
        _ = NativeMethods.sqlite3_busy_timeout(native.Db, _busyTimeout);
        _native = native;
    }

    public Task OpenAsync(CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        Open();
        return Task.CompletedTask;
    }

    public SqliteCommand CreateCommand() => new(this);

    /// <summary>Stops the statement running on this connection; safe to call from any thread.</summary>
    public void Interrupt() => _native?.Handle.Interrupt();

    public void Dispose()
    {
        var native = _native;
        if (native is null) return;
        _native = null;
        if (native.PoolKey is not null) SqlitePool.Return(native);
        else native.Dispose();
    }

    public ValueTask DisposeAsync()
    {
        Dispose();
        return ValueTask.CompletedTask;
    }

    private static SqliteNativeConnection OpenNative(string path, SqliteOpenMode mode, string? poolKey)
    {
        var flags = NativeMethods.SQLITE_OPEN_PRIVATECACHE | mode switch
        {
            SqliteOpenMode.ReadOnly => NativeMethods.SQLITE_OPEN_READONLY,
            SqliteOpenMode.ReadWrite => NativeMethods.SQLITE_OPEN_READWRITE,
            _ => NativeMethods.SQLITE_OPEN_READWRITE | NativeMethods.SQLITE_OPEN_CREATE,
        };
        Span<byte> stack = stackalloc byte[Utf8.StackLimit];
        var utf8 = Utf8.Encode(path, stack, out var rented);
        SqliteDatabaseHandle handle;
        int rc;
        try
        {
            fixed (byte* name = utf8)
            {
                rc = NativeMethods.sqlite3_open_v2(name, out handle, flags, null);
            }
        }
        finally
        {
            Utf8.Return(rented);
        }
        if (rc != NativeMethods.SQLITE_OK)
        {
            var error = SqliteException.FromDatabase(rc, handle.IsInvalid ? 0 : handle.DangerousGetHandle());
            handle.Dispose();
            throw error;
        }
        return new SqliteNativeConnection(handle, poolKey);
    }
}
