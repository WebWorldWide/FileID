using System.ComponentModel;
using FileID.IpcSchema;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace FileID.Views.Workbenches;

internal sealed partial class ChatWorkbench
{
    private readonly StackPanel _needsScan = new() { Spacing = 12, Padding = new Thickness(0, 8, 0, 8), Visibility = Visibility.Collapsed };
    private readonly TextBlock _needsScanTitle = new() { FontSize = 34, TextWrapping = TextWrapping.Wrap };
    private readonly TextBlock _needsScanBody = new() { FontSize = 13.5, TextWrapping = TextWrapping.Wrap, MaxWidth = 560, HorizontalAlignment = HorizontalAlignment.Left };
    private readonly FontIcon _scanFolderIcon = new() { FontSize = 13, VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock _scanFolderText = new() { TextTrimming = TextTrimming.CharacterEllipsis, VerticalAlignment = VerticalAlignment.Center };
    private readonly ProgressBar _readingBar = new() { IsIndeterminate = true, Width = 120, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0, 4, 0, 0) };
    private readonly TextBlock _readingNote = Meta("");
    private readonly ScanCounterThrottle _counterThrottle = new();
    private Button? _scanFolder;
    private LibraryReadiness _readiness = LibraryReadiness.Ready;
    private int? _catalogedFiles;
    private bool _hasMessages;
    private bool _counting;
    private bool _countAgain;
    private bool _scanStarting;

    private void BuildNeedsScanState()
    {
        _needsScanTitle.Foreground = _text1;
        _needsScanBody.Foreground = _text2;
        UseFont(_needsScanTitle, "DisplayFontFamily");
        UseFont(_needsScanBody, "BodyFontFamily");
        var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        content.Children.Add(_scanFolderIcon);
        content.Children.Add(_scanFolderText);
        _scanFolder = Primary(new Button { Content = content, MaxWidth = 420, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0, 4, 0, 0) });
        _scanFolder.Click += (_, _) => _ = DebugLog.SafeRunAsync("ChatWorkbench.ScanFromChat", ScanFromChatAsync);
        AutomationProperties.SetAccessibilityView(_readingBar, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        _needsScan.Children.Add(_needsScanTitle);
        _needsScan.Children.Add(_needsScanBody);
        _needsScan.Children.Add(_scanFolder);
        _needsScan.Children.Add(_readingBar);
        _readingNote.FontSize = 12;
        _readingNote.Visibility = Visibility.Collapsed;
    }

    private void OpenScanFirst()
    {
        Engine.PropertyChanged += OnEngineScanChanged;
        AppViewModel.Instance.PropertyChanged += OnChosenFolderChanged;
        _counting = false;
        _countAgain = false;
        SyncReadiness();
        RefreshCatalogCount();
    }

    private void CloseScanFirst()
    {
        Engine.PropertyChanged -= OnEngineScanChanged;
        AppViewModel.Instance.PropertyChanged -= OnChosenFolderChanged;
    }

    private void OnEngineScanChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun("ChatWorkbench.OnEngineScanChanged", () =>
        {
            if (e.PropertyName is not (nameof(EngineClient.Phase) or nameof(EngineClient.LastProgress))) return;
            bool due;
            lock (_counterThrottle) due = _counterThrottle.ShouldRefresh(ScanPhaseNow(), DateTime.UtcNow);
            if (e.PropertyName == nameof(EngineClient.LastProgress) && !due) return;
            DebugLog.Info($"[ENGINE-SUB:ChatWorkbench] {e.PropertyName}");
            DispatcherQueue.TryEnqueue(() => DebugLog.SafeRun("ChatWorkbench.SyncScanFirst", () =>
            {
                SyncReadiness();
                RefreshCatalogCount();
            }));
        });

    private void OnChosenFolderChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun("ChatWorkbench.OnChosenFolderChanged", () =>
        {
            if (e.PropertyName != nameof(AppViewModel.FolderDisplay)) return;
            DispatcherQueue.TryEnqueue(() => DebugLog.SafeRun("ChatWorkbench.SyncChosenFolder", SyncReadiness));
        });

    private ScanPhase? ScanPhaseNow() => Engine.Phase ?? Engine.LastProgress?.Phase;

