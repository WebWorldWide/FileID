using System.Text.Json;
using FileID.Services;
using Xunit;

namespace FileID.App.Tests;

public class AppSettingsTests
{
    private static readonly JsonSerializerOptions s_options = new()
    {
        WriteIndented = true,
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        PropertyNameCaseInsensitive = false,
        DefaultIgnoreCondition = System.Text.Json.Serialization.JsonIgnoreCondition.WhenWritingNull,
    };

    [Theory]
    [InlineData("full", "full")]
    [InlineData("calm", "calm")]
    [InlineData("off", "off")]
    [InlineData("unknown", "full")]
    public void LampSettingRoundTripsAndNormalizes(string chosen, string expected)
    {
        var json = JsonSerializer.Serialize(new AppSettings { LavaMode = chosen }, s_options);
        var settings = JsonSerializer.Deserialize<AppSettings>(json, s_options)!;
        AppSettings.Sanitize(settings);
        Assert.Equal(expected, settings.LavaMode);
        Assert.Equal(expected != "off", settings.BackgroundMotionOn);
    }

    [Fact]
    public void NewInstance_HasDocumentedDefaults()
    {
        var s = new AppSettings();
        Assert.Null(s.LastFolderPath);
        Assert.Null(s.LastFolderDisplay);
        Assert.True(s.SidebarVisible);
        Assert.Equal("library", s.ActiveTab);
        Assert.True(s.CleanupAutoTagKept);
        Assert.False(s.RestructureTreeMode);
        Assert.Equal("all", s.LibraryKindFilter);
        Assert.False(s.PeopleHideUnknown);
        Assert.Null(s.GpuExecutionProviderOverride);
        Assert.False(s.WelcomeSheetSeen);
        Assert.False(s.DisableAutoInstallVulkanRuntime);
        Assert.Equal("qwen2_5_vl_7b", s.SelectedVlmModelKind);
        Assert.Equal(5, s.SchemaVersion);
    }

    [Fact]
    public void AppearanceGranularityAndExclusions_HaveMacDefaultsAndSurviveSettingsJson()
    {
        var s = new AppSettings();
        Assert.Equal(("full", "standard", "normal"), (s.LavaMode, s.TextSize, s.RestructureGranularity));
        Assert.True(s.BackgroundMotionOn);
        Assert.Null(s.RestructureGranularityForEngine);
        Assert.Empty(s.DeepAnalyzeExcludedFolders);
        var json = JsonSerializer.Serialize(new AppSettings { LavaMode = "off", TextSize = "larger", RestructureGranularity = "tight", DeepAnalyzeExcludedFolders = [@"C:\Private"] }, s_options);
        var reloaded = JsonSerializer.Deserialize<AppSettings>(json, s_options)!;
        Assert.False(reloaded.BackgroundMotionOn);
        Assert.Equal("tight", reloaded.RestructureGranularityForEngine);
        Assert.Equal(("larger", @"C:\Private"), (reloaded.TextSize, reloaded.DeepAnalyzeExcludedFolders.Single()));
    }

