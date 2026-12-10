using Xunit;

namespace FileID.App.Tests;

public sealed class WorkflowAutoTabRouterTests
{
    [Fact]
    public void FinishingAStageNeverSwitchesThePage()
    {
        var router = File.ReadAllText(Path.Combine(FindRepoRoot(), "platforms", "windows", "src", "FileID.App", "Services", "WorkflowAutoTabRouter.cs"));
        Assert.DoesNotContain("ActiveTab", router, StringComparison.Ordinal);
        Assert.DoesNotContain("PropertyChanged +=", router, StringComparison.Ordinal);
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
