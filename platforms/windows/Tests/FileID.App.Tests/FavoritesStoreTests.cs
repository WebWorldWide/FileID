using System;
using System.IO;
using FileID.Services;
using Xunit;

namespace FileID.App.Tests;

public sealed class FavoritesStoreTests
{
    [Fact]
    public void FavoritePersistsAndRequiresMatchingCatalogIdAndPath()
    {
        var directory = NewTempDirectory();
        try
        {
            var path = Path.Combine(directory, "favorites.json");
            var store = new FavoritesStore(path);
            store.SetFavorite(41, Path.Combine(directory, "photo.jpg"), true);

            var reloaded = new FavoritesStore(path);
            Assert.True(reloaded.IsFavorite(41, Path.Combine(directory, "photo.jpg")));
            Assert.False(reloaded.IsFavorite(42, Path.Combine(directory, "photo.jpg")));
            Assert.False(reloaded.IsFavorite(41, Path.Combine(directory, "reused-id.jpg")));
            Assert.Equal(1, reloaded.FavoriteCount);
        }
        finally { Directory.Delete(directory, recursive: true); }
    }

    [Fact]
    public void RenameUpdatesIdentityAndRemovingStaleIdDoesNotRemoveReplacement()
    {
        var directory = NewTempDirectory();
        try
        {
            var oldPath = Path.Combine(directory, "old.jpg");
            var newPath = Path.Combine(directory, "new.jpg");
            var reusedPath = Path.Combine(directory, "replacement.jpg");
            var favorites = new FavoriteSet();

            Assert.True(favorites.Set(7, oldPath, true));
            Assert.True(favorites.UpdatePath(7, oldPath, newPath));
            Assert.True(favorites.Contains(7, newPath));
            Assert.False(favorites.Contains(7, oldPath));
            Assert.False(favorites.Set(7, reusedPath, false));
            Assert.True(favorites.Contains(7, newPath));
        }
        finally { Directory.Delete(directory, recursive: true); }
    }

    [Fact]
    public void MalformedPersistenceIsPreservedWhenSaveCannotReadExistingFavorites()
    {
        var directory = NewTempDirectory();
        try
        {
            var path = Path.Combine(directory, "favorites.json");
            var existing = "{ not valid favorites";
            File.WriteAllText(path, existing);
            var store = new FavoritesStore(path);

            Assert.Throws<InvalidDataException>(() => store.SetFavorite(3, Path.Combine(directory, "photo.jpg"), true));
            Assert.Equal(existing, File.ReadAllText(path));
            Assert.False(store.IsFavorite(3, Path.Combine(directory, "photo.jpg")));
            Assert.NotNull(store.LastError);
        }
        finally { Directory.Delete(directory, recursive: true); }
    }

    [Fact]
    public void BulkSavePublishesOnceAndDoesNotPartiallyApplyInvalidPaths()
    {
        var directory = NewTempDirectory();
        try
        {
            var path = Path.Combine(directory, "favorites.json");
            var store = new FavoritesStore(path);
            int notifications = 0;
            store.Changed += (_, _) => notifications++;
            store.AddRange([new(1, Path.Combine(directory, "one.jpg")), new(2, Path.Combine(directory, "two.jpg"))]);
            Assert.Throws<ArgumentException>(() => store.AddRange([new(3, Path.Combine(directory, "three.jpg")), new(4, "bad\0path")]));
            Assert.Equal(1, notifications);
            Assert.Equal(2, store.FavoriteCount);
            Assert.Equal(2, new FavoritesStore(path).FavoriteCount);
        }
        finally { Directory.Delete(directory, recursive: true); }
    }

    private static string NewTempDirectory()
    {
        var path = Path.Combine(Path.GetTempPath(), "fileid-favorites-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(path);
        return path;
    }
}
