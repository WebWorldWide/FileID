using System.Runtime.InteropServices;

namespace FileID.Sqlite;

internal static unsafe partial class NativeMethods
{
    internal const string Library = "e_sqlite3";

    internal const int SQLITE_OK = 0;
    internal const int SQLITE_BUSY = 5;
    internal const int SQLITE_LOCKED = 6;
    internal const int SQLITE_INTERRUPT = 9;
    internal const int SQLITE_MISUSE = 21;
    internal const int SQLITE_RANGE = 25;
    internal const int SQLITE_ROW = 100;
    internal const int SQLITE_DONE = 101;

    internal const int SQLITE_OPEN_READONLY = 0x00000001;
    internal const int SQLITE_OPEN_READWRITE = 0x00000002;
    internal const int SQLITE_OPEN_CREATE = 0x00000004;
    internal const int SQLITE_OPEN_NOMUTEX = 0x00008000;
    internal const int SQLITE_OPEN_PRIVATECACHE = 0x00040000;

    internal const uint SQLITE_PREPARE_PERSISTENT = 0x01;

    internal const int SQLITE_INTEGER = 1;
    internal const int SQLITE_FLOAT = 2;
    internal const int SQLITE_TEXT = 3;
    internal const int SQLITE_BLOB = 4;
    internal const int SQLITE_NULL = 5;

    internal static readonly nint SQLITE_TRANSIENT = -1;

    [LibraryImport(Library)]
    internal static partial byte* sqlite3_libversion();

    [LibraryImport(Library)]
    internal static partial int sqlite3_open_v2(byte* filename, out SqliteDatabaseHandle db, int flags, byte* vfs);

    [LibraryImport(Library)]
    internal static partial int sqlite3_close_v2(nint db);

    [LibraryImport(Library)]
    internal static partial byte* sqlite3_errmsg(nint db);

    [LibraryImport(Library)]
    internal static partial byte* sqlite3_errstr(int rc);

    [LibraryImport(Library)]
    internal static partial int sqlite3_extended_errcode(nint db);

    [LibraryImport(Library)]
    internal static partial int sqlite3_busy_timeout(nint db, int milliseconds);

    [LibraryImport(Library)]
    internal static partial void sqlite3_interrupt(nint db);

    [LibraryImport(Library)]
    internal static partial int sqlite3_get_autocommit(nint db);

    [LibraryImport(Library)]
    internal static partial int sqlite3_changes(nint db);

    [LibraryImport(Library)]
    internal static partial int sqlite3_prepare_v3(nint db, byte* sql, int byteCount, uint flags, out SqliteStatementHandle statement, out byte* tail);

    [LibraryImport(Library)]
    internal static partial int sqlite3_step(nint statement);

    [LibraryImport(Library)]
    internal static partial int sqlite3_reset(nint statement);

    [LibraryImport(Library)]
    internal static partial int sqlite3_clear_bindings(nint statement);

    [LibraryImport(Library)]
    internal static partial int sqlite3_finalize(nint statement);

    [LibraryImport(Library)]
    internal static partial int sqlite3_stmt_readonly(nint statement);

    [LibraryImport(Library)]
    internal static partial int sqlite3_bind_parameter_count(nint statement);

    [LibraryImport(Library)]
    internal static partial byte* sqlite3_bind_parameter_name(nint statement, int index);

    [LibraryImport(Library)]
    internal static partial int sqlite3_bind_int64(nint statement, int index, long value);

    [LibraryImport(Library)]
    internal static partial int sqlite3_bind_double(nint statement, int index, double value);

    [LibraryImport(Library)]
    internal static partial int sqlite3_bind_text(nint statement, int index, byte* value, int byteCount, nint destructor);

    [LibraryImport(Library)]
    internal static partial int sqlite3_bind_blob(nint statement, int index, byte* value, int byteCount, nint destructor);

    [LibraryImport(Library)]
    internal static partial int sqlite3_bind_zeroblob(nint statement, int index, int byteCount);

    [LibraryImport(Library)]
    internal static partial int sqlite3_bind_null(nint statement, int index);

    [LibraryImport(Library)]
    internal static partial int sqlite3_column_count(nint statement);

    [LibraryImport(Library)]
    internal static partial byte* sqlite3_column_name(nint statement, int index);

    [LibraryImport(Library)]
    internal static partial int sqlite3_column_type(nint statement, int index);

    [LibraryImport(Library)]
    internal static partial long sqlite3_column_int64(nint statement, int index);

    [LibraryImport(Library)]
    internal static partial double sqlite3_column_double(nint statement, int index);

    [LibraryImport(Library)]
    internal static partial byte* sqlite3_column_text(nint statement, int index);

    [LibraryImport(Library)]
    internal static partial byte* sqlite3_column_blob(nint statement, int index);

    [LibraryImport(Library)]
    internal static partial int sqlite3_column_bytes(nint statement, int index);
}
