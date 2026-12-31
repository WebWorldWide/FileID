using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace FileID.Views.Sidebar;

public sealed partial class Sidebar : UserControl
{
    private bool _compact;

    internal void SetCompact(bool compact)
    {
        if (_compact == compact) return;
        _compact = compact;
        Wordmark.Visibility = ActivityScroll.Visibility = compact ? Visibility.Collapsed : Visibility.Visible;
        CompactStatus.Visibility = compact ? Visibility.Visible : Visibility.Collapsed;
        Pages.SetCompact(compact);
    }

    private void OnExpandStatus(object sender, RoutedEventArgs e) => AppViewModel.Instance.ToggleSidebar();

    public Sidebar()
    {
        InitializeComponent();
        // Keep navigation reachable when scan details or warnings expand.
        SizeChanged += (_, args) =>
        {
            ActivityScroll.MaxHeight = Math.Max(120, args.NewSize.Height - 228);
            Pages.FitHeight(args.NewSize.Height);
        };
    }
}
