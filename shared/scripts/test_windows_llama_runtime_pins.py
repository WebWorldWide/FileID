"""Source pins: the Windows ARM64 packages stage the SHA-256-pinned llama.cpp runtime."""
import pathlib
import re
import unittest

W = pathlib.Path(__file__).resolve().parents[2] / "platforms" / "windows"


def read(rel):
    return (W / rel).read_text(encoding="utf-8")


class LlamaRuntimePins(unittest.TestCase):
    def test_both_archives_pinned(self):
        s = read("build/fetch-store-runtimes.ps1")
        self.assertIn("llama-b12774-bin-win-vulkan-$Architecture.zip", s)
        self.assertRegex(s, r"'x64'\s*=\s*'[0-9a-f]{64}'")
        self.assertRegex(s, r"'arm64'\s*=\s*'[0-9a-f]{64}'")
        self.assertIn("[string]$Architecture", s)

    def test_arm64_msi_and_bundle_stage_runtime(self):
        s = read("build/publish-bundle.ps1")
        arm = s[s.index("if (-not $SkipArm64)"):]
        self.assertIn('Stage-LlamaRuntime "win-arm64" "arm64" 0xAA64', arm)
        self.assertIn("-Architecture $platform", s)

    def test_msi_requires_runtime_on_every_platform(self):
        s = read("installer/FileID.Msi/FileID.Msi.wixproj")
        self.assertRegex(s, r"Condition=\"!Exists\('\$\(PublishRoot\)\\RuntimeBundles\\llama\.cpp\\llama-server\.exe'\)\"")

    def test_store_arm64_checks_machine(self):
        self.assertIn("'x64', 'arm64'", read("build/publish-store.ps1"))
        v = read("build/verify-store-package.ps1")
        self.assertIn("0xAA64", v)
        self.assertIn("RuntimeBundles/llama.cpp/llama-server.exe", v)


if __name__ == "__main__":
    unittest.main()
