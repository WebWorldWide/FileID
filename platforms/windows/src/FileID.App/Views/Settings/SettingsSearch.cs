namespace FileID.Views.Settings;

internal static class SettingsSearch
{
    internal static bool MatchesFilter(string query, string terms)
    {
        foreach (string word in query.Split(' ', StringSplitOptions.RemoveEmptyEntries))
        {
            if (!terms.Contains(word, StringComparison.OrdinalIgnoreCase)) return false;
        }
        return true;
    }
}
