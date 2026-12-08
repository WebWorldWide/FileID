using System.Buffers;
using System.Runtime.InteropServices;
using System.Text;

namespace FileID.Sqlite;

internal static unsafe class Utf8
{
    internal const int StackLimit = 1024;

    internal static string Read(byte* text) =>
        text == null ? string.Empty : Marshal.PtrToStringUTF8((nint)text) ?? string.Empty;

    internal static string Read(byte* text, int byteCount) =>
        byteCount <= 0 || text == null ? string.Empty : Encoding.UTF8.GetString(text, byteCount);

    /// <summary>Encodes <paramref name="value"/> NUL-terminated into <paramref name="stack"/> when it fits, else into a pooled array the caller returns.</summary>
    internal static Span<byte> Encode(string value, Span<byte> stack, out byte[]? rented)
    {
        rented = null;
        var max = value.Length <= (stack.Length - 1) / 3 ? value.Length * 3 : Encoding.UTF8.GetByteCount(value);
        var buffer = max + 1 <= stack.Length ? stack : (rented = ArrayPool<byte>.Shared.Rent(max + 1));
        var written = Encoding.UTF8.GetBytes(value, buffer);
        buffer[written] = 0;
        return buffer[..(written + 1)];
    }

    internal static void Return(byte[]? rented)
    {
        if (rented is not null) ArrayPool<byte>.Shared.Return(rented);
    }

    /// <summary>True when only whitespace, comments and semicolons remain, which SQLite prepares to no statement.</summary>
    internal static bool IsBlankSql(byte* cursor, byte* end)
    {
        while (cursor < end)
        {
            var c = *cursor;
            if (c is 0)
            {
                return true;
            }
            if (c is (byte)' ' or (byte)'\t' or (byte)'\r' or (byte)'\n' or (byte)'\f' or (byte)'\v' or (byte)';')
            {
                cursor++;
            }
            else if (c == '-' && cursor + 1 < end && cursor[1] == '-')
            {
                while (cursor < end && *cursor != '\n') cursor++;
            }
            else if (c == '/' && cursor + 1 < end && cursor[1] == '*')
            {
                cursor += 2;
                while (cursor + 1 < end && !(cursor[0] == '*' && cursor[1] == '/')) cursor++;
                cursor += 2;
            }
            else
            {
                return false;
            }
        }
        return true;
    }
}
