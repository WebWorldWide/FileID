using FileID.IpcSchema;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace FileID.Views.Workbenches;

internal abstract class WorkbenchPanel : UserControl
{
    protected EngineClient Engine { get; } = EngineClient.Instance;
    protected StackPanel Body { get; } = new() { Spacing = 14, Margin = new Thickness(20, 16, 20, 16) };
    protected StackPanel Inputs { get; } = new() { Spacing = 10 };
    protected TextBlock Status { get; } = Text("Ready.");
    protected CancellationToken Lifetime => _lifetime?.Token ?? new CancellationToken(true);
    protected bool Busy { get; private set; }
    private CancellationTokenSource? _lifetime;
    protected ContentControl InputHost { get; } = new();

    protected WorkbenchPanel(string title)
    {
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(this, title);
        Status.RegisterPropertyChangedCallback(TextBlock.TextProperty, (_, _) =>
            Status.Visibility = string.IsNullOrWhiteSpace(Status.Text) || Status.Text == "Ready."
                ? Visibility.Collapsed : Visibility.Visible);
        Status.Visibility = Visibility.Collapsed;
        Body.Children.Add(Status);
        InputHost.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        InputHost.Content = Inputs;
        Body.Children.Add(InputHost);
        Content = new ScrollViewer { Content = Body, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        Loaded += (_, _) =>
        {
            _lifetime?.Dispose();
            _lifetime = new CancellationTokenSource();
            Busy = false;
            InputHost.IsEnabled = true;
            OnOpened();
        };
        Unloaded += (_, _) =>
        {
            _lifetime?.Cancel();
            _lifetime?.Dispose();
            _lifetime = null;
            OnClosed();
        };
    }

    protected void UseSidePane(UIElement pane, double width, bool paneOnLeft, bool stackFirst = false)
    {
        if (Content is ScrollViewer previous) previous.Content = null;
        Content = null;
        var grid = new Grid();
        var paneHost = new Border { Background = ThemeHelper.GetBrushSafe("PaneFillBrush"), Child = pane };
        var hairline = new Border { Background = ThemeHelper.GetBrushSafe("HairlineBrush") };
        var scroll = new ScrollViewer { Content = Body, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        var columns = paneOnLeft
            ? new[] { new GridLength(width), new GridLength(1), new GridLength(1, GridUnitType.Star) }
            : new[] { new GridLength(1, GridUnitType.Star), new GridLength(1), new GridLength(width) };
        foreach (var column in columns) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = column });
        Grid.SetColumn(paneHost, paneOnLeft ? 0 : 2);
        Grid.SetColumn(hairline, 1);
        Grid.SetColumn(scroll, paneOnLeft ? 2 : 0);
        grid.Children.Add(scroll);
        grid.Children.Add(hairline);
        grid.Children.Add(paneHost);
        // A fixed-width inspector can leave less than a single control's width on a laptop.
        // Reuse the same pane in the scrolling body so selection and keyboard focus survive resizing.
        grid.SizeChanged += (_, args) =>
        {
            bool stacked = args.NewSize.Width < width + 480;
            if (stacked == Body.Children.Contains(paneHost)) return;
            if (stacked)
            {
                grid.Children.Remove(paneHost);
                Grid.SetColumn(scroll, 0);
                Grid.SetColumnSpan(scroll, 3);
                hairline.Visibility = Visibility.Collapsed;
                paneHost.Height = 400;
                if (stackFirst) Body.Children.Insert(0, paneHost);
                else Body.Children.Add(paneHost);
            }
            else
            {
                Body.Children.Remove(paneHost);
                paneHost.Height = double.NaN;
                Grid.SetColumnSpan(scroll, 1);
                Grid.SetColumn(scroll, paneOnLeft ? 2 : 0);
                hairline.Visibility = Visibility.Visible;
                grid.Children.Add(paneHost);
            }
        };
        Content = grid;
    }

