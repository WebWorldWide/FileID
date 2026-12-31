using FileID.Services;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace FileID.Views.FaceGrouping;

/// <summary>The opt-in face grouping card, shown on the People page and in Settings. It follows the install slots, so an install started anywhere updates it.</summary>
internal sealed class FaceGroupingCardControl : UserControl
{
    private readonly ModelInstallerService _svc = ModelInstallerService.Instance;
    private readonly TextBlock _status = new() { TextWrapping = TextWrapping.Wrap };
    private readonly ProgressBar _bar = new() { Maximum = 1, Visibility = Visibility.Collapsed };
    private readonly Button _install = new() { Content = "Download and agree", MinWidth = 86 };
    private readonly Button _cancel = new() { Content = "Cancel", MinWidth = 86 };
    private readonly Button _keep = new() { Content = "Keep", MinWidth = 86 };
    private readonly Button _remove = new() { MinWidth = 86 };

    /// <summary>Raised whenever the card's state is recomputed, so a host can show or hide what the card replaces.</summary>
    internal event Action<FaceGroupingCardState>? StateChanged;

    internal FaceGroupingCardControl()
    {
        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var button in new[] { _install, _cancel, _keep, _remove })
        {
            button.MinHeight = 40;
            actions.Children.Add(button);
        }
        var panel = new StackPanel { Spacing = 8 };
        panel.Children.Add(new TextBlock { Text = FaceGroupingCard.Title, Style = (Style)Application.Current.Resources["FileIDSectionTitleStyle"], FontSize = 26 });
        panel.Children.Add(new TextBlock { Text = FaceGroupingCard.Summary, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], TextWrapping = TextWrapping.Wrap });
        panel.Children.Add(new TextBlock
        {
            Text = FaceGroupingCard.Note,
            Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
            Foreground = (Microsoft.UI.Xaml.Media.Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
            TextWrapping = TextWrapping.Wrap,
        });
        panel.Children.Add(_status);
        panel.Children.Add(_bar);
        panel.Children.Add(actions);
        Content = new Border
        {
            CornerRadius = new CornerRadius(12),
            Padding = new Thickness(16, 12, 16, 12),
            Background = ThemeHelper.GetBrushSafe("PanelBrush"),
            BorderBrush = ThemeHelper.GetBrushSafe("HairlineBrush"),
            BorderThickness = new Thickness(1),
            Child = panel,
            HorizontalAlignment = HorizontalAlignment.Stretch,
        };
        _install.Click += (_, _) => _ = SafeAsync(InstallAsync);
        _cancel.Click += (_, _) => _ = SafeAsync(CancelAsync);
        _keep.Click += (_, _) => { ModelLicenseGate.AcceptFaceGrouping(); Refresh(); };
        _remove.Click += (_, _) => _ = SafeAsync(RemoveAsync);
        Loaded += (_, _) =>
        {
            _svc.Arcface.PropertyChanged += OnSlotChanged;
            _svc.FaceMesh.PropertyChanged += OnSlotChanged;
            Refresh();
        };
        Unloaded += (_, _) =>
        {
            _svc.Arcface.PropertyChanged -= OnSlotChanged;
            _svc.FaceMesh.PropertyChanged -= OnSlotChanged;
        };
        Refresh();
    }

    private void OnSlotChanged(object? sender, System.ComponentModel.PropertyChangedEventArgs e) =>
        DebugLog.SafeRun("FaceGroupingCardControl.OnSlotChanged", Refresh);

    private static async Task SafeAsync(Func<Task> action)
    {
        try { await action().ConfigureAwait(true); }
        catch (Exception ex) { DebugLog.Warn($"Face grouping card action failed: {ex.Message}"); }
    }

    private async Task InstallAsync()
    {
        _install.IsEnabled = false;
        try { await _svc.Arcface.InstallAsync().ConfigureAwait(true); }
        finally { _install.IsEnabled = true; Refresh(); }
    }

    private async Task CancelAsync()
    {
        foreach (var kind in new[] { _svc.Arcface.CurrentModelKind, _svc.FaceMesh.CurrentModelKind })
        {
            if (kind is not null) await _svc.CancelModelAsync(kind).ConfigureAwait(true);
        }
    }

    private async Task RemoveAsync()
    {
        if (XamlRoot is null || !await FaceGroupingController.ConfirmRemoveAsync(XamlRoot).ConfigureAwait(true)) return;
        _remove.IsEnabled = false;
        var problem = await FaceGroupingController.RemoveAsync().ConfigureAwait(true);
        _remove.IsEnabled = true;
        Refresh();
        if (problem is not null) _status.Text = problem;
    }

    internal void Refresh()
    {
        var state = FaceGroupingController.State();
        _install.Visibility = state == FaceGroupingCardState.Offer ? Visibility.Visible : Visibility.Collapsed;
        _cancel.Visibility = state == FaceGroupingCardState.Installing ? Visibility.Visible : Visibility.Collapsed;
        _keep.Visibility = state == FaceGroupingCardState.Choose ? Visibility.Visible : Visibility.Collapsed;
        _remove.Visibility = state is FaceGroupingCardState.Ready or FaceGroupingCardState.Choose ? Visibility.Visible : Visibility.Collapsed;
        _remove.Content = state == FaceGroupingCardState.Choose ? "Remove face data" : "Remove face grouping";
        _bar.Visibility = state == FaceGroupingCardState.Installing ? Visibility.Visible : Visibility.Collapsed;
        _bar.Value = _svc.Arcface.Fraction;
        _status.Text = state switch
        {
            FaceGroupingCardState.Offer => $"Not installed. Downloads about {ByteFormat.File(_svc.Arcface.ApproxBytes + _svc.FaceMesh.ApproxBytes)} from huggingface.co when you confirm.",
            FaceGroupingCardState.Installing => _svc.Arcface.Message ?? "Downloading…",
            FaceGroupingCardState.Ready => "On. Faces are grouped on this PC.",
            _ => FaceGroupingCard.ExistingUsersMessage,
        };
        StateChanged?.Invoke(state);
    }
}
