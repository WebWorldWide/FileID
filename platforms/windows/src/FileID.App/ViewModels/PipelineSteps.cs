using FileID.IpcSchema;

namespace FileID.ViewModels;

/// <summary>The sidebar scan card's step strip: which step the library is on and the line under it. Mirrors macOS PipelineBlock; Describe Files is optional, so it is not a step and a finished scan is Done.</summary>
internal static class PipelineSteps
{
    internal static readonly string[] Labels = { "Find files", "Tag", "Finish up", "Faces", "Done" };

    internal const int Done = 4;

    internal static bool ScanRunning(ScanPhase? phase) =>
        phase is ScanPhase.Discovering or ScanPhase.Tagging or ScanPhase.PostScan;

    internal static int Stage(ScanPhase? phase, bool groupingFaces, bool hasFiles) => phase switch
    {
        ScanPhase.Discovering => 0,
        ScanPhase.Tagging => 1,
        ScanPhase.PostScan => 2,
        _ when groupingFaces => 3,
        _ when hasFiles || phase == ScanPhase.Completed => Done,
        _ => 0,
    };

    internal static string StepText(int stage, ScanPhase? phase, bool captionsRunning)
    {
        if (captionsRunning && !ScanRunning(phase)) return "Optional · Describe Files";
        if (phase is ScanPhase.Cancelled or ScanPhase.Failed) return "Not finished";
        return stage == Done ? "4 of 4 steps finished" : $"Step {stage + 1} of 4 · {Labels[stage]}";
    }
}
