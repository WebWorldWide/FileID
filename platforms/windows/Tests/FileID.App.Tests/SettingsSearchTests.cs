using FileID.Views.Settings;
using Xunit;

namespace FileID.App.Tests;

public sealed class SettingsSearchTests
{
    [Theory]
    [InlineData("  SIZE  text ", "General appearance text size", true)]
    [InlineData("gPu", "Performance graphics GPU", true)]
    [InlineData("gpu tags", "Performance graphics GPU", false)]
    [InlineData("scan hist", "Storage recent scans history", true)]
    [InlineData("cpu", "Storage recent scans history", false)]
    public void AllWordsMustMatchWithinOneSettingsGroup(string query, string terms, bool expected)
        => Assert.Equal(expected, SettingsSearch.MatchesFilter(query, terms));
}
