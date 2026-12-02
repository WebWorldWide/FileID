using FileID.IpcSchema;
using Xunit;

namespace FileID.IpcSchema.Tests;

// The face grouping card reads its note and acceptance from the engine's model catalog (IPC 1.32.0), and removes face grouping through catalog actions.
public class FaceGroupingIpcTests
{
    private const string Item = """
        {"id":"face_grouping","name":"Face grouping","family":"Face grouping","upstream":"opencv/face_recognition_sface","role":"faces","format":"onnx","quantization":"fp32","license":"Apache-2.0","termsRequired":true,"termsText":"The note.","termsAccepted":false,"downloadBytes":38900000,"estimatedResidentGB":0.1,"tier":"tiny","status":"curated","runnable":true,"installed":true,"fits":true,"fitsNow":true}
        """;

    [Fact]
    public void ModelCatalogItem_ReadsTheNoteAndAcceptance()
    {
        var item = IpcCoder.Decode<ModelCatalogItem>(Item);
        Assert.Equal("faces", item.Role);
        Assert.True(item.TermsRequired);
        Assert.Equal("The note.", item.TermsText);
        Assert.False(item.TermsAccepted);
        Assert.True(item.Installed);
    }

    [Fact]
    public void ModelCatalogItem_LeavesTheNoteOutWhenThereIsNone()
    {
        var item = new ModelCatalogItem("qwen3_vl_4b", "Qwen3-VL 4B", "Qwen3", "Qwen/Qwen3-VL-4B-Instruct", "vision", "gguf",
            "Q4_K_M", "Apache-2.0", false, 4, 2_500_000_000, 3.5, "small", "curated", true, false, true, true);
        var json = IpcCoder.Encode(item);
        Assert.DoesNotContain("termsText", json);
        Assert.DoesNotContain("termsAccepted", json);
    }

    [Fact]
    public void CatalogRequest_CarriesTheFaceGroupingActions()
    {
        foreach (var action in new[] { "acceptFaceGrouping", "removeFaceGrouping" })
        {
            var request = new CatalogRequest("faces-1", action, null, null, null, null, null, null);
            var json = IpcCoder.Encode(request);
            Assert.Contains($"\"action\":\"{action}\"", json.Replace(" ", ""));
            Assert.Equal(action, IpcCoder.Decode<CatalogRequest>(json).Action);
        }
    }
}
