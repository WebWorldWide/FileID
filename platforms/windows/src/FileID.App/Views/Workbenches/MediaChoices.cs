using FileID.IpcSchema;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace FileID.Views.Workbenches;

/// <summary>Up to six real catalog items. Choosing a thumbnail never opens or changes a file.</summary>
internal sealed class MediaChoices : Grid
{
    public MediaChoices()
    {
        ColumnSpacing = RowSpacing = 8;
        Visibility = Visibility.Collapsed;
    }

    internal static async Task<CatalogHit[]> RecentAsync(LibraryScope? scope, CancellationToken ct)
    {
        try
        {
            return await Task.Run(async () =>
            {
                using var store = new ReadStore(AppPaths.DbPath) { Scope = scope };
                await store.OpenAsync(ct).ConfigureAwait(false);
                var rows = await store.RecentAsync(20, ct).ConfigureAwait(false);
                return rows.Select(r => new CatalogHit(r.Id, r.Path, r.Kind, "", null, null, null)).ToArray();
            }, ct);
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested) { return []; }
    }

    internal void Show(IEnumerable<CatalogHit> hits, Action<CatalogHit> choose, CancellationToken ct)
    {
        Children.Clear();
        ColumnDefinitions.Clear();
        RowDefinitions.Clear();
        var media = hits.Where(h => h.Kind is "image" or "video").DistinctBy(h => h.FileID).Take(6).ToArray();
        Visibility = media.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
        var columns = Math.Min(media.Length, media.Length == 4 ? 2 : 3);
        for (int i = 0; i < columns; i++) ColumnDefinitions.Add(new ColumnDefinition());
        for (int i = 0; i < media.Length; i++)
        {
            if (i % columns == 0) RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            var hit = media[i];
            var name = HitPresentation.FileName(hit.Path);
            var picture = new Image { Height = media.Length == 1 ? 260 : 126, Stretch = Stretch.UniformToFill };
            var caption = new TextBlock
            {
                Text = name, FontSize = 12, Margin = new Thickness(8, 6, 8, 6),
                TextTrimming = TextTrimming.CharacterEllipsis, MaxLines = 1,
            };
            var button = new Button
            {
                Padding = new Thickness(0), MinWidth = 0, CornerRadius = new CornerRadius(8),
                HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Content = new StackPanel { Children = { picture, caption } },
            };
            AutomationProperties.SetName(button, name);
            ToolTipService.SetToolTip(button, name);
            button.Click += (_, _) => DebugLog.SafeRun("MediaChoices.Choose", () => choose(hit));
            SetRow(button, i / columns);
            SetColumn(button, i % columns);
            Children.Add(button);
            _ = LoadAsync(picture, hit.Path, ct);
        }
    }

    internal static async Task LoadAsync(Image target, string path, CancellationToken ct)
    {
        try
        {
            target.Tag = path;
            var bitmap = await ThumbnailService.Shared.RequestAsync(path, null, ct);
            if (ct.IsCancellationRequested || !Equals(target.Tag, path)) return;
            target.Source = bitmap;
            target.Visibility = bitmap is null ? Visibility.Collapsed : Visibility.Visible;
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested) { }
        catch (Exception ex)
        {
            DebugLog.Warn($"MediaChoices: thumbnail unavailable ({ex.GetType().Name})");
            if (Equals(target.Tag, path)) target.Visibility = Visibility.Collapsed;
        }
    }
}