    [Fact]
    public void SanitizeExcludedFolders_DropsRelativeDuplicatesAndCapsTheList()
    {
        string[] raw = [@"C:\Photos\", @"c:\photos", "relative\\path", "  ", @"D:\Work"];
        string[] expected = [@"C:\Photos", @"D:\Work"];
        var cleaned = AppSettings.SanitizeExcludedFolders(raw);
        Assert.Equal(expected, cleaned);
        var many = Enumerable.Range(0, 400).Select(i => $@"C:\f{i}");
        Assert.Equal(AppSettings.MaxExcludedFolders, AppSettings.SanitizeExcludedFolders(many).Count);
    }

    [Fact]
    public void NamingStyle_HasMacDefaultsAndSurvivesSettingsJson()
    {
        var s = new AppSettings();
        Assert.Equal("short", s.NamingStyle);
        Assert.Equal(40, s.NamingMaxLength);
        Assert.True(s.NamingIncludePeople);
        Assert.True(s.NamingIncludeEvent);
        Assert.False(s.NamingIncludeDate);
        Assert.True(s.NamingLearn);
        var json = JsonSerializer.Serialize(new AppSettings { NamingStyle = "dateFirst", NamingMaxLength = 64, NamingIncludeDate = true }, s_options);
        Assert.Contains("\"namingStyle\": \"dateFirst\"", json);
        var reloaded = JsonSerializer.Deserialize<AppSettings>(json, s_options)!;
        Assert.Equal(("dateFirst", 64, true), (reloaded.NamingStyle, reloaded.NamingMaxLength, reloaded.NamingIncludeDate));
    }

    [Theory]
    [InlineData("qwen3_vl_4b")]
    [InlineData("qwen3_vl_8b")]
    public void OptionalQwen3Choice_IsAcceptedAndSurvivesSettingsJson(string kind)
    {
        Assert.True(AppSettings.IsAllowedVlmKind(kind));
        var json = JsonSerializer.Serialize(new AppSettings { SelectedVlmModelKind = kind }, s_options);
        var reloaded = JsonSerializer.Deserialize<AppSettings>(json, s_options);
        Assert.Equal(kind, reloaded!.SelectedVlmModelKind);
    }

    [Theory]
    [InlineData("gemma_3_4b_it_gguf_q4_k_m", true)]
    [InlineData("qwen3_vl_2b_instruct_gguf_q4_k_m", true)]
    [InlineData("qwen2_5_vl_3b", false)]
    [InlineData("smolvlm", false)]
    public void CatalogVisionPicksAreAcceptedButRemovedModelsAreNot(string kind, bool allowed)
    {
        Assert.Equal(allowed, AppSettings.IsAllowedVlmKind(kind));
        Assert.False(AppSettings.IsCuratedVlmKind(kind));
    }

    [Fact]
    public void JsonRoundTrip_PreservesEveryField()
    {
        var original = new AppSettings
        {
            LastFolderPath = @"C:\Users\you\Pictures",
            LastFolderDisplay = "Pictures",
            SidebarVisible = false,
            ActiveTab = "people",
            CleanupAutoTagKept = true,
            RestructureTreeMode = true,
            LibraryKindFilter = "image",
            PeopleHideUnknown = true,
            GpuExecutionProviderOverride = "cpu",
            WelcomeSheetSeen = true,
            DisableAutoInstallVulkanRuntime = true,
            SchemaVersion = 1,
        };

        var json = JsonSerializer.Serialize(original, s_options);
        var decoded = JsonSerializer.Deserialize<AppSettings>(json, s_options);
        Assert.NotNull(decoded);

        Assert.Equal(original.LastFolderPath, decoded!.LastFolderPath);
        Assert.Equal(original.LastFolderDisplay, decoded.LastFolderDisplay);
        Assert.Equal(original.SidebarVisible, decoded.SidebarVisible);
        Assert.Equal(original.ActiveTab, decoded.ActiveTab);
        Assert.Equal(original.CleanupAutoTagKept, decoded.CleanupAutoTagKept);
        Assert.Equal(original.RestructureTreeMode, decoded.RestructureTreeMode);
        Assert.Equal(original.LibraryKindFilter, decoded.LibraryKindFilter);
        Assert.Equal(original.PeopleHideUnknown, decoded.PeopleHideUnknown);
        Assert.Equal(original.GpuExecutionProviderOverride, decoded.GpuExecutionProviderOverride);
        Assert.Equal(original.WelcomeSheetSeen, decoded.WelcomeSheetSeen);
        Assert.Equal(original.DisableAutoInstallVulkanRuntime, decoded.DisableAutoInstallVulkanRuntime);
        Assert.Equal(original.SchemaVersion, decoded.SchemaVersion);
    }

    [Fact]
    public void Serializer_OmitsNullStringProperties()
    {
        var s = new AppSettings { LastFolderPath = null, GpuExecutionProviderOverride = null };
        var json = JsonSerializer.Serialize(s, s_options);
        Assert.DoesNotContain("lastFolderPath", json);
        Assert.DoesNotContain("gpuExecutionProviderOverride", json);
    }

    [Fact]
    public void Serializer_UsesCamelCaseFieldNames()
    {
        var s = new AppSettings { ActiveTab = "people", SidebarVisible = false };
        var json = JsonSerializer.Serialize(s, s_options);
        Assert.Contains("\"activeTab\"", json);
        Assert.Contains("\"sidebarVisible\"", json);
        Assert.DoesNotContain("\"ActiveTab\"", json);
        Assert.DoesNotContain("\"SidebarVisible\"", json);
    }

    [Fact]
    public void Deserializer_IsCaseSensitive()
    {
        var pascalJson = "{\"ActiveTab\":\"people\"}";
        var decoded = JsonSerializer.Deserialize<AppSettings>(pascalJson, s_options);
        Assert.NotNull(decoded);
        Assert.Equal("library", decoded!.ActiveTab);
    }

    [Fact]
    public void Deserializer_IgnoresUnknownFields()
    {
        var futureJson = "{\"activeTab\":\"people\",\"someFutureField\":42,\"anotherFuture\":\"x\"}";
        var decoded = JsonSerializer.Deserialize<AppSettings>(futureJson, s_options);
        Assert.NotNull(decoded);
        Assert.Equal("people", decoded!.ActiveTab);
    }

    [Fact]
    public void Deserializer_NullJson_ReturnsNull()
    {
        var decoded = JsonSerializer.Deserialize<AppSettings>("null", s_options);
        Assert.Null(decoded);
    }

    [Fact]
    public void Deserializer_EmptyObject_AppliesDefaults()
    {
        var decoded = JsonSerializer.Deserialize<AppSettings>("{}", s_options);
        Assert.NotNull(decoded);
        Assert.Equal("library", decoded!.ActiveTab);
        Assert.True(decoded.SidebarVisible);
        Assert.Equal(5, decoded.SchemaVersion);
    }

    [Theory]
    [InlineData("auto", "auto")]
    [InlineData("AUTO", "auto")]
    [InlineData("cpu", "cpu")]
    [InlineData("CPU", "cpu")]
    public void Sanitize_AllowsAutoAndCpuOverrides(string raw, string expected)
    {
        var s = new AppSettings { GpuExecutionProviderOverride = raw };
        AppSettings.Sanitize(s);
        Assert.Equal(expected, s.GpuExecutionProviderOverride);
    }

    [Theory]
    [InlineData("cuda")]
    [InlineData("tensorrt")]
    [InlineData("directml")]
    [InlineData("openvino")]
    [InlineData("qnn")]
    [InlineData("")]
    [InlineData(@"C:\evil.dll")]
    public void Sanitize_CoercesRemovedAndInvalidEpOverridesToAuto(string raw)
    {
        var json = JsonSerializer.Serialize(new AppSettings { GpuExecutionProviderOverride = raw }, s_options);
        var decoded = JsonSerializer.Deserialize<AppSettings>(json, s_options)!;
        AppSettings.Sanitize(decoded);
        Assert.Null(decoded.GpuExecutionProviderOverride);
    }
}
