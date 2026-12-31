// SidebarTabList code-behind. Builds the area switcher and every page row
// once (stable containers), then only toggles visibility, text and brushes as AppViewModel / EngineClient change.

using System.ComponentModel;
using FileID.IpcSchema;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace FileID.Views.Sidebar;

public sealed partial class SidebarTabList : UserControl
{
    private sealed record PageRow(SidebarTab Tab, Button Button, TextBlock Label, TextBlock Badge);

    private readonly Dictionary<string, PageRow> _rows = new();
    private bool _compact;
    private int _catalogFiles;
    private bool _isLoaded;
    private bool _counting;
    private bool _countAgain;

    // Cached at ctor (UI thread): selection and badge syncs fire on every tab switch and on the ~10 Hz scan progress stream.
    private readonly Brush _gold;
    private readonly Brush _ai;
    private readonly Brush _text1;
    private readonly Brush _text2;
    private readonly Brush _text3;
    private readonly Brush _navSelected;
    private readonly Brush _transparent;
    private readonly FontFamily? _bodyFont;

    public SidebarTabList()
    {
        InitializeComponent();
        _gold = ThemeHelper.GetBrushSafe("GoldBrush");
        _ai = ThemeHelper.GetBrushSafe("AiBrush");
        _text1 = ThemeHelper.GetBrushSafe("Text1Brush");
        _text2 = ThemeHelper.GetBrushSafe("Text2Brush");
        _text3 = ThemeHelper.GetBrushSafe("Text3Brush");
        _navSelected = ThemeHelper.GetBrushSafe("NavSelectedBrush");
        _transparent = new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        try { _bodyFont = Application.Current.Resources["BodyFontFamily"] as FontFamily; }
        catch (Exception ex) { DebugLog.Warn("SidebarTabList: BodyFontFamily unavailable: " + ex.Message); }

        BuildRows();

        Loaded += OnLoaded;
        Unloaded += OnUnloaded;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        _isLoaded = true;
        _counting = false;
        _countAgain = false;
        AppViewModel.Instance.PropertyChanged -= OnAppViewModelChanged;
        AppViewModel.Instance.PropertyChanged += OnAppViewModelChanged;
        EngineClient.Instance.PropertyChanged -= OnEngineChanged;
        EngineClient.Instance.PropertyChanged += OnEngineChanged;
        FavoritesStore.Instance.Changed -= OnFavoritesChanged;
        FavoritesStore.Instance.Changed += OnFavoritesChanged;
        SyncSelection();
        SyncBadges();
        RefreshCatalogCount();
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _isLoaded = false;
        FavoritesStore.Instance.Changed -= OnFavoritesChanged;
        AppViewModel.Instance.PropertyChanged -= OnAppViewModelChanged;
        EngineClient.Instance.PropertyChanged -= OnEngineChanged;
    }

    internal void FitHeight(double height)
    {
        // Base density on the whole sidebar so collapsing it never moves the page rows.
        double rowHeight = height >= 704 ? 40 : height >= 652 ? 36 : 34;
        SectionsHost.Spacing = height >= 704 ? 8 : 4;
        foreach (var row in _rows.Values) row.Button.MinHeight = rowHeight;
    }

    internal void SetCompact(bool compact)
    {
        _compact = compact;
        foreach (var group in SectionsHost.Children.OfType<StackPanel>())
        {
            if (group.Children[0] is TextBlock heading)
            {
                heading.Opacity = compact ? 0 : 1;
                heading.IsHitTestVisible = !compact;
            }
        }
        foreach (var row in _rows.Values)
        {
            row.Button.Padding = new Thickness(compact ? 8 : 10, 0, compact ? 8 : 10, 0);
            row.Label.Visibility = compact ? Visibility.Collapsed : Visibility.Visible;
            if (row.Button.Content is Grid content) content.ColumnSpacing = compact ? 0 : 12;
            var hint = row.Tab.ShortcutNumber > 0 ? $" (Ctrl+{row.Tab.ShortcutNumber})" : string.Empty;
            ToolTipService.SetToolTip(row.Button, $"{(compact ? row.Tab.Label : row.Tab.Summary)}{hint}");
        }
        SyncBadges();
    }

    private void BuildRows()
    {
        foreach (var area in SidebarTab.Areas)
        {
            var tabs = SidebarTab.InArea(area);
            if (tabs.Count == 0) continue;

            var section = CreateSection(area);
            foreach (var tab in tabs) AddRow(section, tab);
            SectionsHost.Children.Add(section);
        }

        var settings = new StackPanel();
        AddRow(settings, SidebarTab.Settings);
        SectionsHost.Children.Add(settings);
    }

