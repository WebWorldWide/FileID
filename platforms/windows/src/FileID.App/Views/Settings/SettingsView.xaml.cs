// SettingsView code-behind.

using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using FileID.Services;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;

namespace FileID.Views.Settings;

public sealed partial class SettingsView : UserControl, INotifyPropertyChanged
{
    private bool _unloaded;
    private bool _initializingToggles;

    /// <summary>The shared installer singleton, so the model cards x:Bind to its slots and stay current when another sheet installs a model.</summary>
    internal Services.ModelInstallerService Svc => Services.ModelInstallerService.Instance;

    public SettingsView()
    {
        InitializeComponent();
        _cards =
        [
            new(AppearanceSection, "General", "appearance lava lamp background calm full off motion transparency text size small default large larger fonts accessibility display", 0, 0, 2),
            new(FoldersSection, "General", "organize folders granularity looser balanced tighter restart", 0, 1),
            new(DuplicatesSection, "General", "duplicates tag kept files cleanup remove copies", 1, 1),
            new(Overview, "General", "", 2),
            new(AboutSection, "General", "about fileid version privacy notice", 3),
            new(LocalAISection, "Local AI", "search by description images photos clip scene tags RAM++ install download local models", 0, 0),
            new(FaceGroupingHost, "Local AI", "face grouping recognition people privacy install download remove agreement", 0, 1),
            new(Catalog, "Local AI", "model catalog download benchmark deep analyze descriptions llm qwen inkling gemma mistral", 1),
            new(PerformanceSection, "Performance", "graphics gpu cpu inference provider acceleration override scan deep analyze auto detect", 0, 0, 2),
            new(EngineSection, "Performance", "engine version workers restart stop log folder", 0, 1),
            new(DiagnosticsSection, "Performance", "advanced diagnostics troubleshooting hardware memory cpu gpu npu power thumbnails refresh rescan scene tags re-tag", 1, 1),
            new(StorageSection, "Storage", "database models thumbnail cache folder paths show files", 0, 0),
            new(LocationsSection, "Storage", "locations library folders drives offline roots refresh", 0, 1),
            new(HistorySection, "Storage", "recent scans history skipped dates", 1),
        ];
        EngineClient.Instance.PropertyChanged += OnEngineChanged;
        Svc.PropertyChanged += OnInstallerChanged;
        Svc.Clip.PropertyChanged += OnSlotChanged;
        Svc.Arcface.PropertyChanged += OnSlotChanged;
        Svc.RamPlus.PropertyChanged += OnSlotChanged;
        Svc.FaceMesh.PropertyChanged += OnSlotChanged;
        Svc.DeepVlm.PropertyChanged += OnSlotChanged;
        Unloaded += (_, _) =>
        {
            _unloaded = true;
            AppViewModel.Instance.PropertyChanged -= OnSettingsQueryChanged;
            EngineClient.Instance.PropertyChanged -= OnEngineChanged;
            Svc.PropertyChanged -= OnInstallerChanged;
            Svc.Clip.PropertyChanged -= OnSlotChanged;
            Svc.Arcface.PropertyChanged -= OnSlotChanged;
            Svc.RamPlus.PropertyChanged -= OnSlotChanged;
            Svc.FaceMesh.PropertyChanged -= OnSlotChanged;
            Svc.DeepVlm.PropertyChanged -= OnSlotChanged;
        };
        FaceGroupingHost.Content = new FileID.Views.FaceGrouping.FaceGroupingCardControl();
        Loaded += (_, _) =>
        {
            AppViewModel.Instance.PropertyChanged -= OnSettingsQueryChanged;
            AppViewModel.Instance.PropertyChanged += OnSettingsQueryChanged;
            HydrateToggles();
            ShowSettings(resetScroll: false);
            // A model may have been installed from another sheet while this tab was inactive.
            try { Svc.Refresh(); } catch { }
            try { SyncInstallButtonStates(); } catch { }
            // Set()'s equality short-circuit can swallow PropertyChanged when Refresh() writes an unchanged status, so force the bindings.
            try { DispatcherQueue.TryEnqueue(() => Bindings.Update()); } catch { }
            try { _ = PopulateRecentScansAsync(); } catch { }
        };
    }

    private sealed record Card(FrameworkElement Element, string Category, string Keywords, int Row,
        int Column = -1, int RowSpan = 1);

    private readonly Card[] _cards;
    private bool _updatingSection;
    private readonly Windows.UI.ViewManagement.UISettings _uiSettings = new();

    private void OnSettingsQueryChanged(object? sender, PropertyChangedEventArgs args)
        => DebugLog.SafeRun(nameof(OnSettingsQueryChanged), () =>
        {
            if (!_unloaded && args.PropertyName == nameof(AppViewModel.SettingsQuery)) ShowSettings(resetScroll: true);
        });

