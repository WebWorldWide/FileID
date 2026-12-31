using Microsoft.UI.Xaml.Controls;

namespace FileID.Views.Sidebar;

public sealed partial class Sidebar : UserControl
{
    public Sidebar()
    {
        InitializeComponent();
        // Keep navigation reachable when scan details or warnings expand.
        SizeChanged += (_, args) => ActivityScroll.MaxHeight = Math.Max(120, args.NewSize.Height - 228);
    }
}