    private StackPanel CreateSection(string title)
    {
        var label = new TextBlock
        {
            Text = title.ToUpperInvariant(),
            FontSize = 12,
            CharacterSpacing = 120,
            FontWeight = Microsoft.UI.Text.FontWeights.SemiBold,
            Foreground = _text2,
            Margin = new Thickness(12, 0, 0, 4),
        };
        if (_bodyFont is not null) label.FontFamily = _bodyFont;
        AutomationProperties.SetHeadingLevel(label, Microsoft.UI.Xaml.Automation.Peers.AutomationHeadingLevel.Level2);
        var section = new StackPanel { Spacing = 0 };
        section.Children.Add(label);
        return section;
    }

    private void AddRow(Panel host, SidebarTab tab)
    {
        var mark = tab.Id switch
        {
            "cleanup" => "duplicates",
            "deepanalyze" => "describe",
            "restructure" => "organize",
            _ => tab.Id,
        };
        var icon = new Image
        {
            Source = new Microsoft.UI.Xaml.Media.Imaging.SvgImageSource(new Uri($"ms-appx:///Assets/Navigation/{mark}.svg")),
            Width = 24,
            Height = 24,
            VerticalAlignment = VerticalAlignment.Center,
            IsHitTestVisible = false,
        };
        AutomationProperties.SetAccessibilityView(icon, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        var label = new TextBlock
        {
            Text = tab.Label,
            FontSize = 15,
            FontWeight = Microsoft.UI.Text.FontWeights.Medium,
            TextTrimming = TextTrimming.CharacterEllipsis,
            VerticalAlignment = VerticalAlignment.Center,
        };
        var badge = new TextBlock
        {
            FontSize = 11.5,
            FontWeight = Microsoft.UI.Text.FontWeights.Medium,
            VerticalAlignment = VerticalAlignment.Center,
            Visibility = Visibility.Collapsed,
        };
        if (_bodyFont is not null)
        {
            label.FontFamily = _bodyFont;
            badge.FontFamily = _bodyFont;
        }

        var content = new Grid { ColumnSpacing = 12 };
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Grid.SetColumn(label, 1);
        Grid.SetColumn(badge, 2);
        content.Children.Add(icon);
        content.Children.Add(label);
        content.Children.Add(badge);

        var button = new Button
        {
            Style = ThemeHelper.GetStyleSafe("ShellNavRowStyle")!,
            Content = content,
            Background = _transparent,
            MinHeight = 40,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Tag = tab.Id,
        };
        var shortcutHint = tab.ShortcutNumber > 0 ? $" (Ctrl+{tab.ShortcutNumber})" : string.Empty;
        ToolTipService.SetToolTip(button, $"{tab.Summary}{shortcutHint}");
        AutomationProperties.SetName(button, $"{tab.Label} page");
        AutomationProperties.SetHelpText(button, tab.Summary);
        var target = tab;
        button.Click += (_, _) => DebugLog.SafeRun("SidebarTabList.RowClick", () => AppViewModel.Instance.ActiveTab = target);

        _rows[tab.Id] = new PageRow(tab, button, label, badge);
        host.Children.Add(button);
    }

    private void OnAppViewModelChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun(nameof(OnAppViewModelChanged), () => OnAppViewModelChangedCore(sender, e));

    private void OnAppViewModelChangedCore(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName is nameof(AppViewModel.ActiveTab) or nameof(AppViewModel.HasFolder))
        {
            DispatcherQueue.TryEnqueue(SyncSelection);
        }
        if (e.PropertyName == nameof(AppViewModel.HasFolder))
        {
            DispatcherQueue.TryEnqueue(() => DebugLog.SafeRun("SidebarTabList.OnHasFolderChanged", () =>
            {
                SyncBadges();
                RefreshCatalogCount();
            }));
        }
    }

