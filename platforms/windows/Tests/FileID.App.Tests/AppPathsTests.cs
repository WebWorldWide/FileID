using FileID.Services;
using Xunit;

namespace FileID.App.Tests;

public sealed class AppPathsTests
{
    [Fact]
    public void ResolveRoot_PrefersLocalAppDataEnvironmentOverride()
    {
        var result = AppPaths.ResolveRoot(
            @"D:\Isolated\Local",
            @"C:\Users\fallback",
            @"C:\KnownLocal",
            @"C:\Users\known");

        Assert.Equal(@"D:\Isolated\Local\FileID", result);
    }

    [Fact]
    public void ResolveRoot_EmptyLocalAppDataFallsBackToUserProfileEnvironment()
    {
        var result = AppPaths.ResolveRoot(
            "  ",
            @"D:\IsolatedUser",
            @"C:\KnownLocal",
            @"C:\Users\known");

        Assert.Equal(@"D:\IsolatedUser\AppData\Local\FileID", result);
    }

    [Fact]
    public void ExplicitDbAndModelOverridesWinAndHuggingFaceDerivesFromModels()
    {
        const string root = @"C:\State\FileID";
        var db = AppPaths.ResolveDbPath(root, @"D:\Scratch\test.sqlite");
        var models = AppPaths.ResolveModelsDir(root, @"E:\Models");

        Assert.Equal(@"D:\Scratch\test.sqlite", db);
        Assert.Equal(@"E:\Models", models);
        Assert.Equal(@"E:\Models\HuggingFace", AppPaths.ResolveHuggingFaceDir(models));
    }

    [Fact]
    public void EmptyDbAndModelOverridesUseRootDefaults()
    {
        const string root = @"C:\State\FileID";

        Assert.Equal(@"C:\State\FileID\fileid.sqlite", AppPaths.ResolveDbPath(root, ""));
        Assert.Equal(@"C:\State\FileID\Models", AppPaths.ResolveModelsDir(root, "  "));
    }

    private const string Triple = "x86_64-pc-windows-msvc";

    [Theory]
    [InlineData(@"C:\repo\platforms\windows\src\FileID.App\bin\x64\Debug\net10.0-windows10.0.19041.0\win-x64\")]
    [InlineData(@"C:\repo\platforms\windows\src\FileID.App\bin\x64\Debug\net10.0-windows10.0.19041.0\")]
    public void ResolveEngineExePath_FindsTheCargoReleaseBuildWithOrWithoutTheRidFolder(string baseDirectory)
    {
        const string release = @"C:\repo\platforms\windows\src\engine\target\x86_64-pc-windows-msvc\release\FileIDEngine.exe";

        var result = AppPaths.ResolveEngineExePath(baseDirectory, Triple, path => path == release);

        Assert.Equal(release, result);
    }

    [Fact]
    public void ResolveEngineExePath_PrefersTheEngineBesideTheApp()
    {
        const string baseDirectory = @"C:\Program Files\FileID\";
        const string beside = @"C:\Program Files\FileID\FileIDEngine.exe";

        var result = AppPaths.ResolveEngineExePath(baseDirectory, Triple, path => path == beside || path.EndsWith(@"release\FileIDEngine.exe", StringComparison.Ordinal));

        Assert.Equal(beside, result);
    }

    [Fact]
    public void ResolveEngineExePath_FallsBackToADebugBuildThenToTheMissingBesidePath()
    {
        const string baseDirectory = @"C:\repo\platforms\windows\src\FileID.App\bin\x64\Debug\net10.0-windows10.0.19041.0\win-x64\";
        const string debug = @"C:\repo\platforms\windows\src\engine\target\x86_64-pc-windows-msvc\debug\FileIDEngine.exe";

        Assert.Equal(debug, AppPaths.ResolveEngineExePath(baseDirectory, Triple, path => path == debug));
        Assert.Equal(baseDirectory + "FileIDEngine.exe", AppPaths.ResolveEngineExePath(baseDirectory, Triple, _ => false));
    }
}
