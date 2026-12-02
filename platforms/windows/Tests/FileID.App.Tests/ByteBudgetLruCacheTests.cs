// ByteBudgetLruCache backs ThumbnailService's decoded-bitmap cache: it must hold the byte budget, evict the coldest entry first, and never pin an entry that cannot fit.

using System.Threading.Tasks;
using FileID.Services;
using Xunit;

namespace FileID.App.Tests;

public class ByteBudgetLruCacheTests
{
    [Fact]
    public void StoresAndReturnsEntriesWithinTheBudget()
    {
        var cache = new ByteBudgetLruCache<string, string>(100);
        cache.Set("a", "A", 40);
        cache.Set("b", "B", 40);

        Assert.True(cache.TryGet("a", out var a));
        Assert.Equal("A", a);
        Assert.True(cache.TryGet("b", out var b));
        Assert.Equal("B", b);
        Assert.Equal(80, cache.Bytes);
        Assert.False(cache.TryGet("missing", out _));
    }

    [Fact]
    public void EvictsTheLeastRecentlyUsedEntryFirst()
    {
        var cache = new ByteBudgetLruCache<string, string>(100);
        cache.Set("a", "A", 40);
        cache.Set("b", "B", 40);
        Assert.True(cache.TryGet("a", out _));

        cache.Set("c", "C", 40);

        Assert.True(cache.TryGet("a", out _));
        Assert.False(cache.TryGet("b", out _));
        Assert.True(cache.TryGet("c", out _));
        Assert.Equal(80, cache.Bytes);
    }

    [Fact]
    public void EvictsSeveralColdEntriesToFitOneLargeEntry()
    {
        var cache = new ByteBudgetLruCache<string, string>(100);
        cache.Set("a", "A", 30);
        cache.Set("b", "B", 30);
        cache.Set("c", "C", 30);

        cache.Set("big", "BIG", 90);

        Assert.Equal(1, cache.Count);
        Assert.Equal(90, cache.Bytes);
        Assert.True(cache.TryGet("big", out _));
    }

    [Fact]
    public void ReplacingAKeyAdjustsTheByteTotalAndDoesNotDuplicate()
    {
        var cache = new ByteBudgetLruCache<string, string>(100);
        cache.Set("a", "old", 60);
        cache.Set("a", "new", 20);

        Assert.Equal(1, cache.Count);
        Assert.Equal(20, cache.Bytes);
        Assert.True(cache.TryGet("a", out var value));
        Assert.Equal("new", value);
    }

    [Fact]
    public void EntryLargerThanTheBudgetIsNotStoredAndDropsTheOldValue()
    {
        var cache = new ByteBudgetLruCache<string, string>(100);
        cache.Set("a", "small", 10);

        cache.Set("a", "huge", 101);

        Assert.Equal(0, cache.Count);
        Assert.Equal(0, cache.Bytes);
        Assert.False(cache.TryGet("a", out _));
    }

    [Fact]
    public void ClearEmptiesTheCache()
    {
        var cache = new ByteBudgetLruCache<string, string>(100);
        cache.Set("a", "A", 10);

        cache.Clear();

        Assert.Equal(0, cache.Count);
        Assert.Equal(0, cache.Bytes);
        Assert.False(cache.TryGet("a", out _));
    }

    [Fact]
    public async Task ConcurrentUseKeepsTheBudgetAndTheIndexConsistent()
    {
        var cache = new ByteBudgetLruCache<int, int>(1_000);
        var workers = new Task[8];
        for (var w = 0; w < workers.Length; w++)
        {
            var seed = w;
            workers[w] = Task.Run(() =>
            {
                for (var i = 0; i < 20_000; i++)
                {
                    var key = (i * 31 + seed) % 500;
                    cache.Set(key, key, 1 + key % 50);
                    cache.TryGet((key + 7) % 500, out _);
                }
            });
        }
        await Task.WhenAll(workers);

        Assert.InRange(cache.Bytes, 0, 1_000);
        var counted = 0;
        for (var key = 0; key < 500; key++)
            if (cache.TryGet(key, out var value)) { Assert.Equal(key, value); counted++; }
        Assert.Equal(cache.Count, counted);
    }
}
