using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using System.Threading;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace FileID.Views.Cleanup;

public sealed partial class CleanupView : UserControl, INotifyPropertyChanged
{
    internal CleanupViewModel ViewModel { get; }

    private bool _unloaded;
    private long _lastSeenBatchIndex = -1;
    private DateTime _lastReloadAt = DateTime.MinValue;
    private static readonly TimeSpan CleanupReloadThrottle = TimeSpan.FromSeconds(1);
    // Per-tile shell thumbnails, loaded in ElementPrepared and cancelled on recycle as in LibraryView.
    private readonly ThumbnailService _thumbnails = ThumbnailService.Shared;
    private readonly System.Collections.Concurrent.ConcurrentDictionary<DuplicateMember, CancellationTokenSource> _inflightThumbs = new();

    public CleanupView()
    {
        ViewModel = new CleanupViewModel(AppPaths.DbPath, Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread());
        InitializeComponent();
        ViewModel.PropertyChanged += OnViewModelPropertyChanged;
        ViewModel.Groups.CollectionChanged += OnGroupsCollectionChanged;
        CleanupEmptyState.ActionInvoked += OnEmptyStateActionInvoked;
        ViewModels.EngineClient.Instance.PropertyChanged += OnEngineChanged;
        Services.UndoStack.Instance.PropertyChanged += OnUndoStackChanged;
        AppViewModel.Instance.PropertyChanged += OnAppChanged;
        Loaded += OnLoadedAsync;
        Unloaded += OnUnloaded;
        SyncContentVisibility();
    }

    private void OnEngineChanged(object? sender, PropertyChangedEventArgs e)
        => Services.DebugLog.SafeRun("CleanupView.OnEngineChanged", () =>
        {
            if (_unloaded) return;
            switch (e.PropertyName)
            {
                case nameof(ViewModels.EngineClient.Phase):
                    if (ViewModels.EngineClient.Instance.Phase == FileID.IpcSchema.ScanPhase.Completed)
                    {
                        Services.DebugLog.Info($"[ENGINE-SUB:CleanupView] {e.PropertyName}=Completed");
                        RequestCleanupRefresh();
                        DispatcherQueue.TryEnqueue(RefreshRoots);
                    }
                    break;
                case nameof(ViewModels.EngineClient.LastBatch):
                    var summary = ViewModels.EngineClient.Instance.LastBatch;
                    if (summary is null) return;
                    long batchIndex = summary.BatchIndex;
                    if (batchIndex == _lastSeenBatchIndex) return;
                    _lastSeenBatchIndex = batchIndex;
                    if (DateTime.UtcNow - _lastReloadAt < CleanupReloadThrottle) return;
                    Services.DebugLog.Info($"[ENGINE-SUB:CleanupView] {e.PropertyName} batch={batchIndex}");
                    RequestCleanupRefresh();
                    break;
            }
        });

    // The flag ensures only one refresh is ever pending at a time.
    private int _refreshPending; // 0 = idle, 1 = refresh queued

    // Re-entrancy guard shared by OnTrashNonKeepersClicked + OnGroupTrashNow.
    private int _trashInFlight;

    private void RequestCleanupRefresh()
    {
        _lastReloadAt = DateTime.UtcNow;
        if (System.Threading.Interlocked.CompareExchange(ref _refreshPending, 1, 0) != 0)
        {
            return; // refresh already queued — coalesce
        }
        DispatcherQueue.TryEnqueue(async () =>
        {
            if (_unloaded) { System.Threading.Interlocked.Exchange(ref _refreshPending, 0); return; }
            try { await ViewModel.RefreshAsync(CancellationToken.None); }
            catch (Exception ex) { DebugLog.Warn("Cleanup refresh failed: " + ex.Message); }
            finally { System.Threading.Interlocked.Exchange(ref _refreshPending, 0); }
        });
    }

    private void OnUndoStackChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun("CleanupView.OnUndoStackChanged", () =>
        {
            if (_unloaded) return;
            if (e.PropertyName is nameof(Services.UndoStack.CanUndo) or nameof(Services.UndoStack.TopLabel))
            {
                DispatcherQueue.TryEnqueue(SyncPutBackButton);
            }
        });