    private void OnEngineChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun("SidebarTabList.OnEngineChanged", () =>
        {
            if (e.PropertyName is nameof(EngineClient.LastProgress)
                              or nameof(EngineClient.Phase)
                              or nameof(EngineClient.LastFaceClustering)
                              or nameof(EngineClient.DeepAnalyzeProgress)
                              or nameof(EngineClient.DeepAnalyzeComplete)
                              or nameof(EngineClient.QueueState)
                              or nameof(EngineClient.LastRestructurePlan)
                              or nameof(EngineClient.LastLibraryWiped)
                              or nameof(EngineClient.LastBulkAction))
            {
                DebugLog.Info($"[ENGINE-SUB:SidebarTabList] {e.PropertyName}");
                bool refreshCatalog = e.PropertyName is nameof(EngineClient.LastLibraryWiped)
                                                     or nameof(EngineClient.LastBulkAction)
                    || (e.PropertyName == nameof(EngineClient.Phase)
                        && EngineClient.Instance.Phase is not (ScanPhase.Discovering or ScanPhase.Tagging));
                DispatcherQueue.TryEnqueue(() => DebugLog.SafeRun("SidebarTabList.SyncBadges", () =>
                {
                    SyncBadges();
                    if (refreshCatalog) RefreshCatalogCount();
                }));
            }
        });

    private void SyncSelection()
    {
        var vm = AppViewModel.Instance;
        foreach (var row in _rows.Values)
        {
            bool selected = vm.ActiveTab.Id == row.Tab.Id;
            row.Button.Background = selected ? _navSelected : _transparent;
            row.Label.Foreground = selected ? _gold : _text1;
            row.Label.FontWeight = selected ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal;
            AutomationProperties.SetItemStatus(row.Button, selected ? "Selected" : string.Empty);

            bool enabled = vm.HasFolder || !row.Tab.RequiresFolder;
            row.Button.IsEnabled = enabled;
            if (selected && enabled && _isLoaded)
            {
                DispatcherQueue.TryEnqueue(() =>
                {
                    if (row.Button.IsLoaded && vm.ActiveTab.Id == row.Tab.Id)
                        row.Button.StartBringIntoView(new BringIntoViewOptions { AnimationDesired = false });
                });
            }
        }
    }

    private void RefreshCatalogCount()
    {
        if (!_isLoaded) return;
        if (_counting)
        {
            _countAgain = true;
            return;
        }
        _counting = true;
        var ui = DispatcherQueue;
        _ = DebugLog.SafeRunAsync(nameof(RefreshCatalogCount), async () =>
        {
            int? count = null;
            try
            {
                count = await Task.Run(() => ReadStore.CatalogedFileCountAsync(AppPaths.DbPath, default)).ConfigureAwait(false);
            }
            finally
            {
                ui.TryEnqueue(() => DebugLog.SafeRun("SidebarTabList.ApplyCatalogCount", () =>
                {
                    _counting = false;
                    if (!_isLoaded) return;
                    if (count is { } value && _catalogFiles != value)
                    {
                        _catalogFiles = value;
                        SyncBadges();
                    }
                    if (_countAgain)
                    {
                        _countAgain = false;
                        RefreshCatalogCount();
                    }
                }));
            }
        });
    }

    private void OnFavoritesChanged(object? sender, EventArgs e)
        => DispatcherQueue.TryEnqueue(SyncBadges);

    private void SyncBadges()
    {
        var engine = EngineClient.Instance;
        var progress = engine.LastProgress;
        var phase = engine.Phase ?? progress?.Phase;

        var (library, isActiveScan) = SidebarBadgePolicy.LibraryBadge(
            phase, progress, engine.LastScanProcessedFiles, _catalogFiles);
        SetBadge("library", library, isActiveScan ? _gold : _text3);
        SetBadge("favorites", FavoritesStore.Instance.FavoriteCount.ToString("N0"), _text3);

        if (engine.QueueState?.Running?.Category == JobCategory.FaceCluster)
        {
            SetBadge("people", "…", _ai);
        }
        else if (engine.LastFaceClustering is { PersonCount: > 0u } faces)
        {
            SetBadge("people", SidebarBadgePolicy.Compact(faces.PersonCount), _text3);
        }
        else
        {
            SetBadge("people", null, _text3);
        }

        var deep = engine.DeepAnalyzeProgress;
        SetBadge("deepanalyze",
            deep is { Total: > 0UL } ? $"{(int)Math.Round(100.0 * deep.Processed / deep.Total)}%" : null,
            _ai);

        SetBadge("restructure", engine.LastRestructurePlan is not null ? "Ready" : null, _gold);
    }

    private void SetBadge(string id, string? text, Brush color)
    {
        if (!_rows.TryGetValue(id, out var row)) return;
        if (_compact || string.IsNullOrEmpty(text))
        {
            row.Badge.Visibility = Visibility.Collapsed;
            return;
        }
        if (row.Badge.Text != text) row.Badge.Text = text;
        row.Badge.Foreground = color;
        row.Badge.Visibility = Visibility.Visible;
    }
}
