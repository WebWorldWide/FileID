// No-op: macOS never switches pages when a stage finishes (MainWindow.swift offers an "Open People" toast instead). App.xaml.cs is hash-pinned by check_runtime_egress.py and still calls Hook().

namespace FileID.Services;

internal static class WorkflowAutoTabRouter
{
    public static void Hook()
    {
    }
}
