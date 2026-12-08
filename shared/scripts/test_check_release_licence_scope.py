#!/usr/bin/env python3
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_release_licence_scope as scope  # noqa: E402


def write(root: Path, relative: str, text: str) -> None:
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


class RepositoryTests(unittest.TestCase):
    def test_repository_passes(self):
        self.assertEqual(scope.codec_failures() + scope.pdfium_failures() + scope.fixture_failures() + scope.symbol_failures(), [])


class CodecTests(unittest.TestCase):
    def failures(self, files: dict[str, str]) -> list[str]:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for relative, text in files.items():
                write(root, relative, text)
            with mock.patch.object(scope, "ROOT", root):
                return scope.codec_failures() + scope.fixture_failures()

    def test_workflow_that_bundles_ffmpeg_fails(self):
        self.assertTrue(self.failures({".github/workflows/release.yml": "run: cp ffmpeg dist/\n"}))

    def test_packaging_recipe_with_openh264_fails(self):
        self.assertTrue(self.failures({"packaging/flatpak/app.yaml": "- install libopenh264.so\n"}))

    def test_gpl_configure_flag_in_a_recipe_fails(self):
        self.assertTrue(self.failures({"platforms/windows/build/publish-bundle.ps1": "./configure --enable-gpl\n"}))

    def test_libx264_fixture_fails(self):
        self.assertTrue(self.failures({"platforms/windows/src/engine/src/a.rs": 'const C: &str = "--enable-libx264";\n'}))

    def test_video_fixture_generators_may_name_the_encoders_that_make_test_files(self):
        text = 'encoder = "libx264"\n'
        self.assertEqual(self.failures({"shared/crates/fileid-video/tests/make_fixtures.py": text}), [])
        self.assertTrue(self.failures({"shared/crates/fileid-video/src/lib.rs": text}))

    def test_aur_optional_system_package_is_allowed(self):
        self.assertEqual(self.failures({"packaging/aur/PKGBUILD": "optdepends=(\n  'ffmpeg: video keyframe thumbnails'\n)\n"}), [])

    def test_dev_only_stager_must_refuse_release_builds(self):
        files = {"platforms/windows/build/stage-media.ps1": "Copy ffmpeg.exe\n"}
        self.assertTrue(any("CI_RELEASE" in failure for failure in self.failures(files)))
        files = {"platforms/windows/build/stage-media.ps1": "if ($env:CI_RELEASE -eq 'true') { throw }\nCopy ffmpeg.exe\n"}
        self.assertEqual(self.failures(files), [])


class PdfiumTests(unittest.TestCase):
    GUARDS = {
        "platforms/windows/build/publish-bundle.ps1": 'throw "pdfium must not ship"\n',
        "platforms/windows/build/verify-store-package.ps1": 'throw "The package carries pdfium"\n',
        "platforms/windows/installer/FileID.Msi/FileID.Msi.wixproj": '<Error Text="pdfium must not ship" />\n',
    }

    def failures(self, files: dict[str, str]) -> list[str]:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for relative, text in {**self.GUARDS, **files}.items():
                write(root, relative, text)
            with mock.patch.object(scope, "ROOT", root):
                return scope.pdfium_failures()

    def test_guards_that_refuse_pdfium_pass(self):
        self.assertEqual(self.failures({}), [])

    def test_a_recipe_that_stages_pdfium_fails(self):
        self.assertTrue(self.failures({"platforms/windows/build/publish-store.ps1": "Copy-Item pdfium.dll $stage\n"}))
        self.assertTrue(self.failures({"scripts/build-tools.ps1": "foreach ($required in @('pdfium.dll')) {}\n"}))

    def test_a_shipped_manifest_or_lock_with_pdfium_fails(self):
        self.assertTrue(self.failures({"platforms/windows/src/engine/Cargo.toml": 'pdfium-render = "0.9"\n'}))
        self.assertTrue(self.failures({"platforms/linux/Cargo.lock": 'name = "pdfium-render"\n'}))

    def test_a_guard_that_stops_refusing_fails(self):
        self.assertTrue(self.failures({"platforms/windows/build/verify-store-package.ps1": "Write-Host ok\n"}))


class SymbolTests(unittest.TestCase):
    def failures(self, files: dict[str, str]) -> list[str]:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for relative, text in files.items():
                write(root, relative, text)
            with mock.patch.object(scope, "ROOT", root):
                return scope.symbol_failures()

    def test_sf_symbol_named_asset_in_windows_tree_fails(self):
        self.assertTrue(self.failures({"platforms/windows/src/Assets/square.and.arrow.up.svg": "<svg/>"}))

    def test_svg_that_credits_sf_symbols_in_linux_tree_fails(self):
        self.assertTrue(self.failures({"platforms/linux/data/x.svg": "<!-- exported from SF Symbols -->"}))

    def test_project_icon_and_apple_symbols_pass(self):
        self.assertEqual(self.failures({"platforms/linux/data/io.github.fileid.FileID.svg": "<svg/>",
                                        "platforms/apple/app/x.symbolset": "x"}), [])


if __name__ == "__main__":
    unittest.main()