    private void OnAppChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun("CleanupView.OnAppChanged", () =>
        {
            if (_unloaded || e.PropertyName != nameof(AppViewModel.LibraryRoots)) return;
            DispatcherQueue.TryEnqueue(() => { if (!_unloaded) OnPropertyChanged(nameof(HeaderStats)); });
        });

    private void RefreshRoots()
    {
        if (!_unloaded) _ = DebugLog.SafeRunAsync("CleanupView.RefreshRoots", () => AppViewModel.Instance.RefreshRootsAsync());
    }

    private void SyncPutBackButton()
    {
        if (_unloaded || PutBackButton is null) return;
        PutBackButton.Visibility = Services.UndoStack.Instance.CanUndoOn(Services.ChangePage.Cleanup)
            ? Visibility.Visible
            : Visibility.Collapsed;
    }

    private int _putBackInFlight;

    private async void OnPutBackLastMoveClicked(object sender, RoutedEventArgs e)
    {
        if (Interlocked.CompareExchange(ref _putBackInFlight, 1, 0) != 0) return;
        try
        {
            PutBackButton.IsEnabled = false;
            var label = await Services.UndoStack.Instance.UndoAsync(Services.ChangePage.Cleanup);
            if (_unloaded) return;
            if (string.IsNullOrEmpty(label))
            {
                await ShowAlertAsync(
                    "Couldn't put the files back",
                    "The files are still in the Recycle Bin. Open the Recycle Bin, choose them and press Restore.");
            }
            else
            {
                TrashResultText.Text = "Put the files back where they were.";
                TrashResultText.Visibility = Visibility.Visible;
            }
            await ViewModel.RefreshAsync(CancellationToken.None);
        }
        catch (Exception ex)
        {
            DebugLog.Warn("OnPutBackLastMoveClicked: " + ex.Message);
        }
        finally
        {
            Interlocked.Exchange(ref _putBackInFlight, 0);
            if (!_unloaded)
            {
                PutBackButton.IsEnabled = true;
                SyncPutBackButton();
            }
        }
    }

    private async void OnLoadedAsync(object sender, RoutedEventArgs e)
    {
        if (_unloaded) return;
        SyncPutBackButton();
        RefreshRoots();
        try { await ViewModel.RefreshAsync(CancellationToken.None); }
        catch (Exception ex) { DebugLog.Warn("CleanupView.OnLoaded refresh threw: " + ex.Message); }
    }

    private void OnViewModelPropertyChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun(nameof(OnViewModelPropertyChanged), () => OnViewModelPropertyChangedCore(sender, e));

    private void OnViewModelPropertyChangedCore(object? sender, PropertyChangedEventArgs e)
    {
        if (_unloaded) return;
        OnPropertyChanged(nameof(StatusText));
        OnPropertyChanged(nameof(FooterVisibility));
        OnPropertyChanged(nameof(HeaderStats));
        SyncContentVisibility();
    }

    // Tracked explicitly because CollectionChanged.Reset carries no OldItems; without it the prior handlers would leak and double-count in HeaderStats.
    private readonly System.Collections.Generic.HashSet<DuplicateGroup> _wiredGroups = new();

    private void OnGroupsCollectionChanged(object? sender, System.Collections.Specialized.NotifyCollectionChangedEventArgs e)
    {
        if (_unloaded) return;
        OnPropertyChanged(nameof(StatusText));
        OnPropertyChanged(nameof(FooterVisibility));
        OnPropertyChanged(nameof(HeaderStats));
        SyncContentVisibility();

        if (e.Action == System.Collections.Specialized.NotifyCollectionChangedAction.Reset)
        {
            foreach (var g in new System.Collections.Generic.List<DuplicateGroup>(_wiredGroups))
            {
                g.PropertyChanged -= OnGroupOrMemberChanged;
                foreach (var m in g.Members) m.PropertyChanged -= OnGroupOrMemberChanged;
            }
            _wiredGroups.Clear();
            foreach (var g in ViewModel.Groups) WireGroup(g);
            return;
        }

        if (e.NewItems != null)
        {
            foreach (var added in e.NewItems)
            {
                if (added is DuplicateGroup g) WireGroup(g);
            }
        }
        if (e.OldItems != null)
        {
            foreach (var removed in e.OldItems)
            {
                if (removed is DuplicateGroup g) UnwireGroup(g);
            }
        }
    }