    private void OnSettingsSizeChanged(object sender, SizeChangedEventArgs args)
    {
        if (IsLoaded && (args.NewSize.Width != args.PreviousSize.Width || (args.NewSize.Height >= 556) != (args.PreviousSize.Height >= 556))) ShowSettings(resetScroll: false);
    }

    private void OnSectionClicked(object sender, RoutedEventArgs e)
    {
        if (sender is not ButtonBase { Tag: string section }) return;
        AppViewModel.Instance.SettingsSection = section;
        ShowSettings(resetScroll: true);
    }

    private void OnSectionPicked(object sender, SelectionChangedEventArgs e)
    {
        if (_updatingSection || SectionPicker.SelectedItem is not ComboBoxItem { Content: string section }) return;
        AppViewModel.Instance.SettingsSection = section;
        ShowSettings(resetScroll: true);
    }

    private void OnClearFilter(object sender, RoutedEventArgs e)
    {
        AppViewModel.Instance.SettingsQuery = string.Empty;
        (App.HostWindow as MainWindow)?.FocusLibrarySearch();
    }

    private void ShowSettings(bool resetScroll)
    {
        var vm = AppViewModel.Instance;
        string query = vm.SettingsQuery.Trim();
        bool searching = query.Length != 0;
        double width = (ActualWidth - 48) / _uiSettings.TextScaleFactor;
        bool wide = !searching && width >= 884;
        bool compact = width < 480;
        ClearFilter.Visibility = searching ? Visibility.Visible : Visibility.Collapsed;
        Sections.Visibility = !searching && !compact ? Visibility.Visible : Visibility.Collapsed;
        SectionPicker.Visibility = !searching && compact ? Visibility.Visible : Visibility.Collapsed;
        _updatingSection = true;
        try
        {
            for (int i = 0; i < Sections.Children.Count; i++)
            {
                if (Sections.Children[i] is not ToggleButton button) continue;
                button.IsChecked = Equals(button.Tag, vm.SettingsSection);
                if (button.IsChecked == true) SectionPicker.SelectedIndex = i;
            }
        }
        finally { _updatingSection = false; }

        double cardWidth = wide ? (width - 16) / 2 : width;
        EngineActions.Orientation = cardWidth < 384 ? Orientation.Vertical : Orientation.Horizontal;
        ArrangeChoice(LavaModeRadios, cardWidth < 640);
        ArrangeChoice(TextSizeRadios, cardWidth < 680);
        ArrangeChoice(GranularityRadios, cardWidth < 510);
        TextSizeRadios.MaxColumns = cardWidth < 420 ? 2 : 4;
        GranularityRadios.MaxColumns = cardWidth < 344 ? 1 : 3;
        Cards.ColumnSpacing = wide ? 16 : 0;
        Cards.ColumnDefinitions[1].Width = wide ? new GridLength(1, GridUnitType.Star) : new GridLength(0);
        Cards.RowDefinitions.Clear();
        int visible = 0;
        foreach (var card in _cards)
        {
            var element = card.Element;
            bool show = searching
                ? SettingsSearch.MatchesFilter(query, card.Category + " " + card.Keywords)
                : card.Category == vm.SettingsSection;
            if (element == Overview) show = show && !searching && wide && ActualHeight >= 556;
            element.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
            if (!show) continue;
            int row = wide ? card.Row : visible;
            if (wide && element == AboutSection && Overview.Visibility == Visibility.Collapsed) row--;
            int rowSpan = wide ? card.RowSpan : 1;
            while (Cards.RowDefinitions.Count < row + rowSpan)
            {
                Cards.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            }
            Grid.SetRow(element, row);
            Grid.SetRowSpan(element, rowSpan);
            Grid.SetColumn(element, wide ? Math.Max(0, card.Column) : 0);
            Grid.SetColumnSpan(element, wide && card.Column < 0 ? 2 : 1);
            visible++;
        }
        EmptySearch.Visibility = visible == 0 ? Visibility.Visible : Visibility.Collapsed;
        if (searching && Catalog.Visibility == Visibility.Visible && visible == 1) Catalog.Open();
        if (searching && DiagnosticsSection.Visibility == Visibility.Visible && visible == 1)
            DiagnosticsSection.IsExpanded = true;
        if (resetScroll) SettingsScroll.ChangeView(null, 0, null, disableAnimation: true);
    }

    private static void ArrangeChoice(RadioButtons group, bool stacked)
    {
        Grid.SetRow(group, stacked ? 1 : 0);
        Grid.SetColumn(group, stacked ? 0 : 1);
        Grid.SetColumnSpan(group, stacked ? 2 : 1);
    }