    protected static Border V3Panel(string header, UIElement? trailing, params UIElement[] content)
    {
        var headerGrid = new Grid
        {
            Padding = new Thickness(14, 10, 14, 10),
            BorderBrush = ThemeHelper.GetBrushSafe("HairlineBrush"),
            BorderThickness = new Thickness(0, 0, 0, 1),
            ColumnSpacing = 8,
        };
        headerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        headerGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var label = SectionLabel(header);
        label.VerticalAlignment = VerticalAlignment.Center;
        headerGrid.Children.Add(label);
        if (trailing is FrameworkElement trailingElement)
        {
            trailingElement.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(trailingElement, 1);
            headerGrid.Children.Add(trailingElement);
        }
        var body = new StackPanel { Spacing = 8, Padding = new Thickness(14, 12, 14, 12) };
        foreach (var element in content) body.Children.Add(element);
        var stack = new StackPanel();
        stack.Children.Add(headerGrid);
        stack.Children.Add(body);
        return new Border
        {
            Background = ThemeHelper.GetBrushSafe("PanelBrush"),
            BorderBrush = ThemeHelper.GetBrushSafe("HairlineStrongBrush"),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(10),
            Child = stack,
        };
    }

    protected static TextBlock SectionLabel(string text)
    {
        var label = new TextBlock { Text = text.ToUpperInvariant() };
        if (ThemeHelper.GetStyleSafe("ShellSectionLabelStyle") is { } style) label.Style = style;
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetHeadingLevel(label, Microsoft.UI.Xaml.Automation.Peers.AutomationHeadingLevel.Level2);
        return label;
    }

    protected static TextBlock Meta(string text)
    {
        var meta = new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
        if (ThemeHelper.GetStyleSafe("ShellMetaTextStyle") is { } style) meta.Style = style;
        meta.TextWrapping = TextWrapping.Wrap;
        return meta;
    }

    protected static Border Chip(string text)
    {
        var label = new TextBlock
        {
            Text = text,
            FontSize = 11.5,
            FontWeight = Microsoft.UI.Text.FontWeights.Medium,
            Foreground = ThemeHelper.GetBrushSafe("Text2Brush"),
        };
        try { if (Application.Current.Resources["BodyFontFamily"] is FontFamily family) label.FontFamily = family; }
        catch (Exception) { }
        return new Border
        {
            Padding = new Thickness(7, 2, 7, 2),
            CornerRadius = new CornerRadius(4),
            Background = ThemeHelper.GetBrushSafe("WhiteSubtleFillBrush"),
            Child = label,
        };
    }

    protected static void UseFont(TextBlock text, string key)
    {
        try { if (Application.Current.Resources[key] is FontFamily family) text.FontFamily = family; }
        catch (Exception) { }
    }

    protected static TextBlock TextLine(string text, double size, Brush foreground, string font = "BodyFontFamily")
    {
        var line = new TextBlock { Text = text, FontSize = size, Foreground = foreground, TextTrimming = TextTrimming.CharacterEllipsis };
        UseFont(line, font);
        return line;
    }

    protected static Grid DashedNoticeBox(string title, string subtitle, out TextBlock titleText, out TextBlock subtitleText)
    {
        titleText = new TextBlock
        {
            Text = title,
            FontSize = 28,
            TextWrapping = TextWrapping.Wrap,
            TextAlignment = TextAlignment.Center,
            Foreground = ThemeHelper.GetBrushSafe("Text1Brush"),
        };
        UseFont(titleText, "DisplayFontFamily");
        subtitleText = Meta(subtitle);
        subtitleText.FontSize = 13;
        subtitleText.MaxWidth = 460;
        subtitleText.TextAlignment = TextAlignment.Center;
        var stack = new StackPanel
        {
            Spacing = 8,
            Padding = new Thickness(24, 32, 24, 32),
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        };
        stack.Children.Add(titleText);
        stack.Children.Add(subtitleText);
        var grid = new Grid { MinHeight = 220 };
        grid.Children.Add(new Microsoft.UI.Xaml.Shapes.Rectangle
        {
            RadiusX = 10,
            RadiusY = 10,
            Stroke = ThemeHelper.GetBrushSafe("HairlineBrush"),
            StrokeThickness = 1,
            StrokeDashArray = new DoubleCollection { 5, 4 },
        });
        grid.Children.Add(stack);
        return grid;
    }