    private void SyncContentVisibility()
    {
        var hasGroups = ViewModel.Groups.Count > 0;
        var showEmpty = !hasGroups && !ViewModel.IsLoading && string.IsNullOrEmpty(ViewModel.ErrorMessage);
        PopulatedHeader.Visibility = hasGroups ? Visibility.Visible : Visibility.Collapsed;
        GroupActions.Visibility = hasGroups ? Visibility.Visible : Visibility.Collapsed;
        GroupsScroller.Visibility = hasGroups ? Visibility.Visible : Visibility.Collapsed;
        RefreshGroupsButton.Visibility = showEmpty ? Visibility.Collapsed : Visibility.Visible;
        CleanupEmptyState.Visibility = showEmpty ? Visibility.Visible : Visibility.Collapsed;
        OnPropertyChanged(nameof(FooterVisibility));
    }

    private void OnEmptyStateActionInvoked(object? sender, EventArgs e)
        => OnRefreshClicked(sender ?? this, new RoutedEventArgs());

    private void WireGroup(DuplicateGroup g)
    {
        if (!_wiredGroups.Add(g)) return;
        g.PropertyChanged += OnGroupOrMemberChanged;
        foreach (var m in g.Members) m.PropertyChanged += OnGroupOrMemberChanged;
    }

    private void UnwireGroup(DuplicateGroup g)
    {
        _wiredGroups.Remove(g);
        g.PropertyChanged -= OnGroupOrMemberChanged;
        foreach (var m in g.Members) m.PropertyChanged -= OnGroupOrMemberChanged;
    }

    private void OnGroupOrMemberChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun(nameof(OnGroupOrMemberChanged), () => OnGroupOrMemberChangedCore(sender, e));

    private void OnGroupOrMemberChangedCore(object? sender, PropertyChangedEventArgs e)
    {
        if (_unloaded) return;
        if (e.PropertyName is nameof(DuplicateMember.IsKeeper) or nameof(DuplicateGroup.IsSkipped) or nameof(DuplicateMember.IsSelectedForTrash))
        {
            DispatcherQueue.TryEnqueue(() => OnPropertyChanged(nameof(HeaderStats)));
        }
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        _unloaded = true;
        Unloaded -= OnUnloaded;
        Loaded -= OnLoadedAsync;
        try { ViewModel.PropertyChanged -= OnViewModelPropertyChanged; } catch { /* swallow */ }
        try { ViewModel.Groups.CollectionChanged -= OnGroupsCollectionChanged; } catch { /* swallow */ }
        // The identity-stable merge keeps DuplicateGroup instances alive across refreshes, so a still-subscribed group would pin this view after unload.
        try
        {
            foreach (var g in new System.Collections.Generic.List<DuplicateGroup>(_wiredGroups)) UnwireGroup(g);
            _wiredGroups.Clear();
        }
        catch { /* swallow */ }
        try { ViewModels.EngineClient.Instance.PropertyChanged -= OnEngineChanged; } catch { /* swallow */ }
        try { Services.UndoStack.Instance.PropertyChanged -= OnUndoStackChanged; } catch { /* swallow */ }
        try { AppViewModel.Instance.PropertyChanged -= OnAppChanged; } catch { /* swallow */ }
        foreach (var (_, cts) in _inflightThumbs) { try { cts.Cancel(); } catch { /* swallow */ } cts.Dispose(); }
        _inflightThumbs.Clear();
        try { ViewModel.Dispose(); } catch { /* swallow */ }
    }

    // Same pattern as LibraryView: load on ElementPrepared, cancel + release on ElementClearing so off-screen tiles don't pin BitmapImages.
    private void OnMemberPrepared(Microsoft.UI.Xaml.Controls.ItemsRepeater sender,
                                  Microsoft.UI.Xaml.Controls.ItemsRepeaterElementPreparedEventArgs args)
    {
        if (args.Element is not FrameworkElement el) return;
        DuplicateMember? member =
            (sender.ItemsSource is IReadOnlyList<DuplicateMember> list
                && args.Index >= 0 && args.Index < list.Count)
                ? list[args.Index]
                : el.DataContext as DuplicateMember;
        if (member is null) return;
        el.DataContext = member;
        member.IsDetached = false;
        if (member.Thumbnail != null) return;
        var cts = new CancellationTokenSource();
        if (!_inflightThumbs.TryAdd(member, cts)) { cts.Dispose(); return; }
        _ = LoadMemberThumbAsync(member, cts);
    }