    private static string? ChosenFolderName()
    {
        var vm = AppViewModel.Instance;
        return vm.HasFolder ? vm.FolderDisplay ?? vm.FolderPath : null;
    }

    private void RefreshCatalogCount()
    {
        if (_counting)
        {
            _countAgain = true;
            return;
        }
        _counting = true;
        var ct = Lifetime;
        _ = DebugLog.SafeRunAsync("ChatWorkbench.CountCatalog", async () =>
        {
            int? count = null;
            var counted = false;
            try
            {
                count = await Task.Run(() => ReadStore.CatalogedFileCountAsync(AppPaths.DbPath, ct), ct);
                counted = true;
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested) { }
            finally
            {
                await UI(() =>
                {
                    _counting = false;
                    if (counted)
                    {
                        _catalogedFiles = count;
                        SyncReadiness();
                    }
                    if (!_countAgain) return;
                    _countAgain = false;
                    RefreshCatalogCount();
                }, ct);
            }
        });
    }

    private void SyncReadiness()
    {
        _readiness = LibraryReadinessPolicy.From(_catalogedFiles, ScanPhaseNow());
        var folder = ChosenFolderName();
        var hasFiles = _readiness.HasFiles();
        var needsScan = _readiness == LibraryReadiness.NeedsScan;
        _needsScanTitle.Text = _readiness.ChatTitle();
        _needsScanBody.Text = _readiness.ChatMessage(folder);
        if (_scanFolder is { } scan)
        {
            _scanFolderText.Text = LibraryReadinessPolicy.ScanButtonTitle(folder);
            _scanFolderIcon.Glyph = folder is null ? "" : "";
            AutomationProperties.SetName(scan, _scanFolderText.Text);
            AutomationProperties.SetHelpText(scan, LibraryReadinessPolicy.ScanButtonHelp(folder));
            ToolTipService.SetToolTip(scan, folder is null ? null : AppViewModel.Instance.FolderPath);
            scan.Visibility = needsScan ? Visibility.Visible : Visibility.Collapsed;
            scan.IsEnabled = !_scanStarting;
        }
        _readingBar.Visibility = needsScan ? Visibility.Collapsed : Visibility.Visible;
        _needsScan.Visibility = !_hasMessages && !hasFiles ? Visibility.Visible : Visibility.Collapsed;
        _empty.Visibility = !_hasMessages && hasFiles ? Visibility.Visible : Visibility.Collapsed;
        _input.IsEnabled = hasFiles;
        _input.Opacity = hasFiles ? 1 : 0.55;
        SyncPlaceholder();
        ArrangeChat();
        var note = _readiness.ReadingNote();
        _readingNote.Text = note ?? string.Empty;
        _readingNote.Visibility = note is null ? Visibility.Collapsed : Visibility.Visible;
        SyncSend();
    }

    private void SyncPlaceholder() =>
        _input.PlaceholderText = _readiness.ChatComposerPlaceholder()
            ?? (AppViewModel.Instance.ChatScope is null ? "Ask a question about your library…" : "Ask about the selected files");

    private async Task ScanFromChatAsync()
    {
        if (_scanStarting || Lifetime.IsCancellationRequested) return;
        _scanStarting = true;
        SyncReadiness();
        try
        {
            var vm = AppViewModel.Instance;
            if (vm.HasFolder)
            {
                await vm.ChooseFolderAsync(vm.FolderPath!);
                return;
            }
            var hwnd = App.HostWindow is { } window ? WinRT.Interop.WindowNative.GetWindowHandle(window) : IntPtr.Zero;
            var result = await FolderPickerService.PickFolderAsync(hwnd, FolderPickerService.ScanCommitText);
            if (result.FailureReason is not null)
            {
                Status.Text = result.FailureReason;
                return;
            }
            if (result.Path is null) return;
            DebugLog.Info($"FolderPicker: chose {PathRedactor.Redact(result.Path)}");
            await vm.ChooseFolderAsync(result.Path);
        }
        finally
        {
            _scanStarting = false;
            if (!Lifetime.IsCancellationRequested) SyncReadiness();
        }
    }
}
