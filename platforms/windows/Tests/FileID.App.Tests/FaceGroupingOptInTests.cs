using System.Text.RegularExpressions;
using FileID.Services;
using Xunit;

namespace FileID.App.Tests;

public sealed class FaceGroupingOptInTests
{
    [Fact]
    public void OfferShowsUntilInstalledAndInstallingShowsProgress()
    {
        Assert.Equal(FaceGroupingCardState.Offer, FaceGroupingCard.Resolve(installed: false, accepted: false, installing: false));
        Assert.Equal(FaceGroupingCardState.Offer, FaceGroupingCard.Resolve(installed: false, accepted: true, installing: false));
        Assert.Equal(FaceGroupingCardState.Installing, FaceGroupingCard.Resolve(installed: false, accepted: false, installing: true));
        Assert.Equal(FaceGroupingCardState.Ready, FaceGroupingCard.Resolve(installed: true, accepted: true, installing: false));
    }

    [Fact]
    public void ModelsFromBeforeTheOptInAskKeepOrRemoveUntilTheNoteIsAccepted()
    {
        Assert.Equal(FaceGroupingCardState.Choose, FaceGroupingCard.Resolve(installed: true, accepted: false, installing: false));
        Assert.Equal(FaceGroupingCardState.Choose, FaceGroupingCard.Resolve(installed: true, accepted: false, installing: true));
        Assert.Equal(FaceGroupingCardState.Ready, FaceGroupingCard.Resolve(installed: true, accepted: true, installing: true));
    }

    [Fact]
    public void PeopleShowsTheCardInsteadOfGroupsOnlyWhenOffOrInstalling()
    {
        Assert.True(FaceGroupingCard.HidesGroups(FaceGroupingCardState.Offer));
        Assert.True(FaceGroupingCard.HidesGroups(FaceGroupingCardState.Installing));
        Assert.False(FaceGroupingCard.HidesGroups(FaceGroupingCardState.Ready));
        Assert.False(FaceGroupingCard.HidesGroups(FaceGroupingCardState.Choose));
    }

    [Fact]
    public void TheNoteMatchesTheEnginesNoteWordForWord()
    {
        var rust = File.ReadAllText(Path.Combine(
            FindRepoRoot(), "platforms", "windows", "src", "engine", "src", "models", "face_grouping.rs"));
        var match = Regex.Match(rust, "pub const TERMS_TEXT: &str = \"(.*?)\";", RegexOptions.Singleline);
        Assert.True(match.Success);
        var engineNote = Regex.Replace(match.Groups[1].Value, "\\\\\r?\n\\s*", "");
        Assert.Equal(engineNote, FaceGroupingCard.Note);
        Assert.Contains("public research datasets whose terms do not clearly allow commercial use", FaceGroupingCard.Note, StringComparison.Ordinal);
        Assert.Contains("only on this device", FaceGroupingCard.Note, StringComparison.Ordinal);
        Assert.Contains("remove face grouping at any time", FaceGroupingCard.Note, StringComparison.Ordinal);
    }

    [Fact]
    public void ThePolicyKeyAndReviewDateMatchTheEngine()
    {
        var rust = File.ReadAllText(Path.Combine(
            FindRepoRoot(), "platforms", "windows", "src", "engine", "src", "models", "face_grouping.rs"));
        Assert.Contains($"const POLICY_KEY: &str = \"{FaceGroupingCard.PolicyKey}\";", rust, StringComparison.Ordinal);
        Assert.Contains($"const REVIEWED_AT: &str = \"{FaceGroupingCard.ReviewedAt}\";", rust, StringComparison.Ordinal);
        Assert.Contains($"pub const REMOVE_ACTION: &str = \"{FaceGroupingCard.RequestRemoveAction}\";", rust, StringComparison.Ordinal);
    }

    [Theory]
    [InlineData("arcface")]
    [InlineData("arcface_default")]
    [InlineData("yunet_sface")]
    [InlineData("face_mesh")]
    [InlineData("face_grouping")]
    public void EveryFaceModelKindIsGatedByTheNoteBeforeItDownloads(string kind)
    {
        var gate = ReadSource("Services", "ModelLicenseGate.cs");
        var map = Between(gate, "internal static string? PolicyKeyForModelKind", "internal static async Task<bool> EnsureAcceptedAsync");
        Assert.Contains($"\"{kind}\"", map, StringComparison.Ordinal);
        Assert.Contains("FaceGroupingCard.PolicyKey", map, StringComparison.Ordinal);
        var installer = ReadSource("Services", "ModelInstallerService.cs");
        Assert.Contains("ModelLicenseGate.EnsureAcceptedAsync([modelKind])", installer, StringComparison.Ordinal);
    }

    [Fact]
    public void ADeclinedNoteDoesNotAskAgainForTheEyeModel()
    {
        var installer = ReadSource("Services", "ModelInstallerService.cs");
        Assert.Contains("installAction: InstallFaceGroupingAsync", Between(installer, "Arcface = new ModelSlot(", "RamPlus = new ModelSlot("), StringComparison.Ordinal);
        var slot = Between(installer, "private async Task InstallFaceGroupingAsync()", "private static void ClearCancelMarks(");
        Assert.Contains("await PrewarmAsync(\"arcface_default\")", slot, StringComparison.Ordinal);
        Assert.Contains("if (Arcface.Status == ModelInstallStatus.NotInstalled) return;", slot, StringComparison.Ordinal);
        Assert.True(
            slot.IndexOf("await PrewarmAsync(\"face_mesh\")", StringComparison.Ordinal)
                > slot.IndexOf("if (Arcface.Status == ModelInstallStatus.NotInstalled) return;", StringComparison.Ordinal));
    }

