using FileID.IpcSchema;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace FileID.Views.Workbenches;

/// <summary>Reflow the existing controls without reloading previews or replacing focused controls.</summary>
internal class AdaptiveTiles : Grid
{
    private readonly int _limit;
    private readonly double _minWidth;
    public AdaptiveTiles(int limit, double minWidth)
    {
        _limit = limit;
        _minWidth = minWidth;
        SizeChanged += (_, e) =>
        {
            if (e.NewSize.Width != e.PreviousSize.Width) ArrangeItems();
        };
    }

    internal void ArrangeItems()
    {
        int count = Children.Count;
        double width = Math.Max(0, ActualWidth - Padding.Left - Padding.Right);
        int capacity = Math.Max(1, (int)((width + ColumnSpacing) / (_minWidth + ColumnSpacing)));
        int columns = Math.Min(Math.Min(capacity, _limit), count);
        if (columns == 3 && count == 4) columns = 2;
        int rows = columns == 0 ? 0 : (count + columns - 1) / columns;
        if (columns != ColumnDefinitions.Count || rows != RowDefinitions.Count)
        {
            ColumnDefinitions.Clear();
            RowDefinitions.Clear();
            for (int i = 0; i < columns; i++) ColumnDefinitions.Add(new ColumnDefinition());
            for (int i = 0; i < rows; i++) RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        }
        for (int i = 0; i < count; i++)
        {
            var item = (FrameworkElement)Children[i];
            SetRow(item, i / columns);
            SetColumn(item, i % columns);
        }
        if (columns > 0) OnTileWidth((width - (columns - 1) * ColumnSpacing) / columns);
    }

    protected virtual void OnTileWidth(double width) { }
}

internal sealed class MediaChoices : AdaptiveTiles
{
    private readonly List<Image> _pictures = [];

    protected override void OnTileWidth(double width)
    {
        double height = Math.Clamp(width * 0.64, 108, _pictures.Count == 1 ? 300 : 178);
        foreach (var image in _pictures) image.Height = height;
    }

    public MediaChoices() : base(4, 162)
    {
        ColumnSpacing = RowSpacing = 12;
        Visibility = Visibility.Collapsed;
    }

    internal static async Task<CatalogHit[]> RecentAsync(LibraryScope? scope, CancellationToken ct, bool mediaOnly = false)
    {
        try
        {
            return await Task.Run(async () =>
            {
                using var store = new ReadStore(AppPaths.DbPath) { Scope = scope };
                await store.OpenAsync(ct).ConfigureAwait(false);
                var rows = await store.RecentAsync(20, ct, mediaOnly: mediaOnly).ConfigureAwait(false);
                return rows.Select(r => new CatalogHit(r.Id, r.Path, r.Kind, "", null, null, null)).ToArray();
            }, ct);
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested) { return []; }
    }

    internal void Show(IEnumerable<CatalogHit> hits, Action<CatalogHit> choose, CancellationToken ct)
    {
        Children.Clear();
        _pictures.Clear();
        var media = hits.Where(h => h.Kind is "image" or "video").DistinctBy(h => h.FileID).Take(12).ToArray();
        Visibility = media.Length == 0 ? Visibility.Collapsed : Visibility.Visible;
        for (int i = 0; i < media.Length; i++)
        {
            var hit = media[i];
            var name = HitPresentation.FileName(hit.Path);
            var picture = new Image { Stretch = Stretch.UniformToFill };
            _pictures.Add(picture);
            var caption = new TextBlock
            {
                Text = name, FontSize = 13, Margin = new Thickness(10, 7, 10, 8),
                TextTrimming = TextTrimming.CharacterEllipsis, MaxLines = 1,
            };
            var button = new Button
            {
                Padding = new Thickness(0), MinWidth = 0, CornerRadius = new CornerRadius(10),
                HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
                Content = new StackPanel { Children = { picture, caption } },
            };
            AutomationProperties.SetName(button, name);
            ToolTipService.SetToolTip(button, name);
            button.Click += (_, _) => DebugLog.SafeRun("MediaChoices.Choose", () => choose(hit));
            Children.Add(button);
            _ = LoadAsync(picture, hit.Path, ct);
        }
        ArrangeItems();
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
