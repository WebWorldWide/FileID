using FileID.IpcSchema;
using FileID.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace FileID.Services;

/// <summary>What the face grouping card and the launch prompt do: remove face grouping through the engine, and ask existing users once.</summary>
internal static class FaceGroupingController
{
    private static bool _askedThisSession;

    internal static bool Installed => ModelInstallerService.Instance.Arcface.Status == ModelInstallStatus.Installed;

    internal static FaceGroupingCardState State()
    {
        var svc = ModelInstallerService.Instance;
        var installing = svc.Arcface.Status == ModelInstallStatus.Downloading || svc.FaceMesh.Status == ModelInstallStatus.Downloading;
        return FaceGroupingCard.Resolve(Installed, ModelLicenseGate.IsFaceGroupingAccepted(), installing);
    }

    /// <summary>Deletes the face models and every stored face vector, person and name, then re-reads what is installed.</summary>
    internal static async Task<string?> RemoveAsync()
    {
        try
        {
            var request = new CatalogRequest(Guid.NewGuid().ToString(), FaceGroupingCard.RequestRemoveAction, null, null, null, null, null, null);
            var reply = await EngineClient.Instance.CatalogAsync(request).ConfigureAwait(true);
            ModelLicenseGate.ForgetFaceGroupingAcceptance();
            ModelInstallerService.Instance.Refresh();
            return reply.Status == "ok" ? null : reply.Message ?? "FileID couldn't remove face grouping. Try again.";
        }
        catch (Exception ex)
        {
            DebugLog.Warn($"Removing face grouping failed: {ex.Message}");
            return "FileID couldn't remove face grouping. Try again.";
        }
    }

    internal static async Task<bool> ConfirmRemoveAsync(XamlRoot root)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = FaceGroupingCard.RemoveTitle,
            Content = new TextBlock { Text = FaceGroupingCard.RemoveWarning, TextWrapping = TextWrapping.Wrap, MaxWidth = 480 },
            PrimaryButtonText = "Remove",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        return await dialog.ShowAsync() == ContentDialogResult.Primary;
    }

    /// <summary>Once per install made before face grouping was opt-in: shows the note and asks to keep or remove the face data.</summary>
    internal static async Task AskExistingUsersAsync(XamlRoot root)
    {
        if (_askedThisSession || State() != FaceGroupingCardState.Choose) return;
        _askedThisSession = true;
        var content = new StackPanel { Spacing = 12 };
        content.Children.Add(new TextBlock { Text = FaceGroupingCard.Note, TextWrapping = TextWrapping.Wrap, MaxWidth = 480 });
        content.Children.Add(new TextBlock { Text = FaceGroupingCard.ExistingUsersMessage, TextWrapping = TextWrapping.Wrap, MaxWidth = 480 });
        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = FaceGroupingCard.Title,
            Content = content,
            PrimaryButtonText = "Keep",
            SecondaryButtonText = "Remove face data",
            DefaultButton = ContentDialogButton.Primary,
        };
        var result = await dialog.ShowAsync();
        if (result == ContentDialogResult.Primary)
        {
            ModelLicenseGate.AcceptFaceGrouping();
        }
        else if (result == ContentDialogResult.Secondary)
        {
            await RemoveAsync().ConfigureAwait(true);
        }
    }
}
