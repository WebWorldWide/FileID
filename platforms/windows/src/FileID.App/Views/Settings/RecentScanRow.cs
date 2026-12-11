using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace FileID.Views.Settings;

/// <summary>One Settings ▸ Recent scans row: the headline, then what the scan saw and what it left out.</summary>
internal static class RecentScanRow
{
    public static UIElement Build(string headline, string? skippedJson)
    {
        var row = new StackPanel { Spacing = 2 };
        row.Children.Add(new TextBlock { Text = headline });
        foreach (var line in new[] { RecentScanText.SeenText(skippedJson), RecentScanText.SkippedText(skippedJson) })
        {
            if (line is null) continue;
            row.Children.Add(new TextBlock
            {
                Text = line,
                Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
                Foreground = (Brush)Application.Current.Resources["TextFillColorTertiaryBrush"],
                TextWrapping = TextWrapping.Wrap,
                Margin = new Thickness(12, 0, 0, 0),
            });
        }
        return row;
    }
}
