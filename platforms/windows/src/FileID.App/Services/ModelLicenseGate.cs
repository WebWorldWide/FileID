using System.Collections.Generic;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace FileID.Services;

internal static class ModelLicenseGate
{
    private sealed record Policy(string Key, string DisplayName, string TermsUrl, string ReviewedAt, string? Note = null);

    private static readonly SemaphoreSlim Gate = new(1, 1);
    private static readonly HashSet<string> SessionAcceptances = [];

    internal static string? PolicyKeyForModelKind(string modelKind) => modelKind switch
    {
        "gemma_3_4b" or "gemma_3_12b" or "paligemma_3b" => "Gemma",
        "arcface" or "arcface_default" or "arcface_iresnet50" or "arcface_mobileface" or "arcface_scrfd" or "yunet_sface" or "sface" or "face_mesh" or "face_grouping" => FaceGroupingCard.PolicyKey,
        _ => null,
    };

    internal static async Task<bool> EnsureAcceptedAsync(IEnumerable<string> modelKinds)
    {
        var policies = modelKinds
            .Select(PolicyForModelKind)
            .Where(policy => policy is not null)
            .Cast<Policy>()
            .DistinctBy(policy => policy.Key)
            .ToArray();
        if (policies.Length == 0) return true;

        await Gate.WaitAsync().ConfigureAwait(true);
        try
        {
            foreach (var policy in policies)
            {
                if (IsAccepted(policy)) continue;
                if (!await ShowTermsAsync(policy).ConfigureAwait(true)) return false;
                if (!RememberAcceptance(policy)) return false;
            }
            return true;
        }
        finally
        {
            Gate.Release();
        }
    }

    internal static async Task<bool> EnsureCatalogTermsAcceptedAsync(IpcSchema.ModelCatalogItem model)
    {
        if (!ViewModels.ModelCatalogPresentation.IsOfferable(model)) return false;
        var key = ViewModels.ModelCatalogPresentation.TermsPolicyKey(model);
        if (key is null) return !model.TermsRequired;
        if (PolicyForKey(key) is not { } policy) return false;
        await Gate.WaitAsync().ConfigureAwait(true);
        try
        {
            if (IsAccepted(policy)) return true;
            return await ShowTermsAsync(policy).ConfigureAwait(true) && RememberAcceptance(policy);
        }
        finally
        {
            Gate.Release();
        }
    }

    private static Policy? PolicyForModelKind(string modelKind) =>
        PolicyKeyForModelKind(modelKind) is { } key ? PolicyForKey(key) : null;

    private static Policy? PolicyForKey(string key) => key switch
    {
        "Gemma" => new Policy(
            "Gemma",
            "Google Gemma Terms of Use",
            "https://ai.google.dev/gemma/terms",
            "2026-07-16"),
        FaceGroupingCard.PolicyKey => new Policy(
            FaceGroupingCard.PolicyKey,
            "face grouping note",
            "https://huggingface.co/opencv/face_recognition_sface",
            FaceGroupingCard.ReviewedAt,
            FaceGroupingCard.Note),
        _ => null,
    };

    internal static bool IsFaceGroupingAccepted() => PolicyForKey(FaceGroupingCard.PolicyKey) is { } policy && IsAccepted(policy);

    /// <summary>Records the note as accepted, for a user who already had the face models and chose to keep them.</summary>
    internal static bool AcceptFaceGrouping() => PolicyForKey(FaceGroupingCard.PolicyKey) is { } policy && RememberAcceptance(policy);

    /// <summary>The engine drops the recorded acceptance when face grouping is removed; this forgets the copy kept for the session.</summary>
    internal static void ForgetFaceGroupingAcceptance()
    {
        if (PolicyForKey(FaceGroupingCard.PolicyKey) is { } policy) SessionAcceptances.Remove(AcceptanceKey(policy));
    }

    private static string AcceptanceKey(Policy policy)
        => $"ModelLicenseAccepted:{policy.Key}:{policy.ReviewedAt}";

    // The app is unpackaged (MSI/Burn, no package identity), so Windows.Storage.ApplicationData.Current throws.
    private static string AcceptancePath =>
        System.IO.Path.Combine(AppPaths.Root, "model-licenses.json");

    private static bool IsAccepted(Policy policy)
    {
        var key = AcceptanceKey(policy);
        if (SessionAcceptances.Contains(key)) return true;
        try
        {
            if (LoadAccepted().Contains(key))
            {
                SessionAcceptances.Add(key);
                return true;
            }
            return false;
        }
        catch (Exception ex)
        {
            DebugLog.Warn($"Could not read {policy.Key} license acceptance: {ex.Message}");
            return false;
        }
    }

    private static bool RememberAcceptance(Policy policy)
    {
        var key = AcceptanceKey(policy);
        SessionAcceptances.Add(key);
        try
        {
            var accepted = LoadAccepted();
            if (accepted.Add(key))
            {
                System.IO.Directory.CreateDirectory(AppPaths.Root);
                var tmp = AcceptancePath + ".tmp";
                System.IO.File.WriteAllText(tmp, JsonSerializer.Serialize(accepted));
                System.IO.File.Move(tmp, AcceptancePath, overwrite: true);
            }
        }
        catch (Exception ex)
        {
            DebugLog.Warn($"{policy.Key} acceptance recorded for this session but could not be persisted: {ex.Message}");
        }
        return true;
    }

    private static HashSet<string> LoadAccepted()
    {
        if (!System.IO.File.Exists(AcceptancePath)) return [];
        var json = System.IO.File.ReadAllText(AcceptancePath);
        var list = JsonSerializer.Deserialize<List<string>>(json);
        return list is null ? [] : new HashSet<string>(list);
    }

    private static async Task<bool> ShowTermsAsync(Policy policy)
    {
        var root = (App.HostWindow?.Content as FrameworkElement)?.XamlRoot;
        if (root is null)
        {
            DebugLog.Warn($"Refusing {policy.Key} download because the license dialog has no XamlRoot.");
            return false;
        }

        var content = new StackPanel { Spacing = 12 };
        content.Children.Add(new TextBlock
        {
            Text = policy.Note
                ?? $"This optional download is governed by the {policy.DisplayName}, not FileID's Apache-2.0 license. Review the terms before downloading. Selecting ‘I accept and download’ records acceptance only on this device.",
            TextWrapping = TextWrapping.Wrap,
            MaxWidth = 520,
        });
        if (policy.Note is null)
        {
            content.Children.Add(new HyperlinkButton
            {
                Content = "Review full terms",
                NavigateUri = new Uri(policy.TermsUrl),
                HorizontalAlignment = HorizontalAlignment.Left,
                Padding = new Thickness(0),
            });
        }

        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = policy.Note is null ? "License acceptance required" : FaceGroupingCard.Title,
            Content = content,
            PrimaryButtonText = policy.Note is null ? "I accept and download" : "Download and agree",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close,
        };
        try
        {
            return await dialog.ShowAsync() == ContentDialogResult.Primary;
        }
        catch (Exception ex)
        {
            DebugLog.Warn($"Refusing {policy.Key} download because the license dialog failed: {ex.Message}");
            return false;
        }
    }
}