    private async System.Threading.Tasks.Task PopulateRecentScansAsync()
    {
        var rows = await System.Threading.Tasks.Task.Run(() =>
        {
            var list = new System.Collections.Generic.List<(double started, double? completed, long total, string root, string? status, string? skipped)>();
            try
            {
                if (!System.IO.File.Exists(AppPaths.DbPath)) return list;
                using var conn = FileID.Sqlite.SqliteConnection.OpenReadOnly(AppPaths.DbPath, pooling: false);
                using var cmd = conn.CreateCommand();
                cmd.CommandText = """
                    SELECT started_at, completed_at, COALESCE(total_files, 0), COALESCE(root_path, ''), COALESCE(status, ''), skipped
                    FROM scan_sessions
                    ORDER BY started_at DESC
                    LIMIT 5
                    """;
                using var rdr = cmd.ExecuteReader();
                while (rdr.Read())
                {
                    list.Add((
                        rdr.IsDBNull(0) ? 0 : rdr.GetDouble(0),
                        rdr.IsDBNull(1) ? (double?)null : rdr.GetDouble(1),
                        rdr.IsDBNull(2) ? 0L : rdr.GetInt64(2),
                        rdr.IsDBNull(3) ? string.Empty : rdr.GetString(3),
                        rdr.IsDBNull(4) ? null : rdr.GetString(4),
                        rdr.IsDBNull(5) ? null : rdr.GetString(5)));
                }
            }
            catch { /* DB unavailable — leave list empty */ }
            return list;
        }).ConfigureAwait(true);

        if (_unloaded) return;
        // The view may have unloaded during the DB read; a throw here would fast-fail the dispatcher.
        try
        {
            if (rows.Count == 0)
            {
                RecentScansEmptyText.Visibility = Visibility.Visible;
                RecentScansList.ItemsSource = null;
                return;
            }
            RecentScansEmptyText.Visibility = Visibility.Collapsed;
            var items = new System.Collections.Generic.List<UIElement>();
            foreach (var (started, completed, total, root, status, skipped) in rows)
            {
                var startedDt = DateTimeOffset.FromUnixTimeSeconds((long)started).LocalDateTime;
                var when = startedDt.ToString("yyyy-MM-dd HH:mm");
                var dur = completed.HasValue && completed.Value > started
                    ? FormatDuration(completed.Value - started)
                    : (status == "running" ? "running…" : "—");
                // Failed and cancelled sessions must not read like clean completions.
                var statusNote = status switch
                {
                    "failed" => "  ·  failed",
                    "cancelled" => "  ·  cancelled",
                    _ => string.Empty,
                };
                var rootShort = string.IsNullOrEmpty(root)
                    ? "(unknown root)"
                    : System.IO.Path.GetFileName(root.TrimEnd('\\', '/'));
                if (items.Count == 0) LastScanLabel.Text = $"{when}{statusNote}";
                items.Add(RecentScanRow.Build($"• {when}  ·  {RecentScanText.FilesText(total, skipped)}  ·  {dur}{statusNote}  ·  {rootShort}", skipped));
            }
            RecentScansList.ItemsSource = items;
        }
        catch (Exception ex)
        {
            DebugLog.Warn("PopulateRecentScans UI update threw (view unloaded?): " + ex.Message);
        }
    }

    private static string FormatDuration(double seconds)
    {
        if (seconds < 1) return "<1s";
        if (seconds < 60) return $"{seconds:F0}s";
        var ts = TimeSpan.FromSeconds(seconds);
        if (ts.TotalHours >= 1) return $"{(int)ts.TotalHours}h{ts.Minutes:00}m";
        return $"{ts.Minutes}m{ts.Seconds:00}s";
    }

    /// <summary>Probes the engine's install sentinels (written atomically after a successful prewarm) and marks the ArcFace, CLIP and VLM slots installed when present.</summary>
    private void SyncInstallButtonStates()
    {
        // The engine installs SCRFD and ArcFace together under the "arcface" sentinel.
        if (SentinelExists("arcface") && Svc.Arcface.Status != Services.ModelInstallStatus.Installed)
        {
            DispatcherQueue.TryEnqueue(() =>
            {
                Svc.Arcface.Status = Services.ModelInstallStatus.Installed;
                Svc.Arcface.Fraction = 1.0;
            });
        }
        // CLIP needs both the image and the text encoder on disk.
        if (SentinelExists("mobileclip_s2") && SentinelExists("clip_text")
            && Svc.Clip.Status != Services.ModelInstallStatus.Installed)
        {
            DispatcherQueue.TryEnqueue(() =>
            {
                Svc.Clip.Status = Services.ModelInstallStatus.Installed;
                Svc.Clip.Fraction = 1.0;
            });
        }
        // Any supported VLM marks the shared onboarding slot installed.
        if ((SentinelExists("qwen2_5_vl_7b") || SentinelExists("qwen3_vl_4b")
             || SentinelExists("qwen3_vl_8b") || SentinelExists("gemma_3_4b")
             || SentinelExists("mistral_small_3_2"))
            && Svc.DeepVlm.Status != Services.ModelInstallStatus.Installed)
        {
            DispatcherQueue.TryEnqueue(() =>
            {
                Svc.DeepVlm.Status = Services.ModelInstallStatus.Installed;
                Svc.DeepVlm.Fraction = 1.0;
            });
        }
    }

