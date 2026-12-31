using FileID.IpcSchema;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace FileID.Views.Workbenches;

internal sealed class CatalogWorkbench : WorkbenchPanel
{
    private const int EagerThumbnails = 30;
    private readonly TextBox _query = new() { PlaceholderText = "Search files, videos, or moments", MaxLength = 2000, MinWidth = 0, MinHeight = 44 };
    private readonly ComboBox _mode = new() { ItemsSource = new[] { "Keyword", "Balanced", "Meaning" }, SelectedIndex = 0 };
    private readonly CalendarDatePicker _from = new() { PlaceholderText = "From", HorizontalAlignment = HorizontalAlignment.Stretch, MinWidth = 0 };
    private readonly CalendarDatePicker _to = new() { PlaceholderText = "To", HorizontalAlignment = HorizontalAlignment.Stretch, MinWidth = 0 };
    private readonly Button _anyDate;
    private readonly ListView _hits = new() { SelectionMode = ListViewSelectionMode.Multiple };
    private readonly ListView _chapters = new() { Height = 140 };
    private readonly ListView _jobs = new() { Height = 150 };
    private readonly ComboBox _timelineMode = new() { ItemsSource = new[] { "Quick", "Detailed" }, SelectedIndex = 0, Width = 200 };
    private readonly TextBox _title = new() { PlaceholderText = "Chapter title", MaxLength = 200 };
    private readonly TextBox _summary = new() { PlaceholderText = "Description", MaxLength = 4000 };
    private readonly NumberBox _start = new() { Header = "Start seconds", Value = 0, Minimum = 0, Width = 160 };
    private readonly NumberBox _end = new() { Header = "End seconds", Value = 0, Minimum = 0, Width = 160 };
    private readonly EvidencePanel _evidence;
    private readonly MomentTimeline _timeline;
    private readonly TextBlock _coverage = Text("Pick a result to play it, see which parts FileID has looked at, and add or fix chapters.");
    private readonly HashSet<(string ID, double UpdatedAt)> _refreshedTimelineJobs = new();
    private long _detailRevision;
    private readonly Button _pause;
    private readonly Button _cancel;
    private readonly Button _resume;
    private readonly Button _bestTakes;
    private readonly Button _askChat;
    private readonly DispatcherTimer _poll = new() { Interval = TimeSpan.FromSeconds(3) };
    private readonly DispatcherTimer _playhead = new() { Interval = TimeSpan.FromMilliseconds(250) };
    private bool _polling;
    private long _jobsRevision;
    private string? _editingID;
    private readonly TextBlock _resultsCount = Meta(HitPresentation.ResultsMeta(0, searched: false));
    private readonly ProgressBar _searchBar = new() { IsIndeterminate = true, Width = 80, Visibility = Visibility.Collapsed };
    private readonly TextBlock _hitsEmpty = Meta("No matches. Try another word or clear the date filter.");
    private readonly Grid _notice;
    private readonly MediaChoices _choices = new();
    private readonly TextBlock _browseTitle = Text("Enter a file name or a phrase to search your library.");
    private readonly Image _still = new() { Height = 280, Stretch = Stretch.Uniform, Visibility = Visibility.Collapsed };
    private readonly StackPanel _videoTools = new() { Spacing = 8 };
    private readonly Border _playerPanel;
    private readonly Border _chaptersPanel;
    private readonly TextBlock _playerName;
    private readonly TextBlock _playerFolder;
    private readonly TextBlock _playerMeta;
    private readonly Brush _text1 = ThemeHelper.GetBrushSafe("Text1Brush");
    private readonly Brush _text2 = ThemeHelper.GetBrushSafe("Text2Brush");
    private readonly Brush _text3 = ThemeHelper.GetBrushSafe("Text3Brush");
    private readonly Brush _ai = ThemeHelper.GetBrushSafe("AiBrush");
    private readonly Brush _thumbFill = ThemeHelper.GetBrushSafe("WhiteSubtleFillBrush");
    private readonly Dictionary<Grid, (Image Image, string Path)> _pendingThumbs = new();
    private ThumbnailService? _thumbs;
    private IReadOnlyList<CatalogHit> _lastHits = Array.Empty<CatalogHit>();
    private long? _searchedScope;
    private int _recentRevision;
    private bool _scopeSearchPending;
    private bool _detailRefreshPending;
    private IReadOnlyList<CatalogChapter> _chapterList = Array.Empty<CatalogChapter>();
    private CatalogHit? _selectedHit;
    private TimelineTracks _tracks = TimelineTracks.Empty;
    private long _tracksRevision;
    private long? _fileID;