    protected static T Styled<T>(T button, string style) where T : Button
    {
        if (ThemeHelper.GetStyleSafe(style) is { } resolved) button.Style = resolved;
        return button;
    }

    protected static T Primary<T>(T button) where T : Button => Styled(button, "ShellPrimaryButtonStyle");

    protected static T Secondary<T>(T button) where T : Button => Styled(button, "ShellSecondaryButtonStyle");

    protected static T Ghost<T>(T button) where T : Button => Styled(button, "ShellGhostButtonStyle");

    protected virtual void OnOpened() { }
    protected virtual void OnClosed() { }
    protected static TextBlock Text(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    protected static StackPanel Row(params UIElement[] elements)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var element in elements) row.Children.Add(element);
        return row;
    }
    protected Button ActionButton(string label, Func<CancellationToken, Task> action)
    {
        var button = new Button { Content = label };
        button.Click += (_, _) => Run(action);
        return button;
    }
    protected Button ControlButton(string label, Func<CancellationToken, Task> action)
    {
        var button = new Button { Content = label, IsEnabled = false };
        var running = false;
        button.Click += (_, _) => _ = DebugLog.SafeRunAsync("WorkbenchPanel.ControlButton", async () =>
        {
            if (running || Lifetime.IsCancellationRequested) return;
            running = true;
            var ct = Lifetime;
            button.IsEnabled = false;
            try { await action(ct); }
            catch (OperationCanceledException) when (ct.IsCancellationRequested) { }
            catch (Exception ex) { await UI(() => Status.Text = ex.Message, ct); }
            finally { running = false; await UI(UpdateControls, ct); }
        });
        Body.Children.Add(button);
        return button;
    }
    protected void Run(Func<CancellationToken, Task> action)
    {
        if (Busy || Lifetime.IsCancellationRequested) return;
        Busy = true;
        InputHost.IsEnabled = false;
        Status.Text = "Working…";
        _ = RunCoreAsync(action, Lifetime);
    }
    private async Task RunCoreAsync(Func<CancellationToken, Task> action, CancellationToken ct)
    {
        try { await action(ct); }
        catch (OperationCanceledException) when (ct.IsCancellationRequested) { }
        catch (Exception ex) { await UI(() => Status.Text = ex.Message, ct); }
        finally
        {
            await UI(() => { Busy = false; InputHost.IsEnabled = true; UpdateControls(); }, ct);
        }
    }
    protected virtual void UpdateControls() { }
    protected Task UI(Action action, CancellationToken ct)
    {
        if (ct.IsCancellationRequested) return Task.CompletedTask;
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        if (!DispatcherQueue.TryEnqueue(() =>
        {
            try { if (!ct.IsCancellationRequested) action(); done.TrySetResult(); }
            catch (Exception ex) { done.TrySetException(ex); }
        }))
        {
            done.TrySetException(new InvalidOperationException("The panel dispatcher is unavailable."));
        }

        return done.Task;
    }
    protected async Task<bool> ConfirmAsync(string title, string message)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = title,
            Content = message,
            PrimaryButtonText = "Confirm",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close
        };
        return await dialog.ShowAsync() == ContentDialogResult.Primary;
    }
    protected static CatalogRequest CatalogRequest(string action, string? query = null, long? fileID = null,
        CatalogChapter? chapter = null, string? chapterID = null, string? jobID = null, string? mode = null) =>
        new(Guid.NewGuid().ToString(), action, query, fileID, chapter, chapterID, jobID, null, SearchMode: mode, Limit: action == "search" ? 100 : null);
    protected sealed record HitItem(CatalogHit Hit)
    {
        public override string ToString() => EvidencePanel.Label(Hit);
    }
}