    private void OnMemberClearing(Microsoft.UI.Xaml.Controls.ItemsRepeater sender,
                                  Microsoft.UI.Xaml.Controls.ItemsRepeaterElementClearingEventArgs args)
    {
        if (args.Element is not FrameworkElement el || el.DataContext is not DuplicateMember member) return;
        member.IsDetached = true;
        member.ClearThumbnailForRecycle();
        if (_inflightThumbs.TryRemove(member, out var cts)) { try { cts.Cancel(); } catch { /* swallow */ } cts.Dispose(); }
    }

    private async System.Threading.Tasks.Task LoadMemberThumbAsync(DuplicateMember member, CancellationTokenSource ownCts)
    {
        // Capture the token before the first await: OnMemberClearing can cancel + dispose ownCts while we're suspended, after which ownCts.Token throws.
        var ct = ownCts.Token;
        try
        {
            var bmp = await _thumbnails.RequestAsync(member.Path, member.ModifiedAt, ct).ConfigureAwait(false);
            if (bmp == null || ct.IsCancellationRequested || _unloaded) return;
            DispatcherQueue.TryEnqueue(() =>
            {
                if (_unloaded || member.IsDetached) return;
                member.Thumbnail = bmp;
            });
        }
        catch { /* best-effort thumbnail */ }
        finally
        {
            // Remove only our own entry (key and value): a re-prepare of the same member can install a newer live CTS that a key-only remove would orphan.
            if (_inflightThumbs.TryRemove(
                    new System.Collections.Generic.KeyValuePair<DuplicateMember, CancellationTokenSource>(member, ownCts)))
            {
                ownCts.Dispose();
            }
        }
    }

    public string StatusText
    {
        get
        {
            if (!string.IsNullOrEmpty(ViewModel.ErrorMessage)) return ViewModel.ErrorMessage!;
            if (ViewModel.IsLoading) return "Looking for extra copies…";
            if (ViewModel.Groups.Count == 0) return "No extra copies found. If you haven't scanned a folder yet, scan one first; extra copies of the same file then show up here in groups, and you choose which copy to keep.";
            return $"{ViewModel.Groups.Count:N0} file{(ViewModel.Groups.Count == 1 ? "" : "s")} with extra copies";
        }
    }

    public Visibility FooterVisibility =>
        ViewModel.IsLoading
        || !string.IsNullOrEmpty(ViewModel.ErrorMessage)
            ? Visibility.Visible : Visibility.Collapsed;

    public string HeaderStats
    {
        get
        {
            if (ViewModel.Groups.Count == 0)
            {
                return EmptyHeadline(ViewModel.IsLoading, !string.IsNullOrEmpty(ViewModel.ErrorMessage));
            }
            long bytes = 0;
            int eligibleGroups = 0;
            int skipped = 0;
            foreach (var g in ViewModel.Groups)
            {
                if (g.IsSkipped) { skipped++; continue; }
                eligibleGroups++;
                foreach (var m in g.Members)
                {
                    if (!m.IsKeeper) bytes += m.SizeBytes;
                }
            }
            return FormatHeadline(eligibleGroups, bytes, skipped);
        }
    }

    internal static string EmptyHeadline(bool loading, bool failed)
        => loading || failed ? string.Empty : FormatHeadline(0, 0, 0);

    internal static string FormatHeadline(int eligibleGroups, long bytes, int skipped)
    {
        var skippedText = skipped > 0 ? $" · {skipped:N0} skipped" : string.Empty;
        if (eligibleGroups == 0) return "No extra copies found" + skippedText;
        return $"{eligibleGroups:N0} file{(eligibleGroups == 1 ? "" : "s")} with extra copies · "
            + $"{FormatSize(bytes)} can be freed{skippedText}";
    }