    public CatalogWorkbench() : base("Search & Moments")
    {
        _evidence = new EvidencePanel(message => Status.Text = message);
        _evidence.HideLabel();
        _evidence.PlayerChanged += (_, _) => DebugLog.SafeRun("CatalogWorkbench.PlayerChanged", OnPlayerChanged);
        _timeline = new MomentTimeline(seconds => _ = DebugLog.SafeRunAsync("CatalogWorkbench.Seek", () => _evidence.SeekAsync(seconds)));

        _query.Padding = new Thickness(10, 11, 8, 8);
        _query.KeyDown += (_, e) =>
        {
            if (e.Key != Windows.System.VirtualKey.Enter) return;
            e.Handled = true;
            Run(SearchAsync);
        };
        _mode.HorizontalAlignment = HorizontalAlignment.Stretch;
        var searchTop = new StackPanel { Spacing = 8, Padding = new Thickness(14, 16, 14, 8) };
        var searchControls = new Grid { ColumnSpacing = 8 };
        searchControls.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        searchControls.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var search = Primary(ActionButton("Search", SearchAsync));
        search.MinHeight = 44;
        ToolTipService.SetToolTip(_mode, "Keyword works without a model. Balanced and Meaning need the Search by description model.");
        ToolTipService.SetToolTip(_timelineMode, "Quick looks at one frame every few seconds. Detailed watches short sequences and listens for speech, and takes longer.");
        var findMoments = Primary(ActionButton("Find moments", EnqueueTimelineAsync));
        findMoments.MinHeight = 40;
        ToolTipService.SetToolTip(findMoments, "Watch the chosen videos and suggest chapters. Uses the description model; if it isn't ready, describe one file on the Describe Files page first.");
        Grid.SetColumn(search, 1);
        searchControls.Children.Add(_query);
        searchControls.Children.Add(search);
        searchTop.Children.Add(searchControls);
        var searchOptions = new Expander { HorizontalAlignment = HorizontalAlignment.Stretch, Header = "Search filters", IsExpanded = false };
        var optionsContent = new StackPanel { Spacing = 8, Padding = new Thickness(0, 8, 0, 2) };
        optionsContent.Children.Add(Meta("Search using"));
        optionsContent.Children.Add(_mode);
        optionsContent.Children.Add(BuildDateFilter(out _anyDate));
        searchOptions.Content = optionsContent;
        searchTop.Children.Add(searchOptions);

        _bestTakes = Secondary(new Button { Content = "Best Takes", MinHeight = 44, IsEnabled = false });
        ToolTipService.SetToolTip(_bestTakes, TakeGroupsPolicy.SearchTooltip(_lastHits));
        _bestTakes.Click += (_, _) => DebugLog.SafeRun("CatalogWorkbench.BestTakes", () =>
        {
            if (TakeGroupsPolicy.CanOpenFromSearch(_lastHits)) AppViewModel.Instance.RequestBestTakes(_lastHits);
        });
        _askChat = Ghost(new Button { Content = "Ask about these", MinHeight = 44, IsEnabled = false });
        ToolTipService.SetToolTip(_askChat, "Open Chat with these results attached (Ctrl+click picks some, Shift+click a range)");
        _askChat.Click += (_, _) => DebugLog.SafeRun("CatalogWorkbench.AskChat", AskChat);
        var resultsRow = new Grid { ColumnSpacing = 12, Padding = new Thickness(12, 0, 12, 8) };
        resultsRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        resultsRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        _resultsCount.FontSize = 12;
        _resultsCount.VerticalAlignment = VerticalAlignment.Center;
        _searchBar.Width = 64;
        _searchBar.HorizontalAlignment = HorizontalAlignment.Stretch;
        _searchBar.VerticalAlignment = VerticalAlignment.Center;
        var resultMeta = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, VerticalAlignment = VerticalAlignment.Center };
        resultMeta.Children.Add(_resultsCount);
        resultMeta.Children.Add(_searchBar);
        var resultActions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6, HorizontalAlignment = HorizontalAlignment.Right };
        resultActions.Children.Add(_askChat);
        resultActions.Children.Add(_bestTakes);
        Grid.SetColumn(resultActions, 1);
        resultsRow.Children.Add(resultMeta);
        resultsRow.Children.Add(resultActions);
        _askChat.Visibility = _bestTakes.Visibility = _hitsEmpty.Visibility = Visibility.Collapsed;
        _resultsCount.Visibility = Visibility.Collapsed;
        searchTop.Children.Add(resultsRow);

        var resultsPane = new Grid();
        resultsPane.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        resultsPane.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        resultsPane.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        var hairline = new Border { Height = 1, Background = ThemeHelper.GetBrushSafe("HairlineBrush") };
        _hits.Height = double.NaN;
        _hits.Padding = new Thickness(6, 8, 6, 8);
        _hitsEmpty.TextAlignment = TextAlignment.Center;
        _hitsEmpty.Margin = new Thickness(24);
        _hitsEmpty.VerticalAlignment = VerticalAlignment.Center;
        _hitsEmpty.IsHitTestVisible = false;
        Grid.SetRow(hairline, 1);
        Grid.SetRow(_hits, 2);
        Grid.SetRow(_hitsEmpty, 2);
        resultsPane.Children.Add(searchTop);
        resultsPane.Children.Add(hairline);
        resultsPane.Children.Add(_hits);
        resultsPane.Children.Add(_hitsEmpty);
        UseSidePane(resultsPane, 360, paneOnLeft: true, stackFirst: true);

        _notice = new Grid();
        var browse = new StackPanel { Spacing = 14 };
        _browseTitle.FontSize = 26;
        UseFont(_browseTitle, "DisplayFontFamily");
        browse.Children.Add(_browseTitle);
        browse.Children.Add(_choices);
        _notice.Children.Add(browse);
        Inputs.Children.Add(_notice);

        _playerName = TextLine("", 13, _text1, "MonoFontFamily");
        _playerName.FontWeight = Microsoft.UI.Text.FontWeights.Medium;
        _playerName.IsTextSelectionEnabled = true;
        _playerFolder = TextLine("", 11, _text3, "MonoFontFamily");
        _playerMeta = TextLine("", 12, _text3);
        var fileBlock = new StackPanel { Spacing = 3 };
        fileBlock.Children.Add(_playerName);
        fileBlock.Children.Add(_playerFolder);
        _videoTools.Children.Add(_timeline);
        _videoTools.Children.Add(_coverage);
        _videoTools.Children.Add(Row(_timelineMode, findMoments, Ghost(ActionButton("Refresh chapters", RefreshDetailAsync))));
        _videoTools.Children.Add(Meta("Find moments suggests chapters. Detailed analysis takes longer and can also use speech search."));
        _playerPanel = V3Panel("Preview", _playerMeta, fileBlock, _still, _evidence, _videoTools);
        _playerPanel.Visibility = Visibility.Collapsed;
        Inputs.Children.Add(_playerPanel);

        var undo = Ghost(ActionButton("Undo last edit", ct => MutateAsync(CatalogRequest("undoChapterEdit", fileID: RequireFile()), ct)));
        var addChapter = Secondary(ActionButton("+ Add chapter", _ => { ResetEditor(); return Task.CompletedTask; }));
        _chaptersPanel = V3Panel("Chapters", Row(undo, addChapter),
            Meta("Suggested chapters are drafts. Review them before saving."),
            _chapters,
            SectionLabel("Edit chapter"),
            _title,
            _summary,
            Row(_start, _end),
            Row(Primary(ActionButton("Save chapter", SaveAsync)), Ghost(ActionButton("Delete chapter", DeleteAsync))),
            Meta("Chapters are saved in FileID. The video file itself is never changed."));
        _chaptersPanel.Visibility = Visibility.Collapsed;
        Inputs.Children.Add(_chaptersPanel);

        _pause = Secondary(ActionButton("Pause", ct => JobAsync("pauseJob", ct)));
        _cancel = Ghost(ActionButton("Cancel", ct => JobAsync("cancelJob", ct)));
        _resume = Styled(ActionButton("Resume", ct => JobAsync("resumeJob", ct)), "ShellSecondaryButtonStyle");
        ToolTipService.SetToolTip(_resume, "Resume or retry the selected job");
        var jobsContent = new StackPanel { Spacing = 8, Padding = new Thickness(0, 8, 0, 0) };
        jobsContent.Children.Add(Row(Ghost(ActionButton("Refresh", RefreshJobsAsync))));
        jobsContent.Children.Add(Meta("Progress shows finished work, not event-detection coverage. FileID reviews video frames, so it can miss very short moments."));
        jobsContent.Children.Add(_jobs);
        jobsContent.Children.Add(Row(_pause, _resume, _cancel));
        Inputs.Children.Add(new Expander { HorizontalAlignment = HorizontalAlignment.Stretch, Header = "Video analysis jobs", IsExpanded = false, Content = jobsContent });
        _hits.ContainerContentChanging += (_, args) => DebugLog.SafeRun("CatalogWorkbench.RowRealized", () =>
        {
            if (!args.InRecycleQueue && args.Item is Grid row) LoadRowThumb(row);
        });
        _hits.SelectionChanged += (_, e) => DebugLog.SafeRun("CatalogWorkbench.HitSelected", () =>
        {
            SyncAskChat();
            if ((e.AddedItems.LastOrDefault() ?? _hits.SelectedItems.LastOrDefault()) is not FrameworkElement { Tag: CatalogHit hit })
            {
                _fileID = null;
                SelectHit(null);
                return;
            }
            if (_fileID == hit.FileID && ReferenceEquals(_selectedHit, hit)) return;
            _fileID = hit.FileID;
            SelectHit(hit);
            ResetEditor();
            _chapters.ItemsSource = null;
            if (!TakeGroupsPolicy.IsVideoPath(hit.Path))
            {
                _detailRefreshPending = false;
                Status.Text = "";
                return;
            }
            if (Busy) _detailRefreshPending = true;
            else Run(RefreshDetailAsync);
        });
        _chapters.SelectionChanged += (_, _) =>
        {
            if (_chapters.SelectedItem is not ChapterItem item) return;
            var chapter = item.Chapter;
            _editingID = chapter.Id;
            _title.Text = chapter.Title;
            _summary.Text = chapter.Summary;
            _start.Value = chapter.StartSeconds;
            _end.Value = chapter.EndSeconds;
        };
        _jobs.SelectionChanged += (_, _) => UpdateControls();
        _poll.Tick += (_, _) => _ = PollAsync();
        _playhead.Tick += (_, _) => DebugLog.SafeRun("CatalogWorkbench.Playhead", TickPlayhead);
        UpdateControls();
    }

    internal void FocusSearch() => _query.Focus(FocusState.Keyboard);

    private Grid BuildDateFilter(out Button anyDate)
    {
        const string help = "Keeps matches taken in these days, or last changed when the taking date is unknown. FileID checks the best 100 matches.";
        AutomationProperties.SetName(_from, "Taken on or after");
        AutomationProperties.SetName(_to, "Taken on or before");
        AutomationProperties.SetHelpText(_from, help);
        AutomationProperties.SetHelpText(_to, help);
        ToolTipService.SetToolTip(_from, help);
        ToolTipService.SetToolTip(_to, help);
        anyDate = Ghost(new Button { Content = "Any date", Visibility = Visibility.Collapsed });
        AutomationProperties.SetName(anyDate, "Clear the dates");
        anyDate.Click += (_, _) => DebugLog.SafeRun("CatalogWorkbench.AnyDate", () =>
        {
            _from.Date = null;
            _to.Date = null;
        });
        _from.DateChanged += (_, _) => DebugLog.SafeRun("CatalogWorkbench.FromChanged", SyncDateFilter);
        _to.DateChanged += (_, _) => DebugLog.SafeRun("CatalogWorkbench.ToChanged", SyncDateFilter);
        var row = new Grid { ColumnSpacing = 6 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Grid.SetColumn(_to, 1);
        Grid.SetColumn(anyDate, 2);
        row.Children.Add(_from);
        row.Children.Add(_to);
        row.Children.Add(anyDate);
        return row;
    }

    private void SyncDateFilter() =>
        _anyDate.Visibility = _from.Date is null && _to.Date is null ? Visibility.Collapsed : Visibility.Visible;

    private void OnMomentsQueryRequested(object? sender, EventArgs e)
        => DebugLog.SafeRun("CatalogWorkbench.OnMomentsQueryRequested", () => DispatcherQueue.TryEnqueue(UseMomentsQuery));

    private void UseMomentsQuery()
    {
        if (AppViewModel.Instance.TakeMomentsQuery() is not { } query) return;
        _query.Text = query;
        if (!string.IsNullOrWhiteSpace(query)) Run(ct => SearchAsync("keyword", ct));
    }

    private void OnAppScopeChanged(object? sender, System.ComponentModel.PropertyChangedEventArgs e)
        => DebugLog.SafeRun("CatalogWorkbench.OnAppScopeChanged", () =>
        {
            if (e.PropertyName != nameof(AppViewModel.Scope)) return;
            DebugLog.Info($"[ENGINE-SUB:CatalogWorkbench] {e.PropertyName}");
            DispatcherQueue.TryEnqueue(SearchInChosenLocation);
        });

    private void SearchInChosenLocation()
    {
        if (string.IsNullOrWhiteSpace(_query.Text))
        {
            RenderHits(Array.Empty<CatalogHit>(), searched: false);
            LoadRecent();
            return;
        }
        switch (MomentsScopePolicy.OnScopeChanged(_searchedScope, AppViewModel.Instance.Scope?.Root.Id, _query.Text, Busy))
        {
            case MomentsScopePolicy.Step.Search:
                Run(SearchAsync);
                break;
            case MomentsScopePolicy.Step.AfterCurrent:
                _scopeSearchPending = true;
                break;
        }
    }

    // Show useful, scoped results before the first query. A later search or location change wins.
    private void LoadRecent()
    {
        var revision = Interlocked.Increment(ref _recentRevision);
        var scope = AppViewModel.Instance.Scope;
        var ct = Lifetime;
        _ = DebugLog.SafeRunAsync("CatalogWorkbench.Recent", async () =>
        {
            var hits = await MediaChoices.RecentAsync(scope, ct);
            if (ct.IsCancellationRequested || revision != _recentRevision || scope != AppViewModel.Instance.Scope
                || !string.IsNullOrWhiteSpace(_query.Text) || hits.Length == 0)
            {
                return;
            }
            RenderHits(hits, searched: false);
            _resultsCount.Text = "Recent";
            _resultsCount.Visibility = Visibility.Visible;
        });
    }

    protected override void OnOpened()
    {
        AppViewModel.Instance.MomentsQueryRequested += OnMomentsQueryRequested;
        AppViewModel.Instance.PropertyChanged -= OnAppScopeChanged;
        AppViewModel.Instance.PropertyChanged += OnAppScopeChanged;
        UseMomentsQuery();
        _thumbs = ThumbnailService.Shared;
        if (string.IsNullOrWhiteSpace(_query.Text)) LoadRecent();
        _poll.Start();
        _ = PollAsync();
        if (_evidence.Player is not null) _playhead.Start();
    }

    protected override void OnClosed()
    {
        AppViewModel.Instance.MomentsQueryRequested -= OnMomentsQueryRequested;
        AppViewModel.Instance.PropertyChanged -= OnAppScopeChanged;
        _poll.Stop();
        _playhead.Stop();
        _thumbs = null;
    }

    protected override void UpdateControls()
    {
        var job = (_jobs.SelectedItem as JobItem)?.Job;
        _pause.IsEnabled = CatalogJobActions.CanPause(job?.State);
        _cancel.IsEnabled = CatalogJobActions.CanCancel(job?.State);
        _resume.IsEnabled = CatalogJobActions.CanResume(job?.Kind, job?.State);
        if (_detailRefreshPending && !Busy)
        {
            _detailRefreshPending = false;
            if (_fileID is not null) Run(RefreshDetailAsync);
        }
        if (MomentsScopePolicy.RunPending(_scopeSearchPending, _query.Text, Busy))
        {
            _scopeSearchPending = false;
            if (_searchedScope != AppViewModel.Instance.Scope?.Root.Id) Run(SearchAsync);
        }
    }
    private long RequireFile() => _fileID ?? throw new InvalidOperationException("Pick a result first.");
    private void ResetEditor() { _editingID = null; _title.Text = ""; _summary.Text = ""; _start.Value = 0; _end.Value = 0; }

    private IReadOnlyList<CatalogHit> AskTargets()
    {
        var picked = SelectedHits().ToArray();
        return (picked.Length > 0 ? picked : _lastHits).DistinctBy(hit => hit.FileID).ToArray();
    }

    private void AskChat()
    {
        var targets = AskTargets();
        AppViewModel.Instance.RequestChatScope(ChatSelectionPolicy.Selected(targets.Select(hit => hit.FileID), targets.Select(hit => ChatSelectionPolicy.KindOf(hit.Path)).ToArray()));
    }

    private void SyncAskChat()
    {
        var picked = SelectedHits().Any();
        var count = AskTargets().Count;
        _askChat.IsEnabled = count > 0;
        _askChat.Content = picked ? $"Ask about {count}" : "Ask about these";
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(_askChat, picked ? $"Ask Chat about the {count} selected results" : $"Ask Chat about all {count} results");
    }

    private IEnumerable<CatalogHit> SelectedHits() =>
        _hits.SelectedItems.OfType<FrameworkElement>().Select(row => row.Tag).OfType<CatalogHit>();

    private void RenderHits(IReadOnlyList<CatalogHit> hits, bool searched)
    {
        _lastHits = hits;
        _choices.Show(hits, hit =>
        {
            for (var i = 0; i < _hits.Items.Count; i++)
            {
                if (_hits.Items[i] is not Grid row || !ReferenceEquals(row.Tag, hit)) continue;
                _hits.SelectedIndex = i;
                _hits.ScrollIntoView(row);
                break;
            }
        }, Lifetime);
        _browseTitle.Text = hits.Count == 0
            ? (searched ? "Try a different search or change your filters." : "Enter a file name or a phrase to search your library.")
            : _choices.Visibility == Visibility.Visible
                ? (searched ? "Select a match to preview" : "Recent photos and videos")
                : "Select a file in the list to preview it.";
        _askChat.IsEnabled = hits.Count > 0;
        _askChat.Content = "Ask about these";
        _pendingThumbs.Clear();
        _hits.Items.Clear();
        for (var i = 0; i < hits.Count; i++)
        {
            var row = ResultRow(hits[i]);
            _hits.Items.Add(row);
            if (i < EagerThumbnails) LoadRowThumb(row);
        }
        _resultsCount.Text = HitPresentation.ResultsMeta(hits.Count, searched);
        _askChat.Visibility = hits.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        _bestTakes.Visibility = TakeGroupsPolicy.CanOpenFromSearch(hits) ? Visibility.Visible : Visibility.Collapsed;
        _resultsCount.Visibility = searched ? Visibility.Visible : Visibility.Collapsed;
        _hitsEmpty.Visibility = searched && hits.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        _bestTakes.IsEnabled = TakeGroupsPolicy.CanOpenFromSearch(hits);
        ToolTipService.SetToolTip(_bestTakes, TakeGroupsPolicy.SearchTooltip(hits));
    }

    private Grid ResultRow(CatalogHit hit)
    {
        var image = new Image { Stretch = Stretch.UniformToFill };
        var thumb = new Border
        {
            Width = 40,
            Height = 40,
            CornerRadius = new CornerRadius(6),
            Background = _thumbFill,
            VerticalAlignment = VerticalAlignment.Top,
            Margin = new Thickness(0, 2, 0, 0),
            Child = image,
        };
        AutomationProperties.SetAccessibilityView(thumb, AccessibilityView.Raw);
        var name = TextLine(HitPresentation.FileName(hit.Path), 12.5, _text1, "MonoFontFamily");
        name.FontWeight = Microsoft.UI.Text.FontWeights.Medium;
        var meta = TextLine(HitPresentation.ResultMeta(hit), 11.5, HitPresentation.IsSampled(hit) ? _ai : _text3);
        var text = new StackPanel { Spacing = 3, VerticalAlignment = VerticalAlignment.Center };
        text.Children.Add(name);
        text.Children.Add(meta);
        if (!string.IsNullOrWhiteSpace(hit.Text))
        {
            var snippet = TextLine(hit.Text, 12, _text2);
            snippet.TextWrapping = TextWrapping.Wrap;
            snippet.MaxLines = 2;
            text.Children.Add(snippet);
        }
        var row = new Grid { ColumnSpacing = 10, Padding = new Thickness(2, 7, 2, 7), Tag = hit };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        Grid.SetColumn(text, 1);
        row.Children.Add(thumb);
        row.Children.Add(text);
        AutomationProperties.SetName(row, HitPresentation.ResultSpoken(hit));
        AutomationProperties.SetHelpText(row, hit.Text);
        ToolTipService.SetToolTip(row, hit.Path);
        _pendingThumbs[row] = (image, hit.Path);
        return row;
    }

    private void LoadRowThumb(Grid row)
    {
        if (!_pendingThumbs.Remove(row, out var pending) || _thumbs is not { } thumbs) return;
        var ui = DispatcherQueue;
        var ct = Lifetime;
        _ = DebugLog.SafeRunAsync("CatalogWorkbench.Thumbnail", async () =>
        {
            var bitmap = await thumbs.RequestAsync(pending.Path, null, ct).ConfigureAwait(false);
            if (bitmap is null || ct.IsCancellationRequested) return;
            ui.TryEnqueue(() =>
            {
                if (!ct.IsCancellationRequested) pending.Image.Source = bitmap;
            });
        });
    }

    private void SelectHit(CatalogHit? hit)
    {
        _selectedHit = hit;
        _chapterList = Array.Empty<CatalogChapter>();
        _tracks = TimelineTracks.Empty;
        Interlocked.Increment(ref _tracksRevision);
        _evidence.Select(hit);
        _timeline.Reset();
        var selected = hit is not null;
        _notice.Visibility = selected ? Visibility.Collapsed : Visibility.Visible;
        _playerPanel.Visibility = selected ? Visibility.Visible : Visibility.Collapsed;
        bool video = hit is not null && TakeGroupsPolicy.IsVideoPath(hit.Path);
        _videoTools.Visibility = video ? Visibility.Visible : Visibility.Collapsed;
        _chaptersPanel.Visibility = video ? Visibility.Visible : Visibility.Collapsed;
        _still.Tag = null;
        _still.Source = null;
        _still.Visibility = Visibility.Collapsed;
        if (hit?.Kind == "image") _ = MediaChoices.LoadAsync(_still, hit.Path, Lifetime);
        if (hit is null) return;
        _playerName.Text = HitPresentation.FileName(hit.Path);
        _playerFolder.Text = HitPresentation.Folder(hit.Path);
        ToolTipService.SetToolTip(_playerName, hit.Path);
        ToolTipService.SetToolTip(_playerFolder, HitPresentation.Folder(hit.Path));
        _timeline.Visibility = TakeGroupsPolicy.IsVideoPath(hit.Path) ? Visibility.Visible : Visibility.Collapsed;
        _playerMeta.Text = HitPresentation.ResultMeta(hit);
        LoadTracks(hit);
    }

    private void LoadTracks(CatalogHit hit)
    {
        if (!TakeGroupsPolicy.IsVideoPath(hit.Path)) return;
        var revision = Interlocked.Increment(ref _tracksRevision);
        var fileID = hit.FileID;
        var ct = Lifetime;
        var ui = DispatcherQueue;
        _ = DebugLog.SafeRunAsync("CatalogWorkbench.Tracks", async () =>
        {
            TimelineTracks tracks;
            try
            {
                tracks = await Task.Run(async () =>
                {
                    await using var store = new ReadStore(AppPaths.DbPath);
                    await store.OpenAsync(ct).ConfigureAwait(false);
                    return await store.TimelineTracksAsync(fileID, ct).ConfigureAwait(false);
                }, ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                return;
            }
            ui.TryEnqueue(() =>
            {
                if (ct.IsCancellationRequested || revision != Interlocked.Read(ref _tracksRevision) || _fileID != fileID) return;
                _tracks = tracks;
                _timeline.SetTracks(tracks.Examined, tracks.Speech, KnownDuration());
            });
        });
    }

    private void OnPlayerChanged()
    {
        if (_evidence.Player is not null)
        {
            _playhead.Start();
            return;
        }
        _playhead.Stop();
        _timeline.Update(MomentTimelinePolicy.Duration(null, _chapterList, _tracks.Examined, _tracks.Speech), 0);
        if (_selectedHit is { } hit) _playerMeta.Text = HitPresentation.ResultMeta(hit);
    }

    private void TickPlayhead()
    {
        if (_evidence.Player is not { } player)
        {
            _playhead.Stop();
            return;
        }
        double natural;
        double position;
        try
        {
            var session = player.PlaybackSession;
            natural = session.NaturalDuration.TotalSeconds;
            position = session.Position.TotalSeconds;
        }
        catch (Exception ex) when (ex is ObjectDisposedException or System.Runtime.InteropServices.COMException)
        {
            _playhead.Stop();
            return;
        }
        _timeline.Update(MomentTimelinePolicy.Duration(natural, _chapterList, _tracks.Examined, _tracks.Speech), position);
        if (natural > 0) _playerMeta.Text = MomentTimelinePolicy.PlayerMeta(position, natural);
    }

    private double KnownDuration()
    {
        try
        {
            return MomentTimelinePolicy.Duration(_evidence.Player?.PlaybackSession.NaturalDuration.TotalSeconds, _chapterList, _tracks.Examined, _tracks.Speech);
        }
        catch (Exception ex) when (ex is ObjectDisposedException or System.Runtime.InteropServices.COMException)
        {
            return MomentTimelinePolicy.Duration(null, _chapterList, _tracks.Examined, _tracks.Speech);
        }
    }

    private Task SearchAsync(CancellationToken ct) => SearchAsync(_mode.SelectedIndex switch
    {
        1 => "hybrid",
        2 => "semantic",
        _ => "keyword",
    }, ct);
    private async Task SearchAsync(string mode, CancellationToken ct)
    {
        if (string.IsNullOrWhiteSpace(_query.Text)) throw new InvalidOperationException("Type a word to search for first.");
        Interlocked.Increment(ref _recentRevision);
        (double? From, double? To) dates = default;
        var dateNote = "";
        await UI(() =>
        {
            dates = SearchDateRange.Unix(_from.Date, _to.Date);
            dateNote = SearchDateRange.Describe(_from.Date, _to.Date);
        }, ct);
        await UI(() =>
        {
            _resultsCount.Visibility = Visibility.Collapsed;
            _searchBar.Visibility = Visibility.Visible;
        }, ct);
        CatalogResponse result;
        try
        {
            var scope = AppViewModel.Instance.Scope?.Root.Id;
            await UI(() => _searchedScope = scope, ct);
            result = await Engine.CatalogSearchAsync(_query.Text, mode, dates.From, dates.To, scope, ct);
        }
        finally
        {
            await UI(() =>
            {
                _searchBar.Visibility = Visibility.Collapsed;
                _resultsCount.Visibility = Visibility.Visible;
            }, ct);
        }
        await UI(() =>
        {
            Status.Text = result.Message ?? (result.Status != "ok" ? "Search didn't finish." : "");
            if (result.Status != "ok" && mode != "keyword") Status.Text += " Try Keyword instead.";
            if (dateNote.Length > 0) Status.Text = $"{Status.Text} {dateNote}.".Trim();
            IReadOnlyList<CatalogHit> hits = result.Status == "ok" ? result.Hits : Array.Empty<CatalogHit>();
            RenderHits(hits, searched: true);
            _fileID = null;
            Interlocked.Increment(ref _detailRevision);
            _coverage.Text = "Pick a result to play it, see which parts FileID has looked at, and add or fix chapters.";
            SelectHit(null);
            _chapters.ItemsSource = null;
            ResetEditor();
        }, ct);
    }
    private async Task RefreshDetailAsync(CancellationToken ct)
    {
        var file = RequireFile();
        var revision = Interlocked.Increment(ref _detailRevision);
        var result = await Engine.CatalogAsync(CatalogRequest("detail", fileID: file), ct);
        await UI(() =>
        {
            if (_fileID != file || revision != Interlocked.Read(ref _detailRevision)) return;
            Status.Text = result.Message ?? (result.Status == "ok" ? "Chapters loaded." : "Couldn't load chapters.");
            _coverage.Text = result.Chapters.Count == 0
                ? "No chapters yet. Press Find moments for suggestions, or add your own."
                : $"{result.Chapters.Count} chapter{(result.Chapters.Count == 1 ? "" : "s")} · {result.Chapters.Count(chapter => chapter.Stale)} out of date · {result.Chapters.Count(chapter => !chapter.UserEdited)} suggested. Suggested chapters come from a few frames, so short moments can be missed. Check them before relying on them.";
            _chapters.ItemsSource = result.Chapters.Select(chapter => new ChapterItem(chapter)).ToArray();
            _chapterList = result.Status == "ok" ? result.Chapters : Array.Empty<CatalogChapter>();
            _timeline.SetChapters(_chapterList, KnownDuration());
            if (_selectedHit is { } selected && selected.FileID == file) LoadTracks(selected);
        }, ct);
    }
    private Task SaveAsync(CancellationToken ct)
    {
        var file = RequireFile();
        if (string.IsNullOrWhiteSpace(_title.Text) || !double.IsFinite(_start.Value) || !double.IsFinite(_end.Value)
            || _start.Value < 0 || _end.Value < _start.Value)
        {
            throw new InvalidOperationException("Type a title, and set the end time at or after the start.");
        }

        var chapter = new CatalogChapter(_editingID ?? Guid.NewGuid().ToString(), file, _start.Value, _end.Value,
            _title.Text, _summary.Text, "", "user", 1, true, false);
        return MutateAsync(CatalogRequest("saveChapter", chapter: chapter), ct);
    }
    private async Task DeleteAsync(CancellationToken ct)
    {
        if (_editingID is null) throw new InvalidOperationException("Pick a chapter first.");
        if (!await ConfirmAsync("Delete chapter?", "This removes the chapter from FileID. Undo last edit puts it back.")) return;
        await MutateAsync(CatalogRequest("deleteChapter", fileID: RequireFile(), chapterID: _editingID), ct);
    }
    private async Task MutateAsync(CatalogRequest request, CancellationToken ct)
    {
        var result = await Engine.CatalogAsync(request, ct);
        await UI(() => Status.Text = result.Message ?? (result.Status == "ok" ? "Chapter saved." : "Couldn't save the chapter."), ct);
        if (result.Status != "ok") return;
        await RefreshDetailAsync(ct);
        await UI(ResetEditor, ct);
    }
    private async Task EnqueueTimelineAsync(CancellationToken ct)
    {
        var mode = _timelineMode.SelectedIndex == 1 ? "moments" : "sampled";
        var request = CatalogJobActions.TimelineRequest(SelectedHits(), mode);
        var revision = Interlocked.Increment(ref _jobsRevision);
        var response = await Engine.CatalogAsync(request, ct);
        await UI(() =>
        {
            Status.Text = response.Message ?? (response.Status == "ok"
                ? "Finding moments. Progress shows under Video analysis."
                : $"Couldn't start finding moments ({response.Status}).");
            if (response.Status == "ok" && revision == Interlocked.Read(ref _jobsRevision)) ApplyJobs(response.Jobs);
        }, ct);
    }
    private async Task JobAsync(string action, CancellationToken ct)
    {
        if (_jobs.SelectedItem is not JobItem item) return;
        var request = CatalogJobActions.ControlRequest(action, item.Job);
        var revision = Interlocked.Increment(ref _jobsRevision);
        var result = await Engine.CatalogAsync(request, ct);
        await UI(() =>
        {
            Status.Text = result.Message ?? (result.Status == "ok" ? "Done." : "That didn't work. Try again in a moment.");
            if (result.Status == "ok" && revision == Interlocked.Read(ref _jobsRevision)) ApplyJobs(result.Jobs);
        }, ct);
    }
    private async Task RefreshJobsAsync(CancellationToken ct)
    {
        var revision = Interlocked.Increment(ref _jobsRevision);
        var result = await Engine.CatalogAsync(CatalogRequest("jobs"), ct);
        var refreshDetail = false;
        await UI(() =>
        {
            if (revision != Interlocked.Read(ref _jobsRevision)) return;
            if (result.Status == "ok")
            {
                ApplyJobs(result.Jobs);
                refreshDetail = _fileID is { } file && result.Jobs.Any(job => job.Kind == "timelineSample"
                    && job.State == "completed" && job.FileIDs.Contains(file) && _refreshedTimelineJobs.Add((job.Id, job.UpdatedAt)));
            }
            else
            {
                Status.Text = result.Message ?? "Couldn't check progress just now.";
            }
        }, ct);
        if (refreshDetail && _fileID is not null) await RefreshDetailAsync(ct);
    }
    private async Task PollAsync()
    {
        if (_polling || Busy || Lifetime.IsCancellationRequested || !WindowShowing()) return;
        _polling = true;
        var ct = Lifetime;
        try { await RefreshJobsAsync(ct); }
        catch (OperationCanceledException) when (ct.IsCancellationRequested) { }
        catch (Exception ex) { await UI(() => Status.Text = ex.Message, ct); }
        finally { _polling = false; }
    }
    private static bool WindowShowing()
    {
        try
        {
            var window = FileID.App.HostWindow;
            if (window is null) return true;
            if (!window.Visible) return false;
            return window.AppWindow?.Presenter is not Microsoft.UI.Windowing.OverlappedPresenter
            {
                State: Microsoft.UI.Windowing.OverlappedPresenterState.Minimized
            };
        }
        catch (Exception ex) when (ex is System.Runtime.InteropServices.COMException or ObjectDisposedException or InvalidOperationException)
        {
            return true;
        }
    }

    private IReadOnlyList<CatalogJob> _shownJobs = Array.Empty<CatalogJob>();

    private void ApplyJobs(IReadOnlyList<CatalogJob> jobs)
    {
        if (_jobs.ItemsSource is not null && CatalogJobActions.SameJobs(_shownJobs, jobs)) return;
        _shownJobs = jobs;
        var selected = (_jobs.SelectedItem as JobItem)?.Job.Id;
        var items = jobs.Select(job => new JobItem(job)).ToArray();
        _jobs.ItemsSource = items;
        _jobs.SelectedItem = items.FirstOrDefault(item => item.Job.Id == selected);
        UpdateControls();
    }
    private sealed record ChapterItem(CatalogChapter Chapter)
    {
        public override string ToString() => $"{Chapter.StartSeconds:0.0}–{Chapter.EndSeconds:0.0}s · {Chapter.Title}"
            + (Chapter.Stale ? " · Out of date" : "")
            + (!Chapter.UserEdited ? " · Suggested, check it" : " · Edited by you")
            + $"\n{Chapter.Summary}\n{Chapter.ModelVersion} · confidence {Chapter.Confidence:P0}";
    }
    private sealed record JobItem(CatalogJob Job)
    {
        public override string ToString() => CatalogJobActions.RowText(Job);
    }
}
