namespace FileID.Sqlite;

public sealed class SqliteException : Exception
{
    public SqliteException()
    {
    }

    public SqliteException(string message)
        : base(message)
    {
    }

    public SqliteException(string message, Exception innerException)
        : base(message, innerException)
    {
    }

    public SqliteException(string message, int errorCode, int extendedErrorCode)
        : base(message)
    {
        SqliteErrorCode = errorCode;
        SqliteExtendedErrorCode = extendedErrorCode;
    }

    /// <summary>The primary result code (SQLITE_BUSY = 5, SQLITE_CORRUPT = 11, ...).</summary>
    public int SqliteErrorCode { get; }

    public int SqliteExtendedErrorCode { get; }

    internal static unsafe SqliteException FromDatabase(int rc, nint db)
    {
        var message = db != 0 ? Utf8.Read(NativeMethods.sqlite3_errmsg(db)) : Utf8.Read(NativeMethods.sqlite3_errstr(rc));
        var extended = db != 0 ? NativeMethods.sqlite3_extended_errcode(db) : rc;
        return new SqliteException($"SQLite Error {rc}: '{message}'.", rc, extended);
    }
}