    private async void OnRefreshClicked(object sender, RoutedEventArgs e)
        => await ViewModel.RefreshAsync(CancellationToken.None);

    private void OnResetKeepersClicked(object sender, RoutedEventArgs e)
        => DebugLog.SafeRun(nameof(OnResetKeepersClicked), () =>
        {
            foreach (var g in ViewModel.Groups)
            {
                g.IsSkipped = false;
                for (int i = 0; i < g.Members.Count; i++)
                {
                    g.Members[i].IsKeeper = (i == 0);
                }
            }
            OnPropertyChanged(nameof(HeaderStats));
        });

    private async void OnTrashNonKeepersClicked(object sender, RoutedEventArgs e)
    {
        if (System.Threading.Interlocked.CompareExchange(ref _trashInFlight, 1, 0) != 0) return;
        try { await TrashNonKeepersAsync(); }
        finally { System.Threading.Interlocked.Exchange(ref _trashInFlight, 0); }
    }

    private async System.Threading.Tasks.Task TrashNonKeepersAsync()
    {
        IReadOnlyList<ExactCleanupGroupRequest> requests;
        long bytes;
        try
        {
            requests = SnapshotExactGroups(ViewModel.Groups.Where(group => !group.IsSkipped));
            bytes = checked(requests.Sum(group => group.Victims.Sum(victim => victim.SizeBytes)));
        }
        catch (Exception ex)
        {
            await ShowAlertAsync("Selection needs review", ex.Message);
            return;
        }
        var ids = requests.SelectMany(group => group.Victims).Select(victim => victim.FileId).ToList();
        if (ids.Count == 0)
        {
            await ShowAlertAsync(
                "Nothing chosen",
                "Every copy in the groups shown is marked KEEP, so there is nothing to move to the Recycle Bin. Use Select all extra copies first.");
            return;
        }
        var sizeDisplay = FormatSize(bytes);
        var confirm = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = $"Move {ids.Count:N0} file{(ids.Count == 1 ? "" : "s")} to the Recycle Bin?",
            Content = $"The extra copies ({sizeDisplay}) go to the Recycle Bin. The copy marked KEEP in each group stays. You can put files back from the Recycle Bin.",
            PrimaryButtonText = "Move to Recycle Bin",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        var choice = await confirm.ShowAsync();
        if (choice != ContentDialogResult.Primary) return;

        ExactCleanupProof proof;
        try
        {
            proof = await ExactCleanupProofBuilder.BuildAsync(requests, null, CancellationToken.None);
        }
        catch (Exception ex)
        {
            await ShowAlertAsync("Exact verification failed", ex.Message);
            return;
        }
        if (proof.Rejections.Count > 0 || proof.Identities.Count != ids.Count)
        {
            await ShowAlertAsync("Files changed", "Some of the chosen files changed since the scan and no longer match the copy marked KEEP. Press Check again and look over the groups before trying again.");
            return;
        }

        Func<IDisposable?> beforeSend = () => Services.UndoStack.CaptureNextBulkResult(
            "trashFiles:",
            $"trash {ids.Count} duplicate{(ids.Count == 1 ? "" : "s")}",
            async batchId =>
            {
                if (string.IsNullOrEmpty(batchId)) return false;
                try
                {
                    return await ViewModels.EngineClient.Instance.RestoreFromTrashAsync(batchId);
                }
                catch { return false; }
            },
            Services.ChangePage.Cleanup);

        try
        {
            var result = await ViewModels.EngineClient.Instance.WaitForBulkActionResultAsync(
                "trashFiles",
                () => ViewModels.EngineClient.Instance.TrashExactFilesAsync(proof.Identities),
                timeout: Services.BulkActionTimeout.ForTrash(ids.Count),
                beforeSend: beforeSend);
            if (result.Failed > 0 || !BulkActionResultTruth.ConfirmsExactSuccess(result, ids))
            {
                await ShowAlertAsync(
                    "Some files weren't moved",
                    result.Failed == 0
                        ? "FileID couldn't confirm every chosen file. Press Check again before retrying."
                        : $"{result.Succeeded:N0} moved to the Recycle Bin. {Services.TrashFailureText.Summary(result)}");
                if (result.Succeeded > 0) await ViewModel.RefreshAsync(CancellationToken.None);
                return;
            }
        }
        catch (TimeoutException)
        {
            await ShowAlertAsync(
                "Couldn't confirm the move",
                "FileID couldn't tell whether the files reached the Recycle Bin. Look in the Recycle Bin, then press Check again before retrying.");
            return;
        }
        catch (Exception ex)
        {
            await ShowAlertAsync("Couldn't move the files", $"The chosen files weren't moved to the Recycle Bin. {ex.Message}");
            return;
        }

        ShowTrashResult(ids.Count, bytes);
        await ViewModel.RefreshAsync(CancellationToken.None);
    }

