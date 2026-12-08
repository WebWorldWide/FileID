using System.Text;

namespace FileID.Sqlite;

/// <summary>Named parameter values; typed overloads bind without boxing.</summary>
public sealed class SqliteParameters
{
    private const int LinearLookupLimit = 8;

    private readonly List<KeyValuePair<string, SqliteValue>> _items = [];
    private Dictionary<string, int>? _index;

    internal SqliteParameters()
    {
    }

    public int Count => _items.Count;

    public void AddWithValue(string name, long value) => Add(name, SqliteValue.FromInt64(value));

    public void AddWithValue(string name, bool value) => Add(name, SqliteValue.FromInt64(value ? 1 : 0));

    public void AddWithValue(string name, double value) => Add(name, SqliteValue.FromDouble(value));

    public void AddWithValue(string name, string? value) => Add(name, value is null ? default : SqliteValue.FromText(value));

    public void AddWithValue(string name, byte[]? value) => Add(name, value is null ? default : SqliteValue.FromBlob(value));

    public void AddWithValue(string name, object? value) => Add(name, SqliteValue.FromObject(value));

    public void Clear()
    {
        _items.Clear();
        _index = null;
    }

    private void Add(string name, SqliteValue value)
    {
        ArgumentException.ThrowIfNullOrEmpty(name);
        _items.Add(new(name, value));
        _index = null;
    }

    internal unsafe void Bind(SqliteStatement statement, nint db)
    {
        StringBuilder? missing = null;
        for (var i = 1; i <= statement.ParameterCount; i++)
        {
            var name = statement.ParameterName(i);
            if (name is null || !TryFind(name, out var value))
            {
                missing ??= new StringBuilder();
                if (missing.Length > 0) missing.Append(", ");
                missing.Append(name ?? "?" + i.ToString(System.Globalization.CultureInfo.InvariantCulture));
                continue;
            }
            var rc = value.Bind(statement.Ptr, i);
            if (rc != NativeMethods.SQLITE_OK)
            {
                throw SqliteException.FromDatabase(rc, db);
            }
        }
        if (missing is not null)
        {
            throw new InvalidOperationException($"Must add values for the following parameters: {missing}");
        }
    }

    // SQL names carry their prefix ($id, @id, :id); a value added without one matches any prefix.
    private bool TryFind(string sqlName, out SqliteValue value)
    {
        if (_items.Count > LinearLookupLimit)
        {
            _index ??= BuildIndex();
            if (_index.TryGetValue(sqlName, out var at) || _index.TryGetValue(sqlName[1..], out at))
            {
                value = _items[at].Value;
                return true;
            }
            value = default;
            return false;
        }
        foreach (var item in _items)
        {
            if (string.Equals(item.Key, sqlName, StringComparison.Ordinal))
            {
                value = item.Value;
                return true;
            }
        }
        foreach (var item in _items)
        {
            if (item.Key.Length == sqlName.Length - 1 && sqlName.AsSpan(1).SequenceEqual(item.Key))
            {
                value = item.Value;
                return true;
            }
        }
        value = default;
        return false;
    }

    private Dictionary<string, int> BuildIndex()
    {
        var index = new Dictionary<string, int>(_items.Count, StringComparer.Ordinal);
        for (var i = 0; i < _items.Count; i++)
        {
            index.TryAdd(_items[i].Key, i);
        }
        return index;
    }
}
