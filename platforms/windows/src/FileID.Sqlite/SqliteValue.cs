namespace FileID.Sqlite;

internal readonly struct SqliteValue
{
    private readonly int _type;
    private readonly long _integer;
    private readonly double _real;
    private readonly object? _reference;

    private SqliteValue(int type, long integer, double real, object? reference)
    {
        _type = type;
        _integer = integer;
        _real = real;
        _reference = reference;
    }

    internal static SqliteValue FromInt64(long value) => new(NativeMethods.SQLITE_INTEGER, value, 0, null);

    internal static SqliteValue FromDouble(double value) => new(NativeMethods.SQLITE_FLOAT, 0, value, null);

    internal static SqliteValue FromText(string value) => new(NativeMethods.SQLITE_TEXT, 0, 0, value);

    internal static SqliteValue FromBlob(byte[] value) => new(NativeMethods.SQLITE_BLOB, 0, 0, value);

    internal static SqliteValue FromObject(object? value) => value switch
    {
        null or DBNull => default,
        long v => FromInt64(v),
        int v => FromInt64(v),
        short v => FromInt64(v),
        byte v => FromInt64(v),
        sbyte v => FromInt64(v),
        ushort v => FromInt64(v),
        uint v => FromInt64(v),
        bool v => FromInt64(v ? 1 : 0),
        double v => FromDouble(v),
        float v => FromDouble(v),
        string v => FromText(v),
        byte[] v => FromBlob(v),
        _ => throw new NotSupportedException($"FileID.Sqlite cannot bind a value of type {value.GetType()}."),
    };

    internal unsafe int Bind(nint statement, int index)
    {
        switch (_type)
        {
            case NativeMethods.SQLITE_INTEGER:
                return NativeMethods.sqlite3_bind_int64(statement, index, _integer);
            case NativeMethods.SQLITE_FLOAT:
                return NativeMethods.sqlite3_bind_double(statement, index, _real);
            case NativeMethods.SQLITE_TEXT:
                {
                    Span<byte> stack = stackalloc byte[Utf8.StackLimit];
                    var utf8 = Utf8.Encode((string)_reference!, stack, out var rented);
                    try
                    {
                        fixed (byte* text = utf8)
                        {
                            return NativeMethods.sqlite3_bind_text(statement, index, text, utf8.Length - 1, NativeMethods.SQLITE_TRANSIENT);
                        }
                    }
                    finally
                    {
                        Utf8.Return(rented);
                    }
                }
            case NativeMethods.SQLITE_BLOB:
                {
                    var blob = (byte[])_reference!;
                    if (blob.Length == 0)
                    {
                        return NativeMethods.sqlite3_bind_zeroblob(statement, index, 0);
                    }
                    fixed (byte* data = blob)
                    {
                        return NativeMethods.sqlite3_bind_blob(statement, index, data, blob.Length, NativeMethods.SQLITE_TRANSIENT);
                    }
                }
            default:
                return NativeMethods.sqlite3_bind_null(statement, index);
        }
    }
}