    internal static IReadOnlyList<ExactCleanupGroupRequest> SnapshotExactGroups(
        IEnumerable<DuplicateGroup> groups)
    {
        var requests = new List<ExactCleanupGroupRequest>();
        foreach (var group in groups)
        {
            if (group.IsSimilar)
                throw new InvalidOperationException("Similar groups cannot authorize exact duplicate cleanup.");
            var victims = CleanupSelectionPolicy.SelectedVictims(group);
            if (victims.Length == 0) continue;
            var keeper = CleanupSelectionPolicy.RetainedCopy(group);
            if (keeper is null)
                throw new InvalidOperationException("Choose exactly one keeper in each duplicate group.");
            requests.Add(new ExactCleanupGroupRequest(
                new ExactCleanupFile(keeper.Id, keeper.Path, keeper.SizeBytes),
                victims.Select(member => new ExactCleanupFile(
                    member.Id, member.Path, member.SizeBytes)).ToArray()));
        }
        return requests;
    }

    private static string FormatSize(long bytes) => FileID.Services.ByteFormat.File(bytes);

    private void OnGroupFlyoutOpening(object sender, object e)
    {
        if (sender is not MenuFlyout flyout) return;
        var target = flyout.Target as FrameworkElement;
        var key = target?.Tag as string ?? (target?.DataContext as DuplicateGroup)?.ContentHash;
        foreach (var item in flyout.Items.OfType<FrameworkElement>())
            item.Tag = key;
        var group = key is null ? null : ViewModel.Groups.FirstOrDefault(g => g.ContentHash == key);
        var reason = group is null ? null : CleanupSelectionPolicy.ReadOnlyReason(group, AppViewModel.Instance.ReadOnlyWrites);
        if (flyout.Items.OfType<MenuFlyoutItem>().FirstOrDefault(item => item.Name == "GroupTrashNowItem") is { } trash)
        {
            trash.IsEnabled = reason is null;
            ToolTipService.SetToolTip(trash, reason ?? GroupTrashNowTip);
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetHelpText(trash, reason ?? GroupTrashNowTip);
        }
    }

    private DuplicateGroup? GroupFromFlyoutItem(object sender)
    {
        if (sender is not FrameworkElement { Tag: string key }) return null;
        return ViewModel.Groups.FirstOrDefault(group => group.ContentHash == key);
    }
    private void OnGroupKeepFirst(object sender, RoutedEventArgs e)
    {
        var grp = GroupFromFlyoutItem(sender);
        if (grp == null || grp.Members.Count == 0) return;
        for (int i = 0; i < grp.Members.Count; i++)
        {
            grp.Members[i].IsKeeper = (i == 0);
        }
    }

    private void OnGroupKeepShallowest(object sender, RoutedEventArgs e)
    {
        var grp = GroupFromFlyoutItem(sender);
        if (grp == null || grp.Members.Count == 0) return;
        static int Depth(string p)
        {
            int n = 0;
            foreach (var c in p) if (c == '\\' || c == '/') n++;
            return n;
        }
        var bestIdx = 0;
        for (int i = 1; i < grp.Members.Count; i++)
        {
            string a = grp.Members[i].Path, b = grp.Members[bestIdx].Path;
            int da = Depth(a), db = Depth(b);
            bool better = da < db
                || (da == db && a.Length < b.Length)
                || (da == db && a.Length == b.Length && string.CompareOrdinal(a, b) < 0);
            if (better) bestIdx = i;
        }
        for (int i = 0; i < grp.Members.Count; i++)
        {
            grp.Members[i].IsKeeper = (i == bestIdx);
        }
    }

