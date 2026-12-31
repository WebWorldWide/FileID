// SidebarPipelineProgress code-behind. Five capsule segments plus the step line in the scan card (PipelineSteps); the stage comes from live engine signals over a DB-derived launch floor.

using System.ComponentModel;
using System.Threading.Tasks;
using FileID.IpcSchema;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace FileID.Views.Sidebar;

public sealed partial class SidebarPipelineProgress : UserControl
{
    private readonly Border[] _segments = new Border[PipelineSteps.Labels.Length];

    // Cached once in the ctor (UI thread): SyncStage fires ~10 Hz during a scan and must never allocate DispatcherObjects.
    private readonly Brush _goldBrush;
    private readonly Brush _aiBrush;
    private readonly Brush _delightBrush;
    private readonly Brush _doneBrush;
    private readonly Brush _pendingBrush;

    public SidebarPipelineProgress()
    {
        InitializeComponent();
        _goldBrush = FileID.Services.ThemeHelper.GetBrushSafe("GoldBrush");
        _aiBrush = FileID.Services.ThemeHelper.GetBrushSafe("AiBrush");
        _delightBrush = FileID.Services.ThemeHelper.GetBrushSafe("DelightBrush");
        _doneBrush = FileID.Services.ThemeHelper.GetBrushSafe("StepDoneBrush");
        _pendingBrush = FileID.Services.ThemeHelper.GetBrushSafe("StepPendingBrush");
        BuildStages();

        Loaded += (_, _) => SyncStage();
        EngineClient.Instance.PropertyChanged += OnEngineChanged;
        AppViewModel.Instance.PropertyChanged += OnAppChanged;
        Unloaded += (_, _) =>
        {
            EngineClient.Instance.PropertyChanged -= OnEngineChanged;
            AppViewModel.Instance.PropertyChanged -= OnAppChanged;
        };

        SeedFromPersistedState();
    }

    // DB-derived launch floor: true once the catalog holds files, so a relaunch shows Done before any live engine signal arrives.
    private bool _dbHasFiles;

    private void SeedFromPersistedState()
    {
        var ui = DispatcherQueue;
        _ = DebugLog.SafeRunAsync(nameof(SeedFromPersistedState), async () =>
        {
            bool derived = await Task.Run(async () =>
            {
                try
                {
                    await using var store = new ReadStore(AppPaths.DbPath);
                    await store.OpenAsync().ConfigureAwait(false);
                    if (!store.IsOpen) return false; // first launch: engine hasn't created the DB
                    var counts = await store.KindCountsAsync(default).ConfigureAwait(false);
                    int total = 0;
                    foreach (var n in counts.Values) total += n;
                    return total > 0;
                }
                catch
                {
                    return false; // locked/unreadable DB: leave the strip on live state
                }
            }).ConfigureAwait(false);

            if (!derived) return;
            ui.TryEnqueue(() =>
            {
                if (_dbHasFiles) return;
                _dbHasFiles = true;
                SyncStage();
            });
        });
    }

    private void BuildStages()
    {
        for (int i = 0; i < _segments.Length; i++)
        {
            StagesRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var segment = new Border
            {
                Height = 3,
                CornerRadius = new CornerRadius(1.5),
                Background = _pendingBrush,
            };
            Grid.SetColumn(segment, i);
            StagesRow.Children.Add(segment);
            _segments[i] = segment;
        }
    }

    private void OnEngineChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun("SidebarPipelineProgress.OnEngineChanged", () =>
        {
            if (e.PropertyName is nameof(EngineClient.Phase)
                              or nameof(EngineClient.LastFaceClustering)
                              or nameof(EngineClient.DeepAnalyzeComplete)
                              or nameof(EngineClient.DeepAnalyzeProgress)
                              or nameof(EngineClient.DeepAnalyzeStarting)
                              or nameof(EngineClient.QueueState)
                              or nameof(EngineClient.LastProgress))
            {
                DebugLog.Info($"[ENGINE-SUB:SidebarPipelineProgress] {e.PropertyName}");
                DispatcherQueue.TryEnqueue(SyncStage);
            }
        });

    // The floor is seeded once in the ctor and never re-derives, so blanking it here would grey the strip after a clear-then-repick of an intact library.
    private void OnAppChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun("SidebarPipelineProgress.OnAppChanged", () =>
        {
            if (e.PropertyName is nameof(AppViewModel.HasFolder)
                && !AppViewModel.Instance.HasFolder)
            {
                ReseedFloorFromDb();
            }
        });

    // Re-derive the persisted DB floor and APPLY it (raise OR lower — unlike SeedFromPersistedState, which only raises on launch) after a folder transition.
    private void ReseedFloorFromDb()
    {
        var ui = DispatcherQueue;
        _ = DebugLog.SafeRunAsync(nameof(ReseedFloorFromDb), async () =>
        {
            bool derived = await Task.Run(async () =>
            {
                try
                {
                    await using var store = new ReadStore(AppPaths.DbPath);
                    await store.OpenAsync().ConfigureAwait(false);
                    if (!store.IsOpen) return false; // wiped/absent DB
                    var counts = await store.KindCountsAsync(default).ConfigureAwait(false);
                    int total = 0;
                    foreach (var n in counts.Values) total += n;
                    return total > 0;
                }
                catch
                {
                    return false;
                }
            }).ConfigureAwait(false);

            ui.TryEnqueue(() =>
            {
                _dbHasFiles = derived;
                _lastRendered = null;
                SyncStage();
            });
        });
    }

    private (int Stage, Brush Accent, string Text)? _lastRendered;

    private void SyncStage()
    {
        var engine = EngineClient.Instance;
        var phase = engine.Phase ?? engine.LastProgress?.Phase;
        bool grouping = engine.QueueState?.Running?.Category == JobCategory.FaceCluster;
        bool captionsRunning = engine.DeepAnalyzeProgress is not null || engine.DeepAnalyzeStarting is not null;
        bool hasFiles = _dbHasFiles || engine.LastScanProcessedFiles > 0;

        int stage = PipelineSteps.Stage(phase, grouping, hasFiles);
        var text = PipelineSteps.StepText(stage, phase, captionsRunning);
        var accent = stage == PipelineSteps.Done ? _delightBrush
            : grouping || (captionsRunning && !PipelineSteps.ScanRunning(phase)) ? _aiBrush
            : _goldBrush;

        // LastProgress fires ~10 Hz throughout a scan while the strip changes only a handful of times.
        if (_lastRendered is { } last && last.Stage == stage && ReferenceEquals(last.Accent, accent) && last.Text == text) return;
        _lastRendered = (stage, accent, text);

        for (int i = 0; i < _segments.Length; i++)
        {
            _segments[i].Background = i == stage ? accent : i < stage ? _doneBrush : _pendingBrush;
        }

        StepText.Text = phase is ScanPhase.Cancelled or ScanPhase.Failed
            ? "Scan incomplete"
            : captionsRunning ? "Deep Analyze in progress"
            : stage == PipelineSteps.Done ? text
            : stage == 0 ? "Scan · Finding files" : $"Analyze · {PipelineSteps.Labels[stage]}";
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(this, StepText.Text);
    }
}