    private static bool SentinelExists(string modelId) => SentinelProbe.Installed(modelId);

    private void OnInstallerChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (_unloaded) return;
        if (e.PropertyName is nameof(Services.ModelInstallerService.AllInstalled)
                           or nameof(Services.ModelInstallerService.IsBusy))
        {
            DispatcherQueue.TryEnqueue(() => { if (!_unloaded) Bindings.Update(); });
        }
    }

    private void OnSlotChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (_unloaded) return;
        DispatcherQueue.TryEnqueue(() => { if (!_unloaded) Bindings.Update(); });
    }

    private void OnEngineChanged(object? sender, PropertyChangedEventArgs e)
        => Services.DebugLog.SafeRun("SettingsView.OnEngineChanged", () =>
        {
            if (_unloaded) return;
            if (e.PropertyName is nameof(EngineClient.Info)
                or nameof(EngineClient.State))
            {
                Services.DebugLog.Info($"[ENGINE-SUB:SettingsView] {e.PropertyName}");
                OnPropertyChanged(nameof(EngineVersionText));
                OnPropertyChanged(nameof(WorkerCapText));
                OnPropertyChanged(nameof(GpuSummaryText));
                OnPropertyChanged(nameof(ExecutionProviderText));
                OnPropertyChanged(nameof(RecommendationText));
                OnPropertyChanged(nameof(RecommendationVisibility));
                OnPropertyChanged(nameof(CpuTopologyText));
                OnPropertyChanged(nameof(MemoryDiagnosticsText));
                OnPropertyChanged(nameof(GpuDiagnosticsText));
                OnPropertyChanged(nameof(PowerDiagnosticsText));
                OnPropertyChanged(nameof(ThumbnailDiagnosticsText));
            }
        });

    private void HydrateToggles()
    {
        _initializingToggles = true;
        try
        {
            var s = AppViewModel.Instance.Settings;
            CleanupAutoTagToggle.IsOn = s.CleanupAutoTagKept;
            SelectRadio(LavaModeRadios, s.LavaMode);
            SelectRadio(TextSizeRadios, s.TextSize);
            SelectRadio(GranularityRadios, s.RestructureGranularity);
            string current = s.GpuExecutionProviderOverride ?? "auto";
            for (int i = 0; i < ProviderCombo.Items.Count; i++)
            {
                if (ProviderCombo.Items[i] is ComboBoxItem item && item.Tag is string tag && tag == current)
                {
                    ProviderCombo.SelectedIndex = i;
                    break;
                }
            }
        }
        finally
        {
            _initializingToggles = false;
        }
    }

    private static void SelectRadio(RadioButtons radios, string tag)
    {
        for (int i = 0; i < radios.Items.Count; i++)
        {
            if (radios.Items[i] is RadioButton { Tag: string t } && t == tag)
            {
                radios.SelectedIndex = i;
                return;
            }
        }
    }

    private string? PickedRadio(RadioButtons radios)
        => _initializingToggles ? null : (radios.SelectedItem as RadioButton)?.Tag as string;

    private void OnLavaModeChanged(object sender, SelectionChangedEventArgs e)
        => DebugLog.SafeRun(nameof(OnLavaModeChanged), () =>
        {
            if (PickedRadio(LavaModeRadios) is not { } mode) return;
            var s = AppViewModel.Instance.Settings;
            s.LavaMode = mode;
            AppearanceApplier.Apply(s);
            s.Save();
        });

    private void OnTextSizeChanged(object sender, SelectionChangedEventArgs e)
        => DebugLog.SafeRun(nameof(OnTextSizeChanged), () =>
        {
            if (PickedRadio(TextSizeRadios) is not { } size) return;
            var s = AppViewModel.Instance.Settings;
            s.TextSize = size;
            AppearanceApplier.Apply(s);
            s.Save();
        });

    private void OnGranularityChanged(object sender, SelectionChangedEventArgs e)
        => DebugLog.SafeRun(nameof(OnGranularityChanged), () =>
        {
            if (PickedRadio(GranularityRadios) is not { } granularity) return;
            var s = AppViewModel.Instance.Settings;
            s.RestructureGranularity = granularity;
            s.Save();
        });

    private void OnCleanupAutoTagToggled(object sender, RoutedEventArgs e)
        => DebugLog.SafeRun(nameof(OnCleanupAutoTagToggled), () =>
        {
            if (_initializingToggles) return;
            var s = AppViewModel.Instance.Settings;
            s.CleanupAutoTagKept = CleanupAutoTagToggle.IsOn;
            s.Save();
        });
    private void OnProviderOverrideChanged(object sender, SelectionChangedEventArgs e)
        => DebugLog.SafeRun(nameof(OnProviderOverrideChanged), () =>
        {
            // SelectedIndex="0" raises SelectionChanged during InitializeComponent, before the saved value is seeded; persisting then would reset the override to "auto" on every open.
            if (!IsLoaded || _initializingToggles) return;
            if (ProviderCombo.SelectedItem is not ComboBoxItem item || item.Tag is not string tag) return;
            var s = AppViewModel.Instance.Settings;
            s.GpuExecutionProviderOverride = (tag == "auto") ? null : tag;
            s.Save();
        });

    public string EngineVersionText
    {
        get
        {
            // Info is null briefly after spawn even when State is Ready.
            var ec = EngineClient.Instance;
            var info = ec.Info;
            if (info is not null) return $"Engine v{info.Version} - PID {info.Pid}";
            return ec.State switch
            {
                EngineClient.LifecycleState.Ready => "Engine ready",
                EngineClient.LifecycleState.Starting => "Engine starting...",
                EngineClient.LifecycleState.Crashed => "Engine stopped (manual restart required)",
                _ => "Engine state unknown",
            };
        }
    }

    public string WorkerCapText
    {
        get
        {
            var info = EngineClient.Instance.Info;
            if (info is null) return "Worker pool: pending";
            var cores = info.Hardware?.PhysicalCpuCores;
            var coreText = cores.HasValue ? $" - {cores.Value} physical cores" : string.Empty;
            return $"Worker cap: {info.WorkerCap}{coreText} - {info.PhysicalMemoryGB:0.#} GB RAM";
        }
    }

    public string ModelAvailability
    {
        get
        {
            int count = 0;
            foreach (var status in new[] { Svc.Clip.Status, Svc.RamPlus.Status })
            {
                if (status == ModelInstallStatus.Installed) count++;
            }
            return count == 2 ? "Search and tags ready" : $"{count} of 2 photo features ready";
        }
    }

    public string GpuSummaryText
    {
        get
        {
            var hw = EngineClient.Instance.Info?.Hardware;
            if (hw is null) return "GPU detection pending…";
            var vendor = hw.GpuVendor switch
            {
                "nvidia" => "NVIDIA",
                "amd" => "AMD",
                "intel" => "Intel",
                "qualcomm" => "Qualcomm Snapdragon",
                "none" => "No discrete GPU detected",
                _ => "Other / generic GPU",
            };
            return string.IsNullOrEmpty(hw.AdapterName)
                ? vendor
                : hw.AdapterName.StartsWith(vendor, StringComparison.OrdinalIgnoreCase) ? hw.AdapterName : $"{vendor} \u00b7 {hw.AdapterName}";
        }
    }

    public string ExecutionProviderText
    {
        get
        {
            var hw = EngineClient.Instance.Info?.Hardware;
            if (hw is null) return string.Empty;
            return hw.ExecutionProvider switch
            {
                "fileid-nn-cpu" => "CPU — FileID's own runtime, the same on Windows, macOS and Linux",
                _ => hw.ExecutionProvider,
            };
        }
    }

    public string RecommendationText =>
        EngineClient.Instance.Info?.Hardware?.Recommendation ?? string.Empty;

    public Visibility RecommendationVisibility =>
        string.IsNullOrEmpty(RecommendationText) ? Visibility.Collapsed : Visibility.Visible;

    /// <summary>P/E core split when hybrid, plus logical thread count and the worker cap in effect.</summary>
    public string CpuTopologyText
    {
        get
        {
            var hw = EngineClient.Instance.Info?.Hardware;
            if (hw is null) return "Detection pending…";
            string topo = (hw.PCores > 0 && hw.ECores > 0)
                ? $"{hw.PCores}P + {hw.ECores}E (hybrid)"
                : (hw.PCores > 0 ? $"{hw.PCores} cores" : $"{hw.PhysicalCpuCores} cores");
            string logical = hw.LogicalCpuCores > 0 ? $" · {hw.LogicalCpuCores} logical threads" : string.Empty;
            string worker = hw.WorkerCap > 0 ? $" · worker cap {hw.WorkerCap}" : string.Empty;
            return $"{topo}{logical}{worker}";
        }
    }

    public string MemoryDiagnosticsText
    {
        get
        {
            var hw = EngineClient.Instance.Info?.Hardware;
            if (hw is null) return "Detection pending…";
            if (hw.RamTotalMb == 0 && hw.RamAvailableMb == 0)
            {
                return "(this engine does not report utilization metrics)";
            }
            string tier = string.IsNullOrEmpty(hw.MemoryTier) ? "unknown" : hw.MemoryTier;
            return $"{hw.RamAvailableMb / 1024.0:0.#} GB available of {hw.RamTotalMb / 1024.0:0.#} GB · tier: {tier}";
        }
    }

    public string GpuDiagnosticsText
    {
        get
        {
            var hw = EngineClient.Instance.Info?.Hardware;
            if (hw is null) return "Detection pending…";
            string vramStr = hw.VramMb > 0 ? $" · {hw.VramMb / 1024.0:0.#} GB VRAM" : string.Empty;
            string npuStr = hw.NpuPresent ? " · NPU present" : string.Empty;
            return $"{GpuSummaryText}{vramStr}{npuStr}";
        }
    }

    public string PowerDiagnosticsText
    {
        get
        {
            var hw = EngineClient.Instance.Info?.Hardware;
            if (hw is null) return "Detection pending…";
            if (string.IsNullOrEmpty(hw.PowerSource))
            {
                return "(this engine does not report utilization metrics)";
            }
            string source = hw.PowerSource switch
            {
                "ac" => "AC power",
                "battery" => "Battery",
                _ => "Unknown",
            };
            string battery = hw.BatteryPercent.HasValue ? $" · {hw.BatteryPercent.Value}% charge" : string.Empty;
            string profile = string.IsNullOrEmpty(hw.ActiveProfile) ? string.Empty : $" · profile: {hw.ActiveProfile}";
            return $"{source}{battery}{profile}";
        }
    }

    public string ThumbnailDiagnosticsText
    {
        get
        {
            var s = Services.ThumbnailService.Stats;
            return $"ok={s.RenderedOk} failed={s.RenderedFailed} fallback={s.FallbackUsed} dropped={s.DroppedDispatcher}\n" +
                   $"disk: hits={s.DiskHits} writes={s.DiskWrites} sweeps={s.DiskSweeps} cached={FileID.Services.ByteFormat.File(s.DiskBytes)}";
        }
    }

    public string SceneTaggingDiagnosticsText =>
        "Tags: CLIP zero-shot (source='auto', scan-time, fast) + manual VLM refinement.";

    private void OnRefreshDiagnosticsClicked(object sender, RoutedEventArgs e)
        => DebugLog.SafeRun(nameof(OnRefreshDiagnosticsClicked), () =>
        {
            OnPropertyChanged(nameof(CpuTopologyText));
            OnPropertyChanged(nameof(MemoryDiagnosticsText));
            OnPropertyChanged(nameof(GpuDiagnosticsText));
            OnPropertyChanged(nameof(PowerDiagnosticsText));
            OnPropertyChanged(nameof(SceneTaggingDiagnosticsText));
            OnPropertyChanged(nameof(ThumbnailDiagnosticsText));
        });

    // An incremental rescan skips up-to-date files, so re-tagging needs rescan=true on the current root.
    private async void OnForceRetagClicked(object sender, RoutedEventArgs e)
        => await DebugLog.SafeRunAsync(nameof(OnForceRetagClicked), async () =>
        {
            var vm = FileID.ViewModels.AppViewModel.Instance;
            var root = vm.FolderPath;
            if (string.IsNullOrWhiteSpace(root))
            {
                DebugLog.Info("[RETAG] no library folder scanned yet; nothing to re-tag.");
                return;
            }
            DebugLog.Info("[RETAG] force re-scan (re-tag) requested for the current library root.");
            await FileID.ViewModels.EngineClient.Instance
                .StartScanAsync(root!, vm.FolderDisplay, rescan: true)
                .ConfigureAwait(true);
        });

    public string AppVersionText
    {
        get
        {
            var version = typeof(SettingsView).Assembly.GetName().Version?.ToString(3) ?? "0.0.0";
            return $"FileID for Windows · v{version}";
        }
    }

    public string DbPathText => AppPaths.DbPath;
    public string ThumbCachePathText => AppPaths.ThumbsDir;
    public string ModelsPathText => AppPaths.ModelsDir;

    private void OnOpenLogsClicked(object sender, RoutedEventArgs e) => RevealInExplorer(AppPaths.LogsDir);
    private void OnShowDbFolderClicked(object sender, RoutedEventArgs e)
        => RevealInExplorer(System.IO.Path.GetDirectoryName(DbPathText) ?? AppPaths.LogsDir);
    private void OnShowThumbCacheClicked(object sender, RoutedEventArgs e) => RevealInExplorer(ThumbCachePathText);
    private void OnShowModelsFolderClicked(object sender, RoutedEventArgs e) => RevealInExplorer(ModelsPathText);

    private void OnOpenPrivacyDocClicked(object sender, RoutedEventArgs e)
    {
        // Prefer the shipped document, with the repository copy available in dev builds.
        var candidates = new[]
        {
            System.IO.Path.Combine(AppContext.BaseDirectory, "Docs", "PRIVACY.md"),
            System.IO.Path.Combine(AppContext.BaseDirectory, "..", "..", "..", "..", "..", "..", "shared", "docs", "PRIVACY.md"),
        };
        foreach (var c in candidates)
        {
            try
            {
                var full = System.IO.Path.GetFullPath(c);
                if (System.IO.File.Exists(full))
                {
                    Process.Start(new ProcessStartInfo { FileName = full, UseShellExecute = true });
                    return;
                }
            }
            catch { /* try next */ }
        }
        DebugLog.Warn("The local privacy document is unavailable.");
    }

    private static void RevealInExplorer(string path)
    {
        try
        {
            if (!System.IO.Directory.Exists(path))
            {
                try { System.IO.Directory.CreateDirectory(path); } catch { /* fall through */ }
            }
            Process.Start(new ProcessStartInfo
            {
                FileName = "explorer.exe",
                Arguments = $"\"{path}\"",
                UseShellExecute = true,
            });
        }
        catch
        {
            // The path is shown next to the button, so a failed reveal is harmless.
        }
    }

    // PrewarmAsync flips Status to Downloading only after WaitForReadyAsync, so a rapid double-click would otherwise send a duplicate prewarm. UI-thread-confined.
    private readonly System.Collections.Generic.HashSet<Services.ModelSlot> _installInFlight = new();

    private void OnInstallModelClicked(object sender, RoutedEventArgs e)
    {
        if (sender is not Button button || button.Tag is not string modelKind || string.IsNullOrWhiteSpace(modelKind))
            return;
        var slot = modelKind switch
        {
            "mobileclip_s2" => Svc.Clip,
            "ram_plus" => Svc.RamPlus,
            _ => null,
        };
        if (slot is null) return;
        // Cancel this row's in-flight model (the engine now supports per-model cancel).
        if (slot.Status == Services.ModelInstallStatus.Downloading)
        {
            // Engine confirmation takes 1-5 s, so show "Cancelling…" immediately.
            slot.Message = "Cancelling…";
            slot.BytesPerSecond = 0;
            slot.EtaSeconds = 0;
            _ = CancelSlotAsync(slot);
            return;
        }
        if (!_installInFlight.Add(slot))
        {
            DebugLog.Info($"[SETTINGS] {slot.DisplayLabel} install already in flight; ignoring duplicate click.");
            return;
        }
        _ = SafeRunAsync(async () =>
        {
            try { await slot.InstallAsync().ConfigureAwait(true); }
            finally { _installInFlight.Remove(slot); }
        }, "Install " + slot.DisplayLabel);
    }

    // If the engine is dead the cancel never lands, so the optimistic "Cancelling…" caption must be reverted and the user told.
    private async Task CancelSlotAsync(Services.ModelSlot slot)
    {
        try
        {
            await Svc.CancelModelAsync(slot.CurrentModelKind).ConfigureAwait(true);
        }
        catch (Exception ex)
        {
            DebugLog.Warn($"[SETTINGS] Cancel {slot.DisplayLabel} threw: {ex}");
            if (_unloaded) return;
            DispatcherQueue.TryEnqueue(() =>
            {
                if (slot.Status == Services.ModelInstallStatus.Downloading
                    && slot.Message == "Cancelling…")
                {
                    slot.Message = null;
                }
            });
            await ShowAlertAsync(
                "Couldn't cancel the download",
                $"FileID couldn't reach the engine to cancel {slot.DisplayLabel}. "
                + "The download may still be running.\n\n"
                + "Try again in a moment. If it persists, restart FileID from the Engine card in Settings.\n\n"
                + "Details: " + ex.Message).ConfigureAwait(true);
        }
    }

    private static async Task SafeRunAsync(Func<Task> action, string label)
    {
        try
        {
            await action().ConfigureAwait(false);
        }
        catch (Exception ex)
        {
            DebugLog.Warn($"[SETTINGS] {label} threw: {ex}");
        }
    }

    private async Task ShowAlertAsync(string title, string body)
    {
        // ShowAsync throws on a broken XamlRoot (mid-shutdown, tab re-host); a failed alert must not reach App.UnhandledException.
        try
        {
            if (XamlRoot is null)
            {
                DebugLog.Warn($"ShowAlertAsync: XamlRoot is null ({title}); skipping dialog.");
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
            DebugLog.Warn($"ShowAlertAsync({title}) threw: " + ex.Message);
        }
    }

    internal Visibility VisibleIfDownloading(Services.ModelInstallStatus s) =>
        s == Services.ModelInstallStatus.Downloading ? Visibility.Visible : Visibility.Collapsed;

    internal Visibility VisibleIfInstalled(Services.ModelInstallStatus s) =>
        s == Services.ModelInstallStatus.Installed ? Visibility.Visible : Visibility.Collapsed;

    internal Visibility VisibleIfFailed(Services.ModelInstallStatus s) =>
        s == Services.ModelInstallStatus.Failed ? Visibility.Visible : Visibility.Collapsed;

    // Indeterminate until the first byte. Gated on the sticky HasStarted rather than fraction<=0 so a multi-pack fraction rewind doesn't flap the bar back to its marquee.
    internal bool IsStarting(Services.ModelInstallStatus s, bool hasStarted) =>
        s == Services.ModelInstallStatus.Downloading && !hasStarted;

    internal Visibility ShowActionButton(Services.ModelInstallStatus s) =>
        s != Services.ModelInstallStatus.Installed ? Visibility.Visible : Visibility.Collapsed;

    internal string ButtonLabel(Services.ModelInstallStatus s) => s switch
    {
        Services.ModelInstallStatus.Downloading => "Cancel",
        Services.ModelInstallStatus.Failed => "Retry",
        _ => "Download",
    };

    // Sticky once started so one transient stall sample doesn't flap the row; RateEtaLabel renders empty while stalled.
    internal Visibility ShowRateEta(Services.ModelInstallStatus status, bool hasStarted) =>
        status == Services.ModelInstallStatus.Downloading && hasStarted
            ? Visibility.Visible : Visibility.Collapsed;

    internal string ProgressLabel(string? message, double fraction, ulong? bytesDone, ulong? totalBytes)
    {
        // At 0% prefer the engine's caption (e.g. "Queued — starting download…") over "Starting…".
        string pct;
        if (fraction > 0) pct = $"{fraction * 100:0}%";
        else if (!string.IsNullOrEmpty(message)) pct = message;
        else pct = "Starting…";
        var bytes = string.Empty;
        if (bytesDone is { } done && totalBytes is { } total && total > 0)
        {
            bytes = $" · {FormatBytes(done)} of {FormatBytes(total)}";
        }
        else if (totalBytes is { } total2)
        {
            bytes = $" · of {FormatBytes(total2)}";
        }
        return pct + bytes;
    }

    internal string RateEtaLabel(double bytesPerSecond, double etaSeconds)
    {
        if (bytesPerSecond <= 0) return string.Empty;
        var rate = $"{FormatBytes((ulong)bytesPerSecond)}/s";
        var eta = etaSeconds > 0 ? " · " + FormatEta(etaSeconds) + " remaining" : string.Empty;
        return rate + eta;
    }

    internal string ErrorLabel(string? lastError) =>
        "Failed: " + (lastError ?? "unknown error");

    private static string FormatBytes(ulong b) => FileID.Services.ByteFormat.File(b);

    private static string FormatEta(double seconds)
    {
        if (seconds < 60) return $"{seconds:0}s";
        if (seconds < 3600) return $"{seconds / 60:0}m {seconds % 60:00}s";
        return $"{seconds / 3600:0}h {(seconds % 3600) / 60:00}m";
    }
    private async void OnRestartEngineCardClicked(object sender, RoutedEventArgs e)
    {
        try
        {
            RestartEngineCardButton.IsEnabled = false;
            StopEngineCardButton.IsEnabled = false;
            RestartEngineCardButton.Content = "Restarting…";
            await EngineClient.Instance.RestartAsync();
            DebugLog.Info("Engine restart requested by user from the Engine card.");
        }
        catch (Exception ex)
        {
            DebugLog.Warn("Engine restart (card) failed: " + ex.Message);
        }
        finally
        {
            RestartEngineCardButton.Content = "Restart engine";
            RestartEngineCardButton.IsEnabled = true;
            StopEngineCardButton.IsEnabled = true;
        }
    }

    private async void OnStopEngineCardClicked(object sender, RoutedEventArgs e)
    {
        try
        {
            StopEngineCardButton.IsEnabled = false;
            StopEngineCardButton.Content = "Stopping…";
            await EngineClient.Instance.ShutdownAsync();
            DebugLog.Info("Engine shutdown requested by user from the Engine card.");
        }
        catch (Exception ex)
        {
            DebugLog.Warn("Engine shutdown (card) failed: " + ex.Message);
        }
        finally
        {
            StopEngineCardButton.Content = "Stop engine";
            StopEngineCardButton.IsEnabled = true;
        }
    }

    public event PropertyChangedEventHandler? PropertyChanged;
    private void OnPropertyChanged(string name)
        => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}