    private void OnGroupInvert(object sender, RoutedEventArgs e)
    {
        var grp = GroupFromFlyoutItem(sender);
        if (grp == null || grp.Members.Count == 0) return;
        var currentIdx = -1;
        for (int i = 0; i < grp.Members.Count; i++)
        {
            if (grp.Members[i].IsKeeper) { currentIdx = i; break; }
        }
        if (currentIdx == -1) currentIdx = grp.Members.Count - 1;
        var nextIdx = (currentIdx + 1) % grp.Members.Count;
        for (int i = 0; i < grp.Members.Count; i++)
        {
            grp.Members[i].IsKeeper = (i == nextIdx);
        }
    }

    private void OnGroupSkip(object sender, RoutedEventArgs e)
    {
        var grp = GroupFromFlyoutItem(sender);
        if (grp != null) grp.IsSkipped = true;
    }

    private void OnGroupUnskip(object sender, RoutedEventArgs e)
    {
        var grp = GroupFromFlyoutItem(sender);
        if (grp != null) grp.IsSkipped = false;
    }

    private async void OnGroupTrashNow(object sender, RoutedEventArgs e)
    {
        if (System.Threading.Interlocked.CompareExchange(ref _trashInFlight, 1, 0) != 0) return;
        try { await TrashGroupAsync(sender); }
        finally { System.Threading.Interlocked.Exchange(ref _trashInFlight, 0); }
    }

    private async System.Threading.Tasks.Task TrashGroupAsync(object sender)
    {
        var grp = GroupFromFlyoutItem(sender);
        if (grp == null) return;
        IReadOnlyList<ExactCleanupGroupRequest> requests;
        long bytes;
        try
        {
            requests = SnapshotExactGroups([grp]);
            bytes = checked(requests.Sum(group => group.Victims.Sum(victim => victim.SizeBytes)));
        }
        catch (Exception ex)
        {
            await ShowAlertAsync("Selection needs review", ex.Message);
            return;
        }
        var ids = requests.SelectMany(group => group.Victims).Select(victim => victim.FileId).ToList();
        if (ids.Count == 0) return;
        var confirm = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = $"Move {ids.Count:N0} file{(ids.Count == 1 ? "" : "s")} to the Recycle Bin?",
            Content = $"The extra copies in this group ({FormatSize(bytes)}) go to the Recycle Bin. The copy marked KEEP stays.",
            PrimaryButtonText = "Move to Recycle Bin",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        if (await confirm.ShowAsync() != ContentDialogResult.Primary) return;
        ExactCleanupProof proof;
        try
        {
            proof = await ExactCleanupProofBuilder.BuildAsync(requests, null, CancellationToken.None);
        }
        catch (Exception ex)
        {
            await ShowAlertAsync("Exact verification failed", ex.Message);
            return;
        }
        if (proof.Rejections.Count > 0 || proof.Identities.Count != ids.Count)
        {
            await ShowAlertAsync("Files changed", "Some of the chosen files changed since the scan and no longer match the copy marked KEEP. Press Check again and look over the group before trying again.");
            return;
        }
        Func<IDisposable?> beforeSend = () => Services.UndoStack.CaptureNextBulkResult(
            "trashFiles:",
            $"trash {ids.Count} duplicate{(ids.Count == 1 ? "" : "s")}",
            async batchId =>
            {
                if (string.IsNullOrEmpty(batchId)) return false;
                try { return await ViewModels.EngineClient.Instance.RestoreFromTrashAsync(batchId); }
                catch { return false; }
            },
            Services.ChangePage.Cleanup);

        // Await the engine reply: surface partial/total failure and only refresh on a clean run, so a per-group trash can't falsely look done.
        try
        {
            var result = await ViewModels.EngineClient.Instance.WaitForBulkActionResultAsync(
                "trashFiles",
                () => ViewModels.EngineClient.Instance.TrashExactFilesAsync(proof.Identities),
                timeout: Services.BulkActionTimeout.ForTrash(ids.Count),
                beforeSend: beforeSend);
            if (result.Failed > 0 || !BulkActionResultTruth.ConfirmsExactSuccess(result, ids))
            {
                await ShowAlertAsync(
                    "Some files weren't moved",
                    result.Failed == 0
                        ? "FileID couldn't confirm every chosen file. Press Check again before retrying."
                        : $"{result.Succeeded:N0} moved to the Recycle Bin. {Services.TrashFailureText.Summary(result)}");
                if (result.Succeeded > 0) await ViewModel.RefreshAsync(CancellationToken.None);
                return;
            }
        }
        catch (TimeoutException)
        {
            await ShowAlertAsync(
                "Couldn't confirm the move",
                "FileID couldn't tell whether the files reached the Recycle Bin. Look in the Recycle Bin, then press Check again before retrying.");
            return;
        }
        catch (Exception ex)
        {
            await ShowAlertAsync("Couldn't move the files", $"The chosen files weren't moved to the Recycle Bin. {ex.Message}");
            return;
        }
        ShowTrashResult(ids.Count, bytes);
        await ViewModel.RefreshAsync(CancellationToken.None);
    }

