using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;

namespace FileID.Services;

internal sealed class FavoritesStore
{
    private static readonly Lazy<FavoritesStore> Shared = new(() => new FavoritesStore(Path.Combine(AppPaths.Root, "favorites.json")));
    private readonly object _gate = new();
    private readonly string _path;
    private FavoriteSet _favorites;

    internal static FavoritesStore Instance => Shared.Value;
    internal event EventHandler? Changed;
    internal string? LastError { get; private set; }
    internal int FavoriteCount { get { lock (_gate) return _favorites.Count; } }

    internal FavoritesStore(string path)
    {
        _path = path;
        _favorites = FavoriteSet.Load(path);
        LastError = _favorites.LoadError;
    }

    internal IReadOnlyList<FavoriteRecord> Snapshot()
    {
        lock (_gate) return _favorites.Snapshot();
    }

    internal bool IsFavorite(long fileId, string path)
    {
        lock (_gate) return _favorites.Contains(fileId, path);
    }

    internal void SetFavorite(long fileId, string path, bool isFavorite)
        => Apply(set => set.Set(fileId, path, isFavorite));

    internal void AddRange(IEnumerable<FavoriteRecord> records)
        => Apply(set =>
        {
            bool changed = false;
            foreach (var record in records) changed |= set.Set(record.FileId, record.Path, true);
            return changed;
        });

    internal void ToggleFavorite(long fileId, string path)
        => Apply(set => set.Set(fileId, path, !set.Contains(fileId, path)));

    internal void UpdatePath(long fileId, string oldPath, string newPath)
        => Apply(set => set.UpdatePath(fileId, oldPath, newPath));

    private void Apply(Func<FavoriteSet, bool> update)
    {
        lock (_gate)
        {
            var next = _favorites.Clone();
            if (!update(next)) return;
            try
            {
                next.Save(_path);
                _favorites = next;
                LastError = null;
            }
            catch (Exception ex) when (ex is IOException or InvalidDataException or UnauthorizedAccessException)
            {
                LastError = ex.Message;
                throw;
            }
        }
        Changed?.Invoke(this, EventArgs.Empty);
    }
}

internal sealed record FavoriteRecord(long FileId, string Path);

internal sealed class FavoriteSet
{
    private readonly Dictionary<long, string> _paths = new();
    private static readonly JsonSerializerOptions JsonOptions = new() { WriteIndented = true };
    private bool _writeBlocked;
    internal string? LoadError { get; private set; }

    internal int Count => _paths.Count;

    internal static FavoriteSet Load(string path)
    {
        try
        {
            var records = JsonSerializer.Deserialize<List<FavoriteRecord>>(File.ReadAllText(path)) ?? throw new JsonException("Expected a favorites list.");
            var set = new FavoriteSet();
            foreach (var record in records)
            {
                if (record is null || record.FileId <= 0 || string.IsNullOrWhiteSpace(record.Path))
                    throw new JsonException("Invalid favorite.");
                set._paths[record.FileId] = Normalize(record.Path);
            }
            return set;
        }
        catch (FileNotFoundException) { return new FavoriteSet(); }
        catch (DirectoryNotFoundException) { return new FavoriteSet(); }
        catch (Exception ex) when (ex is JsonException or ArgumentException or NotSupportedException or IOException or UnauthorizedAccessException)
        {
            var unavailable = new FavoriteSet { _writeBlocked = true, LoadError = ex.Message };
            return unavailable;
        }
    }

    internal IReadOnlyList<FavoriteRecord> Snapshot()
        => _paths.Select(pair => new FavoriteRecord(pair.Key, pair.Value)).ToArray();

    internal FavoriteSet Clone()
    {
        var clone = new FavoriteSet { _writeBlocked = _writeBlocked, LoadError = LoadError };
        foreach (var pair in _paths) clone._paths.Add(pair.Key, pair.Value);
        return clone;
    }

    internal bool Contains(long fileId, string path)
        => _paths.TryGetValue(fileId, out var existing) && SamePath(existing, path);

    internal bool Set(long fileId, string path, bool isFavorite)
    {
        if (fileId <= 0 || string.IsNullOrWhiteSpace(path)) return false;
        var normalized = Normalize(path);
        if (isFavorite)
        {
            if (_paths.TryGetValue(fileId, out var old) && SamePath(old, normalized)) return false;
            // A catalog may reuse an ID after reset. Keep one identity per ID and require both ID and path to match on reads.
            _paths[fileId] = normalized;
            return true;
        }
        if (!Contains(fileId, normalized)) return false;
        _paths.Remove(fileId);
        return true;
    }

    internal bool UpdatePath(long fileId, string oldPath, string newPath)
    {
        if (string.IsNullOrWhiteSpace(newPath) || !Contains(fileId, oldPath)) return false;
        var normalized = Normalize(newPath);
        if (SamePath(_paths[fileId], normalized)) return false;
        _paths[fileId] = normalized;
        return true;
    }

    internal void Save(string path)
    {
        if (_writeBlocked)
            throw new InvalidDataException("Favorites could not be read, so this save was blocked to preserve the existing file.");
        var directory = Path.GetDirectoryName(path);
        if (!string.IsNullOrEmpty(directory)) Directory.CreateDirectory(directory);
        var temp = path + ".tmp";
        try
        {
            File.WriteAllText(temp, JsonSerializer.Serialize(Snapshot(), JsonOptions));
            File.Move(temp, path, overwrite: true);
        }
        finally
        {
            try { if (File.Exists(temp)) File.Delete(temp); } catch { }
        }
    }

    internal static string Normalize(string path)
    {
        var full = Path.GetFullPath(path.Trim());
        return Path.TrimEndingDirectorySeparator(full);
    }

    private static bool SamePath(string a, string b)
        => string.Equals(a, Normalize(b), StringComparison.OrdinalIgnoreCase);
}
