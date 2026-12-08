namespace FileID.Sqlite;

/// <summary>Forward-only rows of one statement. Values read by ordinal; spans and strings stay valid until the next <see cref="Read"/>.</summary>
public sealed unsafe class SqliteDataReader : IDisposable
{
    private const int PendingFirstRow = 0;
    private const int OnRow = 1;
    private const int Done = 2;

    private readonly SqliteNativeConnection _native;
    private readonly SqliteStatement _statement;
    private readonly nint _stmt;
    private readonly bool _cacheable;
    private readonly CancellationToken _cancellationToken;
    private CancellationTokenRegistration _registration;
    private int _state;
    private bool _disposed;

    private SqliteDataReader(
        SqliteNativeConnection native,
        SqliteStatement statement,
        bool cacheable,
        CancellationTokenRegistration registration,
        CancellationToken cancellationToken)
    {
        _native = native;
        _statement = statement;
        _stmt = statement.Ptr;
        _cacheable = cacheable;
        _registration = registration;
        _cancellationToken = cancellationToken;
        FieldCount = statement.FieldCount;
        native.ActiveStatements++;
    }

    public int FieldCount { get; }

    public bool HasRows { get; private set; }

    public object this[int ordinal] => GetValue(ordinal);

    internal static SqliteDataReader Start(
        SqliteNativeConnection native,
        SqliteStatement statement,
        bool cacheable,
        CancellationTokenRegistration registration,
        int busyTimeoutMilliseconds,
        CancellationToken cancellationToken)
    {
        var reader = new SqliteDataReader(native, statement, cacheable, registration, cancellationToken);
        try
        {
            cancellationToken.ThrowIfCancellationRequested();
            var rc = SqliteCommand.StepFirst(reader._stmt, busyTimeoutMilliseconds, cancellationToken);
            if (rc == NativeMethods.SQLITE_ROW)
            {
                reader.HasRows = true;
                reader._state = PendingFirstRow;
            }
            else if (rc == NativeMethods.SQLITE_DONE)
            {
                reader._state = Done;
            }
            else
            {
                throw SqliteCommand.Failure(rc, native.Db, cancellationToken);
            }
            cancellationToken.ThrowIfCancellationRequested();
            return reader;
        }
        catch
        {
            reader.Dispose();
            throw;
        }
    }

    public bool Read()
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        switch (_state)
        {
            case PendingFirstRow:
                _state = OnRow;
                return true;
            case Done:
                return false;
        }
        var rc = NativeMethods.sqlite3_step(_stmt);
        if (rc == NativeMethods.SQLITE_ROW) return true;
        _state = Done;
        if (rc == NativeMethods.SQLITE_DONE) return false;
        throw SqliteCommand.Failure(rc, _native.Db, _cancellationToken);
    }

    public ValueTask<bool> ReadAsync(CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        return new(Read());
    }

    public bool IsDBNull(int ordinal) => TypeOf(ordinal) == NativeMethods.SQLITE_NULL;

    public long GetInt64(int ordinal)
    {
        RequireValue(ordinal);
        return NativeMethods.sqlite3_column_int64(_stmt, ordinal);
    }

    public int GetInt32(int ordinal) => checked((int)GetInt64(ordinal));

    public bool GetBoolean(int ordinal) => GetInt64(ordinal) != 0;

    public double GetDouble(int ordinal)
    {
        RequireValue(ordinal);
        return NativeMethods.sqlite3_column_double(_stmt, ordinal);
    }

    public string GetString(int ordinal)
    {
        RequireValue(ordinal);
        var text = NativeMethods.sqlite3_column_text(_stmt, ordinal);
        return Utf8.Read(text, NativeMethods.sqlite3_column_bytes(_stmt, ordinal));
    }

    /// <summary>A copy of the BLOB (or the bytes of a TEXT value).</summary>
    public byte[] GetBlob(int ordinal) => GetBlobSpan(ordinal).ToArray();

    /// <summary>The value's bytes without copying; valid until the next <see cref="Read"/> or <see cref="Dispose"/>.</summary>
    public ReadOnlySpan<byte> GetBlobSpan(int ordinal)
    {
        RequireValue(ordinal);
        var data = NativeMethods.sqlite3_column_blob(_stmt, ordinal);
        var length = NativeMethods.sqlite3_column_bytes(_stmt, ordinal);
        return data == null ? [] : new ReadOnlySpan<byte>(data, length);
    }

    /// <summary>long, double, string, byte[] or DBNull.Value, by the value's storage class.</summary>
    public object GetValue(int ordinal) => TypeOf(ordinal) switch
    {
        NativeMethods.SQLITE_INTEGER => NativeMethods.sqlite3_column_int64(_stmt, ordinal),
        NativeMethods.SQLITE_FLOAT => NativeMethods.sqlite3_column_double(_stmt, ordinal),
        NativeMethods.SQLITE_TEXT => GetString(ordinal),
        NativeMethods.SQLITE_BLOB => GetBlob(ordinal),
        _ => DBNull.Value,
    };

    public string GetName(int ordinal)
    {
        CheckOrdinal(ordinal);
        return Utf8.Read(NativeMethods.sqlite3_column_name(_stmt, ordinal));
    }

    public void Dispose()
    {
        if (_disposed) return;
        _disposed = true;
        _state = Done;
        // Unregister first: Dispose waits for a running interrupt callback, so no interrupt can land after the statement is handed back.
        _registration.Dispose();
        _native.ActiveStatements--;
        _native.Return(_statement, _cacheable);
    }

    private int TypeOf(int ordinal)
    {
        CheckOrdinal(ordinal);
        if (_state != OnRow) throw new InvalidOperationException("No data exists for the row/column.");
        return NativeMethods.sqlite3_column_type(_stmt, ordinal);
    }

    private void RequireValue(int ordinal)
    {
        if (TypeOf(ordinal) == NativeMethods.SQLITE_NULL)
        {
            throw new InvalidOperationException(
                $"The data is NULL at ordinal {ordinal}. This method can't be called on NULL values. Check using IsDBNull before calling.");
        }
    }

    private void CheckOrdinal(int ordinal)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        if ((uint)ordinal >= (uint)FieldCount) throw new ArgumentOutOfRangeException(nameof(ordinal), ordinal, null);
    }
}