    [Fact]
    public void TheGateShowsTheNoteWithAConfirmButtonInsteadOfALicenceLink()
    {
        var gate = ReadSource("Services", "ModelLicenseGate.cs");
        Assert.Contains("Text = policy.Note", gate, StringComparison.Ordinal);
        Assert.Contains("\"Download and agree\"", gate, StringComparison.Ordinal);
        Assert.Contains("if (policy.Note is null)", gate, StringComparison.Ordinal);
    }

    [Fact]
    public void WelcomeNoLongerDownloadsFaces()
    {
        var xaml = ReadSource("Views", "WelcomeSheet.xaml");
        var code = ReadSource("Views", "WelcomeSheet.xaml.cs");
        Assert.DoesNotContain("Svc.Arcface", xaml, StringComparison.Ordinal);
        Assert.DoesNotContain("Svc.Arcface", code, StringComparison.Ordinal);
        var installer = ReadSource("Services", "ModelInstallerService.cs");
        Assert.Contains("new List<ModelSlot> { Clip, RamPlus, DeepVlm }", installer, StringComparison.Ordinal);
        Assert.DoesNotContain("&& Arcface.Status == ModelInstallStatus.Installed", Between(installer, "CoreModelsInstalled =", "AllInstalled ="), StringComparison.Ordinal);
    }

    [Fact]
    public void SettingsAndPeopleHostTheSameCardAndSettingsHasNoSeparateEyeModelCard()
    {
        var settings = ReadSource("Views", "Settings", "SettingsView.xaml");
        var settingsCode = ReadSource("Views", "Settings", "SettingsView.xaml.cs");
        var people = ReadSource("Views", "People", "PeopleView.xaml");
        var peopleCode = ReadSource("Views", "People", "PeopleView.xaml.cs");
        Assert.Contains("x:Name=\"FaceGroupingHost\"", settings, StringComparison.Ordinal);
        Assert.Contains("x:Name=\"FaceGroupingHost\"", people, StringComparison.Ordinal);
        Assert.DoesNotContain("Svc.FaceMesh", settings, StringComparison.Ordinal);
        Assert.Contains("new FileID.Views.FaceGrouping.FaceGroupingCardControl()", settingsCode, StringComparison.Ordinal);
        Assert.Contains("new FileID.Views.FaceGrouping.FaceGroupingCardControl()", peopleCode, StringComparison.Ordinal);
        Assert.Contains("FaceGroupingCard.HidesGroups(state)", peopleCode, StringComparison.Ordinal);
    }

    [Fact]
    public void ExistingUsersAreAskedOnceOnLaunchAndKeepRecordsTheAcceptance()
    {
        var main = ReadSource("MainWindow.xaml.cs");
        Assert.Contains("FaceGroupingController.AskExistingUsersAsync(faceRoot)", main, StringComparison.Ordinal);
        var controller = ReadSource("Services", "FaceGroupingController.cs");
        Assert.Contains("_askedThisSession", controller, StringComparison.Ordinal);
        Assert.Contains("State() != FaceGroupingCardState.Choose", controller, StringComparison.Ordinal);
        Assert.Contains("PrimaryButtonText = \"Keep\"", controller, StringComparison.Ordinal);
        Assert.Contains("SecondaryButtonText = \"Remove face data\"", controller, StringComparison.Ordinal);
        Assert.Contains("ModelLicenseGate.AcceptFaceGrouping()", controller, StringComparison.Ordinal);
    }

    [Fact]
    public void RemovalAsksTheEngineAndThenForgetsTheAcceptanceAndRereadsTheInstall()
    {
        var controller = ReadSource("Services", "FaceGroupingController.cs");
        var removal = Between(controller, "internal static async Task<string?> RemoveAsync()", "internal static async Task<bool> ConfirmRemoveAsync");
        Assert.Contains("FaceGroupingCard.RequestRemoveAction", removal, StringComparison.Ordinal);
        Assert.True(
            removal.IndexOf("CatalogAsync(request)", StringComparison.Ordinal)
                < removal.IndexOf("ForgetFaceGroupingAcceptance()", StringComparison.Ordinal));
        Assert.Contains("ModelInstallerService.Instance.Refresh()", removal, StringComparison.Ordinal);
        var card = ReadSource("Views", "FaceGrouping", "FaceGroupingCardControl.cs");
        Assert.Contains("FaceGroupingController.ConfirmRemoveAsync(XamlRoot)", card, StringComparison.Ordinal);
    }

    private static string Between(string source, string startMarker, string endMarker)
    {
        var start = source.IndexOf(startMarker, StringComparison.Ordinal);
        Assert.True(start >= 0, startMarker);
        var end = source.IndexOf(endMarker, start, StringComparison.Ordinal);
        Assert.True(end > start, endMarker);
        return source[start..end];
    }

    private static string ReadSource(params string[] parts) =>
        File.ReadAllText(Path.Combine(FindRepoRoot(), "platforms", "windows", "src", "FileID.App", Path.Combine(parts)));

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
