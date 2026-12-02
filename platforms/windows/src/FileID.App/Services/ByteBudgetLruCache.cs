// Least-recently-used cache bounded by the summed byte size of its entries rather than their count.

namespace FileID.Services;

internal sealed class ByteBudgetLruCache<TKey, TValue>(long byteBudget) where TKey : notnull
{
    private readonly object _gate = new();
    private readonly Dictionary<TKey, LinkedListNode<Entry>> _index = new();
    private readonly LinkedList<Entry> _recency = new();
    private long _bytes;

    public long Bytes
    {
        get { lock (_gate) return _bytes; }
    }

    public int Count
    {
        get { lock (_gate) return _index.Count; }
    }

    public bool TryGet(TKey key, out TValue? value)
    {
        lock (_gate)
        {
            if (!_index.TryGetValue(key, out var node))
            {
                value = default;
                return false;
            }
            _recency.Remove(node);
            _recency.AddFirst(node);
            value = node.Value.Value;
            return true;
        }
    }

    /// <summary>Stores or replaces an entry, evicting the coldest ones until the budget holds. An entry larger than the whole budget is not stored.</summary>
    public void Set(TKey key, TValue value, long bytes)
    {
        lock (_gate)
        {
            if (_index.Remove(key, out var old))
            {
                _recency.Remove(old);
                _bytes -= old.Value.Bytes;
            }
            if (bytes > byteBudget) return;
            _index[key] = _recency.AddFirst(new Entry(key, value, bytes));
            _bytes += bytes;
            while (_bytes > byteBudget)
            {
                var coldest = _recency.Last!;
                _recency.RemoveLast();
                _index.Remove(coldest.Value.Key);
                _bytes -= coldest.Value.Bytes;
            }
        }
    }

    public void Clear()
    {
        lock (_gate)
        {
            _index.Clear();
            _recency.Clear();
            _bytes = 0;
        }
    }

    private readonly record struct Entry(TKey Key, TValue Value, long Bytes);
}