    // Dismissible alert so a partial or failed bulk trash never looks successful.
    private async System.Threading.Tasks.Task ShowAlertAsync(string title, string body)
    {
        try
        {
            if (_unloaded || XamlRoot is null)
            {
                DebugLog.Warn($"CleanupView.ShowAlertAsync: XamlRoot null/unloaded ({title}); skipping dialog.");
                return;
            }
            var dialog = new ContentDialog
            {
                XamlRoot = XamlRoot,
                Title = title,
                Content = body,
                CloseButtonText = "OK",
                DefaultButton = ContentDialogButton.Close,
            };
            await dialog.ShowAsync();
        }
        catch (Exception ex)
        {
            DebugLog.Warn($"CleanupView.ShowAlertAsync({title}) threw: " + ex.Message);
        }
    }

    public event PropertyChangedEventHandler? PropertyChanged;
    private void OnPropertyChanged(string name)
    {
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
        if (name == nameof(HeaderStats))
        {
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(DeleteButtonText)));
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(DeleteButtonEnabled)));
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(DeleteButtonTip)));
        }
    }

    public string DeleteButtonText
    {
        get
        {
            int files = 0;
            long bytes = 0;
            foreach (var g in ViewModel.Groups)
            {
                if (g.IsSkipped) continue;
                foreach (var m in CleanupSelectionPolicy.SelectedVictims(g))
                {
                    files++;
                    bytes += m.SizeBytes;
                }
            }
            return FormatDeleteButton(files, bytes);
        }
    }

    internal static string FormatDeleteButton(int files, long bytes)
        => files == 0 ? "Move to Recycle Bin" : $"Move {files:N0} to Recycle Bin · {FormatSize(bytes)}";

    internal static string FormatTrashResult(int files, long bytes)
        => $"Moved {files:N0} file{(files == 1 ? "" : "s")} to the Recycle Bin · freed {FormatSize(bytes)}";

    public bool DeleteButtonEnabled => SelectedVictimCount() > 0 && TrashReadOnlyReason() is null;

    public string DeleteButtonTip => TrashReadOnlyReason() ?? (SelectedVictimCount() > 0
        ? "Move the chosen copies to the Recycle Bin. You can put them back from the Recycle Bin."
        : ViewModel.Groups.Count == 0
            ? "No extra copies to move yet"
            : "Choose the copies to remove first: pick which copy to keep in each group, or use Select all extra copies.");

    private string? TrashReadOnlyReason() => CleanupSelectionPolicy.ReadOnlyReason(ViewModel.Groups, AppViewModel.Instance.ReadOnlyWrites);

    private const string GroupTrashNowTip = "Move every copy in this group except KEEP to the Recycle Bin";

    private int SelectedVictimCount()
    {
        int files = 0;
        foreach (var g in ViewModel.Groups)
        {
            if (g.IsSkipped) continue;
            files += CleanupSelectionPolicy.SelectedVictims(g).Length;
        }
        return files;
    }

    private void ShowTrashResult(int files, long bytes)
    {
        if (_unloaded) return;
        TrashResultText.Text = FormatTrashResult(files, bytes);
        TrashResultText.Visibility = Visibility.Visible;
    }
}
