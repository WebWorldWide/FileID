// Swaps the detail child on tab or folder changes with a fade; reduced motion makes the swap instant.

using System.ComponentModel;
using FileID.Services;
using FileID.Theme.Motion;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Animation;

namespace FileID.Views;

public sealed partial class DetailHostView : UserControl
{
    private Storyboard? _activeStoryboard;

    public DetailHostView()
    {
        InitializeComponent();
        Loaded += (_, _) => Sync(animate: false);
        AppViewModel.Instance.PropertyChanged += OnAppChanged;
        Unloaded += OnUnloaded;
    }

    internal bool FocusActiveInput()
    {
        if (Host.Children.Count == 0) return false;
        switch (Host.Children[0])
        {
            case Workbenches.CatalogWorkbench catalog:
                catalog.FocusSearch();
                return true;
            case Workbenches.ChatWorkbench chat:
                chat.FocusComposer();
                return true;
            default:
                return false;
        }
    }

    private void OnUnloaded(object sender, RoutedEventArgs e)
    {
        AppViewModel.Instance.PropertyChanged -= OnAppChanged;
        try { _activeStoryboard?.Stop(); } catch { /* best-effort */ }
        _activeStoryboard = null;
    }

    private void OnAppChanged(object? sender, PropertyChangedEventArgs e)
        => DebugLog.SafeRun(nameof(OnAppChanged), () => OnAppChangedCore(sender, e));

    private void OnAppChangedCore(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName is nameof(AppViewModel.ActiveTab) or nameof(AppViewModel.HasFolder))
        {
            DispatcherQueue.TryEnqueue(() => Sync(animate: true));
        }
    }

    private void Sync(bool animate)
    {
        if (!animate || ReducedMotion.Instance.IsReduced)
        {
            try { _activeStoryboard?.Stop(); } catch { /* best-effort */ }
            _activeStoryboard = null;
            CommitChild(BuildChild());
            Host.Opacity = 1.0;
            return;
        }

        // The new view is built inside the fade-out completion (not up front) for a load-bearing reason: a rapid second tab click Stops this storyboard, so its Completed never runs.
        var fadeOut = new DoubleAnimation
        {
            To = 0.0,
            Duration = new Duration(System.TimeSpan.FromMilliseconds(110)),
            EasingFunction = new SineEase { EasingMode = EasingMode.EaseInOut },
        };
        Storyboard.SetTarget(fadeOut, Host);
        Storyboard.SetTargetProperty(fadeOut, "Opacity");
        var sbOut = new Storyboard();
        sbOut.Children.Add(fadeOut);
        // Stop any prior in-flight animation before starting a new one; racing storyboards on the same target leak references.
        try { _activeStoryboard?.Stop(); } catch { }
        _activeStoryboard = sbOut;
        sbOut.Completed += (_, _) =>
        {
            // Superseded by a newer swap (defensive — Stop() shouldn't raise Completed, but never build/dispose for a stale storyboard).
            if (!ReferenceEquals(_activeStoryboard, sbOut)) return;

            CommitChild(BuildChild());

            var fadeIn = new DoubleAnimation
            {
                From = 0.0,
                To = 1.0,
                Duration = new Duration(System.TimeSpan.FromMilliseconds(110)),
                EasingFunction = new SineEase { EasingMode = EasingMode.EaseInOut },
            };
            Storyboard.SetTarget(fadeIn, Host);
            Storyboard.SetTargetProperty(fadeIn, "Opacity");
            var sbIn = new Storyboard();
            sbIn.Children.Add(fadeIn);
            sbIn.Completed += (_, _) =>
            {
                if (ReferenceEquals(_activeStoryboard, sbIn)) _activeStoryboard = null;
            };
            _activeStoryboard = sbIn;
            sbIn.Begin();
        };
        sbOut.Begin();
    }

    private UIElement BuildChild()
    {
        var vm = AppViewModel.Instance;
        // Without this short-circuit the build falls through to OnboardingSplash and the user never sees the Settings view they just clicked.
        if (vm.ActiveTab.Id == "settings")
        {
            return new Settings.SettingsView();
        }
        if (!vm.ActiveTab.RequiresFolder)
        {
            return BuildWorkbench(vm.ActiveTab.Id);
        }
        if (!vm.HasFolder)
        {
            return new OnboardingSplash();
        }
        return vm.ActiveTab.Id switch
        {
            "library" => (UIElement)new Library.LibraryView(),
            "favorites" => (UIElement)new Library.LibraryView(favoritesOnly: true),
            "people" => (UIElement)new People.PeopleView(),
            "cleanup" => (UIElement)new Cleanup.CleanupView(),
            "deepanalyze" => (UIElement)new DeepAnalyze.DeepAnalyzeView(),
            "restructure" => (UIElement)new Restructure.RestructureView(),
            _ => BuildPlaceholder("", vm.ActiveTab.Label, "Coming soon."),
        };
    }

    private Workbenches.ToolsWorkbench? _toolsWorkbench;
    private Workbenches.CatalogWorkbench? _catalogWorkbench;

    private UIElement BuildWorkbench(string id)
    {
        Workbenches.WorkbenchPanel panel = id switch
        {
            "moments" => _catalogWorkbench ??= new Workbenches.CatalogWorkbench(),
            "chat" => new Workbenches.ChatWorkbench(),
            "takes" => new Workbenches.TakesWorkbench(),
            _ => _toolsWorkbench ??= new Workbenches.ToolsWorkbench(HostWindowHandle()),
        };
        return panel;
    }

    private static System.IntPtr HostWindowHandle() =>
        App.HostWindow is { } window ? WinRT.Interop.WindowNative.GetWindowHandle(window) : System.IntPtr.Zero;

    /// <summary>Always run synchronously so the outgoing view is never disposed mid-animation.</summary>
    private void CommitChild(UIElement child)
    {
        DisposePriorChild();
        Host.Children.Clear();
        Host.Children.Add(child);
    }

    /// <summary>Disposes the outgoing view deterministically; waiting for GC would keep its ReadStore, ClipSearchService and thumbnail cache alive while engine callbacks could still fire into a detached element.</summary>
    private void DisposePriorChild()
    {
        if (Host.Children.Count == 0) return;
        foreach (var c in Host.Children)
        {
            if (c is System.IDisposable d)
            {
                try { d.Dispose(); } catch (System.Exception ex) { DebugLog.Warn("DetailHostView prior-child Dispose threw: " + ex.Message); }
            }
        }
    }

    private static EmptyStateView BuildPlaceholder(string glyph, string title, string body) =>
        new()
        {
            Glyph = glyph,
            Title = title,
            Body = body,
            Secondary = "Scaffold placeholder — visual + interaction parity in progress.",
        };
}
