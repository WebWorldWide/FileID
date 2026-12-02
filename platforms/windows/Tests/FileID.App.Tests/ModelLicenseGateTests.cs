using FileID.Services;
using Xunit;

namespace FileID.App.Tests;

public sealed class ModelLicenseGateTests
{
    [Theory]
    [InlineData("gemma_3_4b", "Gemma")]
    [InlineData("gemma_3_12b", "Gemma")]
    [InlineData("paligemma_3b", "Gemma")]
    [InlineData("arcface", "FaceGrouping")]
    [InlineData("arcface_default", "FaceGrouping")]
    [InlineData("yunet_sface", "FaceGrouping")]
    [InlineData("face_mesh", "FaceGrouping")]
    public void RestrictedModelKindsRequireExpectedPolicy(string modelKind, string policy)
    {
        Assert.Equal(policy, ModelLicenseGate.PolicyKeyForModelKind(modelKind));
    }

    [Theory]
    [InlineData("qwen2_5_vl_7b")]
    [InlineData("qwen3_vl_4b")]
    [InlineData("qwen3_vl_8b")]
    [InlineData("mistral_small_3_2")]
    [InlineData("ort_openvino_x64")]
    [InlineData("ort_cuda_x64")]
    [InlineData("cudnn_runtime_x64")]
    [InlineData("llama_runtime_cuda_x64")]
    [InlineData("mobileclip_s2")]
    public void PermissiveModelKindsDoNotRequireAcceptance(string modelKind)
    {
        Assert.Null(ModelLicenseGate.PolicyKeyForModelKind(modelKind));
    }
}
