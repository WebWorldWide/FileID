using System.Diagnostics;

namespace FileID.Sqlite;

/// <summary>One open sqlite3 handle and its prepared-statement cache; outlives a <see cref="SqliteConnection"/> when pooled.</summary>
internal sealed class SqliteNativeConnection : IDisposable
{
    internal const int MaxCachedStatements = 32;

    private readonly Dictionary<string, SqliteStatement> _statements = new(StringComparer.Ordinal);
    private long _clock;

    internal SqliteNativeConnection(SqliteDatabaseHandle handle, string? poolKey)
    {
        Handle = handle;
        Db = handle.DangerousGetHandle();
        PoolKey = poolKey;
    }

    internal SqliteDatabaseHandle Handle { get; }

    internal nint Db { get; }

    internal string? PoolKey { get; }

    internal long IdleSince { get; set; }

    internal int ActiveStatements { get; set; }

    internal int CachedStatementCount => _statements.Count;

    internal bool IsReusable => ActiveStatements == 0 && NativeMethods.sqlite3_get_autocommit(Db) != 0;

    internal SqliteStatement? TakeCached(string sql)
    {
        if (_statements.Remove(sql, out var statement))
        {
            statement.LastUsed = ++_clock;
            return statement;
        }
        return null;
    }

    internal void Return(SqliteStatement statement, bool cacheable)
    {
        statement.ResetForReuse();
        if (!cacheable || _statements.ContainsKey(statement.Sql))
        {
            statement.Dispose();
            return;
        }
        if (_statements.Count >= MaxCachedStatements)
        {
            SqliteStatement? oldest = null;
            foreach (var candidate in _statements.Values)
            {
                if (oldest is null || candidate.LastUsed < oldest.LastUsed) oldest = candidate;
            }
            _statements.Remove(oldest!.Sql);
            oldest.Dispose();
        }
        statement.LastUsed = ++_clock;
        _statements.Add(statement.Sql, statement);
    }

    public void Dispose()
    {
        foreach (var statement in _statements.Values)
        {
            statement.Dispose();
        }
        _statements.Clear();
        Handle.Dispose();
    }
}

/// <summary>Idle read-only handles keyed by file, so short-lived connections skip open, schema parse and statement preparation.</summary>
internal static class SqlitePool
{
    internal const int MaxIdlePerDatabase = 8;
    internal static readonly long IdleLifetime = Stopwatch.Frequency * 120;

    private static readonly Dictionary<string, Stack<SqliteNativeConnection>> s_idle = new(StringComparer.Ordinal);
    private static readonly Lock s_lock = new();

    internal static SqliteNativeConnection? Rent(string key)
    {
        List<SqliteNativeConnection>? expired;
        SqliteNativeConnection? found = null;
        var now = Stopwatch.GetTimestamp();
        lock (s_lock)
        {
            expired = TakeExpiredLocked(now);
            if (s_idle.TryGetValue(key, out var stack))
            {
                stack.TryPop(out found);
            }
        }
        DisposeAll(expired);
        return found;
    }

    internal static void Return(SqliteNativeConnection connection)
    {
        List<SqliteNativeConnection>? expired;
        var now = Stopwatch.GetTimestamp();
        var pooled = false;
        if (connection.IsReusable)
        {
            connection.IdleSince = now;
            lock (s_lock)
            {
                expired = TakeExpiredLocked(now);
                if (!s_idle.TryGetValue(connection.PoolKey!, out var stack))
                {
                    stack = new Stack<SqliteNativeConnection>();
                    s_idle.Add(connection.PoolKey!, stack);
                }
                if (stack.Count < MaxIdlePerDatabase)
                {
                    stack.Push(connection);
                    pooled = true;
                }
            }
            DisposeAll(expired);
        }
        if (!pooled) connection.Dispose();
    }

    internal static int IdleCount
    {
        get
        {
            lock (s_lock)
            {
                var count = 0;
                foreach (var stack in s_idle.Values) count += stack.Count;
                return count;
            }
        }
    }

    internal static void Clear()
    {
        var all = new List<SqliteNativeConnection>();
        lock (s_lock)
        {
            foreach (var stack in s_idle.Values) all.AddRange(stack);
            s_idle.Clear();
        }
        DisposeAll(all);
    }

    private static List<SqliteNativeConnection>? TakeExpiredLocked(long now)
    {
        List<SqliteNativeConnection>? expired = null;
        foreach (var stack in s_idle.Values)
        {
            var anyExpired = false;
            foreach (var connection in stack)
            {
                if (now - connection.IdleSince >= IdleLifetime)
                {
                    anyExpired = true;
                    break;
                }
            }
            if (!anyExpired) continue;
            var keep = new List<SqliteNativeConnection>(stack.Count);
            foreach (var connection in stack)
            {
                if (now - connection.IdleSince >= IdleLifetime) (expired ??= []).Add(connection);
                else keep.Add(connection);
            }
            stack.Clear();
            for (var i = keep.Count - 1; i >= 0; i--) stack.Push(keep[i]);
        }
        return expired;
    }

    private static void DisposeAll(List<SqliteNativeConnection>? connections)
    {
        if (connections is null) return;
        foreach (var connection in connections) connection.Dispose();
    }
}
