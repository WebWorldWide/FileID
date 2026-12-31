using FileID.IpcSchema;
using FileID.ViewModels;
using Xunit;

namespace FileID.App.Tests;

public sealed class PipelineStepsTests
{
    [Theory]
    [InlineData(ScanPhase.Discovering, 0, "Step 1 of 4 · Find files")]
    [InlineData(ScanPhase.Tagging, 1, "Step 2 of 4 · Tag")]
    [InlineData(ScanPhase.PostScan, 2, "Step 3 of 4 · Finish up")]
    public void RunningScanShowsItsStep(ScanPhase phase, int stage, string text)
    {
        Assert.Equal(stage, PipelineSteps.Stage(phase, groupingFaces: false, hasFiles: true));
        Assert.Equal(text, PipelineSteps.StepText(stage, phase, captionsRunning: false));
    }

    [Fact]
    public void AFinishedScanIsDoneEvenWhenNoFacesWereGrouped()
    {
        var stage = PipelineSteps.Stage(ScanPhase.Completed, groupingFaces: false, hasFiles: false);
        Assert.Equal(PipelineSteps.Done, stage);
        Assert.Equal("4 of 4 steps finished", PipelineSteps.StepText(stage, ScanPhase.Completed, captionsRunning: false));
    }

    [Fact]
    public void GroupingFacesIsStepFour()
    {
        var stage = PipelineSteps.Stage(ScanPhase.Completed, groupingFaces: true, hasFiles: true);
        Assert.Equal(3, stage);
        Assert.Equal("Step 4 of 4 · Faces", PipelineSteps.StepText(stage, ScanPhase.Completed, captionsRunning: false));
    }

    [Fact]
    public void ALibraryScannedBeforeLaunchIsDoneAndAnEmptyOneStartsAtFindFiles()
    {
        Assert.Equal(PipelineSteps.Done, PipelineSteps.Stage(null, groupingFaces: false, hasFiles: true));
        Assert.Equal(0, PipelineSteps.Stage(null, groupingFaces: false, hasFiles: false));
        Assert.Equal(0, PipelineSteps.Stage(ScanPhase.Idle, groupingFaces: false, hasFiles: false));
    }

    [Fact]
    public void DescribingIsOptionalAndAStoppedScanIsNotFinished()
    {
        Assert.Equal("Optional · Describe Files", PipelineSteps.StepText(PipelineSteps.Done, ScanPhase.Completed, captionsRunning: true));
        Assert.Equal("Step 2 of 4 · Tag", PipelineSteps.StepText(1, ScanPhase.Tagging, captionsRunning: true));
        Assert.Equal("Not finished", PipelineSteps.StepText(PipelineSteps.Done, ScanPhase.Cancelled, captionsRunning: false));
        Assert.Equal("Not finished", PipelineSteps.StepText(PipelineSteps.Done, ScanPhase.Failed, captionsRunning: false));
    }

    [Fact]
    public void StepsAndWordsAreTheMacPipelineBlocks()
    {
        var mac = File.ReadAllText(Path.Combine(FindRepoRoot(), "platforms", "apple", "app", "Sources", "FileID", "Views", "Shell", "PipelineBlock.swift"));
        Assert.Contains("[" + string.Join(", ", PipelineSteps.Labels.Select(l => $"\"{l}\"")) + "]", mac, StringComparison.Ordinal);
        Assert.Contains("\"4 of 4 steps finished\"", mac, StringComparison.Ordinal);
        Assert.Contains("\"Optional · Describe Files\"", mac, StringComparison.Ordinal);
        Assert.Contains("\"Not finished\"", mac, StringComparison.Ordinal);
        Assert.Contains("Text(\"Optional: describe your files\")", mac, StringComparison.Ordinal);
        var card = File.ReadAllText(Path.Combine(FindRepoRoot(), "platforms", "windows", "src", "FileID.App", "Views", "Sidebar", "SidebarProcessingControl.xaml"));
        Assert.Contains("Deep Analyze &#x2192;", card, StringComparison.Ordinal);
        Assert.Contains("Deep Analyze, optional. Describe your files.", card, StringComparison.Ordinal);
    }

    private static string FindRepoRoot()
    {
        for (var directory = new DirectoryInfo(AppContext.BaseDirectory); directory is not null; directory = directory.Parent)
        {
            if (File.Exists(Path.Combine(directory.FullName, "LICENSE"))
                && Directory.Exists(Path.Combine(directory.FullName, "platforms", "windows")))
            {
                return directory.FullName;
            }
        }
        throw new InvalidOperationException("Could not find the repository root.");
    }
}
