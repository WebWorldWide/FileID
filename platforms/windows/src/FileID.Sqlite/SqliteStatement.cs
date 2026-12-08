namespace FileID.Sqlite;

internal sealed unsafe class SqliteStatement : IDisposable
{
    private readonly SqliteStatementHandle _handle;
    private string?[]? _parameterNames;

    internal SqliteStatement(SqliteStatementHandle handle, string sql)
    {
        _handle = handle;
        Ptr = handle.DangerousGetHandle();
        Sql = sql;
        FieldCount = NativeMethods.sqlite3_column_count(Ptr);
        ParameterCount = NativeMethods.sqlite3_bind_parameter_count(Ptr);
    }

    // Raw pointer for the hot path; the owning SqliteNativeConnection keeps the handle alive while it is in use.
    internal nint Ptr { get; }

    internal string Sql { get; }

    internal int FieldCount { get; }

    internal int ParameterCount { get; }

    internal long LastUsed { get; set; }

    internal string? ParameterName(int index)
    {
        _parameterNames ??= new string?[ParameterCount + 1];
        return _parameterNames[index] ??= NativeMethods.sqlite3_bind_parameter_name(Ptr, index) is var name && name != null
            ? Utf8.Read(name)
            : null;
    }

    internal void ResetForReuse()
    {
        _ = NativeMethods.sqlite3_reset(Ptr);
        if (ParameterCount > 0) _ = NativeMethods.sqlite3_clear_bindings(Ptr);
    }

    public void Dispose() => _handle.Dispose();
}
