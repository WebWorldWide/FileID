#!/usr/bin/env python3
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_model_catalog as catalog  # noqa: E402


def hop(repo: str, model_type: str | None = None, **card: object) -> tuple[str, dict]:
    info: dict = {"id": repo, "cardData": card}
    if model_type:
        info["config"] = {"model_type": model_type}
    return repo, info


class ModelNameTests(unittest.TestCase):
    def test_strips_publisher_prefix_and_conversion_suffixes(self) -> None:
        self.assertEqual(catalog.model_name("bartowski/mistralai_Voxtral-Mini-3B-2507-GGUF"), "Voxtral-Mini-3B-2507")
        self.assertEqual(catalog.model_name("ggml-org/Qwen3-VL-30B-A3B-Instruct-Q8_0-GGUF"), "Qwen3-VL-30B-A3B-Instruct")
        self.assertEqual(catalog.model_name("mlx-community/gemma-3n-E2B-it-lm-4bit"), "gemma-3n-E2B-it")
        self.assertEqual(catalog.model_name("Qwen/Qwen3-4B-MLX-4bit"), "Qwen3-4B")


class IdentityTests(unittest.TestCase):
    def check(self, chain: list[tuple[str, dict]]) -> str | None:
        upstream, info = catalog.upstream_of(chain)
        return catalog.identity_problem(chain, upstream, info)

    def test_card_copied_from_another_model_is_rejected(self) -> None:
        chain = [
            hop("mlx-community/gemma-3-4b-it-qat-4bit", "gemma3"),
            hop("OpenGVLab/InternVL3-1B-Instruct", "internvl_chat"),
        ]
        self.assertIn("does not match repo", self.check(chain))

    def test_fine_tune_listed_as_its_base_is_rejected(self) -> None:
        chain = [
            hop("mlx-community/olmOCR-2-7B-1025-mlx-8bit", "qwen2_5_vl"),
            hop("Qwen/Qwen2.5-VL-7B-Instruct", "qwen2_5_vl"),
        ]
        self.assertIn("does not match repo", self.check(chain))

    def test_instruct_conversion_of_declared_base_is_rejected(self) -> None:
        chain = [hop("mlx-community/Qwen2.5-7B-Instruct-4bit", "qwen2"), hop("Qwen/Qwen2.5-7B", "qwen2")]
        self.assertIn("declared base", self.check(chain))

    def test_architecture_mismatch_is_rejected(self) -> None:
        chain = [
            hop("mlx-community/PaddleOCR-VL-1.5-4bit", "paddleocr_vl"),
            hop("PaddlePaddle/PaddleOCR-VL-1.5", "ernie4_5"),
        ]
        self.assertIn("architecture", self.check(chain))

    def test_unresolvable_upstream_is_rejected(self) -> None:
        chain = [hop("lmstudio-community/gemma-4-26B-A4B-it-QAT-MLX-4bit", "gemma4"), ("google/gemma-4-26B-A4B-it-QAT", {})]
        self.assertIn("cannot resolve", self.check(chain))

    def test_community_conversion_resolves_to_the_original_release(self) -> None:
        chain = [
            hop("mlx-community/Mistral-Small-3.2-24B-Instruct-2506-4bit", "mistral3"),
            hop("mlx-community/Mistral-Small-3.2-24B-Instruct-2506-bf16", "mistral3"),
            hop("mistralai/Mistral-Small-3.2-24B-Instruct-2506", "mistral3"),
        ]
        self.assertEqual(catalog.upstream_of(chain)[0], "mistralai/Mistral-Small-3.2-24B-Instruct-2506")
        self.assertIsNone(self.check(chain))

    def test_fine_tune_named_after_its_base_is_rejected(self) -> None:
        chain = [
            hop("bartowski/EVA-Qwen2.5-14B-v0.2-GGUF"),
            hop("EVA-UNIT-01/EVA-Qwen2.5-14B-v0.2", "qwen2"),
            hop("Qwen/Qwen2.5-14B", "qwen2"),
        ]
        self.assertIn("named after its base", self.check(chain))

    def test_pruned_derivative_is_rejected(self) -> None:
        chain = [
            hop("mlx-community/Qwen3.6-35B-A3B-OptiQ-4bit-REAP-19B", "qwen3_5_moe"),
            hop("Qwen/Qwen3.6-35B-A3B", "qwen3_5_moe"),
        ]
        self.assertIn("resized derivative", self.check(chain))

    def test_matching_conversion_passes(self) -> None:
        chain = [
            hop("lmstudio-community/Phi-3.1-mini-4k-instruct-GGUF"),
            hop("microsoft/Phi-3-mini-4k-instruct", "phi3"),
        ]
        self.assertIsNone(self.check(chain))


class LineageTests(unittest.TestCase):
    def test_reviewed_upstream_replaces_the_card_base(self) -> None:
        repo = "mlx-community/Qwen2.5-7B-Instruct-4bit"
        cache = {"Qwen/Qwen2.5-7B-Instruct": {"id": "Qwen/Qwen2.5-7B-Instruct", "config": {"model_type": "qwen2"}}}
        _, info = hop(repo, "qwen2", base_model="Qwen/Qwen2.5-7B")
        chain = catalog.lineage(repo, cache, info=info)
        self.assertEqual([name for name, _ in chain], [repo, "Qwen/Qwen2.5-7B-Instruct"])
        upstream, upstream_info = catalog.upstream_of(chain)
        self.assertIsNone(catalog.identity_problem(chain, upstream, upstream_info))

    def test_moved_repository_takes_its_redirected_id(self) -> None:
        cache = {"rednote-hilab/dots.ocr": {"id": "dots-studio/dots.ocr"}}
        _, info = hop("ggml-org/dots.ocr-GGUF", base_model="rednote-hilab/dots.ocr")
        chain = catalog.lineage("ggml-org/dots.ocr-GGUF", cache, info=info)
        self.assertEqual(chain[1][0], "dots-studio/dots.ocr")


class DedupTests(unittest.TestCase):
    def test_one_publisher_prefers_4bit_mlx_over_full_precision(self) -> None:
        ranks = {repo: catalog.mlx_quant_rank(repo) for repo in
                 ["Qwen/Qwen3-30B-A3B-MLX-4bit", "Qwen/Qwen3-30B-A3B-MLX-8bit", "mlx-community/MiniCPM-V-4.7-35B-A3B-mxfp4",
                  "Qwen/Qwen3-30B-A3B-MLX-bf16"]}
        self.assertEqual(sorted(ranks, key=ranks.get), list(ranks))


class LicenseReferenceTests(unittest.TestCase):
    def test_restricted_license_name_overrides_apache_field(self) -> None:
        _, info = hop("Qwen/Qwen2.5-VL-3B-Instruct", license="apache-2.0", license_name="qwen-research")
        self.assertTrue(catalog.restricted_license_reference(info))

    def test_permissive_license_link_to_own_license_passes(self) -> None:
        _, info = hop("Qwen/Qwen3-4B", license="apache-2.0", license_link="https://huggingface.co/Qwen/Qwen3-4B/blob/main/LICENSE")
        self.assertFalse(catalog.restricted_license_reference(info))

    def test_reviewed_internvl3_card_covers_its_ancestors(self) -> None:
        chain = [
            hop("ggml-org/InternVL3-1B-Instruct-GGUF"),
            hop("OpenGVLab/InternVL3-1B-Instruct", license="apache-2.0", license_name="qwen"),
            hop("OpenGVLab/InternVL3-1B-Pretrained", license="apache-2.0", license_name="qwen"),
        ]
        self.assertFalse(any(catalog.restricted_license_reference(info) for _, info in catalog.license_chain(chain)))

    def test_denylist_covers_llama_distills_and_restricted_lines(self) -> None:
        for name in ["deepseek-ai/DeepSeek-R1-Distill-Llama-8B", "Qwen/Qwen2.5-3B-Instruct", "Qwen/Qwen2-VL-72B-Instruct",
                     "apple/FastVLM-1.5B", "LiquidAI/LFM2-VL-450M", "google/embeddinggemma-2",
                     "huihui-ai/Huihui-Qwen3.5-4B-Claude-4.6-Opus-abliterated", "OBLITERATUS/Qwen3.8-27B-OBLITERATED",
                     "cognitivecomputations/Dolphin-Mistral-24B-Venice-Edition", "dphn/Dolphin3.0-Qwen2.5-1.5B", "yuxinlu1/gemma-4-12B-coder-fable5-composer2.5-v1"]:
            with self.subTest(name=name):
                self.assertIsNotNone(catalog.restricted_reason(name))
        for name in ["Qwen/Qwen2.5-32B-Instruct", "Qwen/Qwen2.5-VL-7B-Instruct", "HuggingFaceTB/SmolLM2-1.7B-Instruct",
                     "google/embeddinggemma-300m", "mistralai/Devstral-Small-2-24B-Instruct-2512",
                     "openai/gpt-oss-20b", "deepseek-ai/DeepSeek-R1-Distill-Qwen-14B", "NousResearch/Hermes-2-Pro-Mistral-7B"]:
            with self.subTest(name=name):
                self.assertIsNone(catalog.restricted_reason(name))


class ReviewedBuildTests(unittest.TestCase):
    INFO = {"id": "Qwen/Qwen3-VL-2B-Instruct-GGUF", "sha": "b" * 40}
    BASE_INFO = {"pipeline_tag": "image-text-to-text", "createdAt": "2025-10-19T00:00:00.000Z"}

    @staticmethod
    def file(path: str) -> dict:
        return {"path": path, "sha256": "a" * 64, "bytes": 10}

    def build(self, files: list[dict], *options: str) -> dict | None:
        with mock.patch.object(catalog, "gguf_files", return_value=files):
            return catalog.build_gguf_entry(self.INFO, "Qwen/Qwen3-VL-2B-Instruct", self.BASE_INFO, "apache-2.0", *options)

    def test_the_review_picks_the_quantization_and_the_projector(self) -> None:
        files = [self.file(name) for name in ["m-Q8_0.gguf", "m-Q4_K_M.gguf", "mmproj-F16.gguf", "mmproj-Q8_0.gguf"]]
        entry = self.build(files, "Q4_K_M", "Q8_0")
        self.assertEqual([(f["role"], f["path"]) for f in entry["files"]], [("model", "m-Q4_K_M.gguf"), ("projector", "mmproj-Q8_0.gguf")])
        self.assertEqual((entry["quantization"], entry["id"]), ("Q4_K_M", "qwen3_vl_2b_instruct_gguf_q4_k_m"))

    def test_discovery_still_takes_the_preferred_quantization_and_projector(self) -> None:
        files = [self.file(name) for name in ["m-Q8_0.gguf", "m-Q4_K_M.gguf", "mmproj-F16.gguf", "mmproj-Q8_0.gguf"]]
        entry = self.build(files)
        self.assertEqual([f["path"] for f in entry["files"]], ["m-Q4_K_M.gguf", "mmproj-F16.gguf"])

    def test_reasoning_filter_checks_model_name_not_publisher(self) -> None:
        files = [self.file("m-Q4_K_M.gguf"), self.file("mmproj-F16.gguf")]
        with mock.patch.object(catalog, "gguf_files", return_value=files):
            for name, expected in [("Inkling-2-Mini", True), ("Inkling-Thinking", False)]:
                info = {"id": f"unsloth/{name}-GGUF", "sha": "b" * 40}
                result = catalog.build_gguf_entry(info, "thinkingmachines/" + name, self.BASE_INFO, "apache-2.0")
                self.assertEqual(result is not None, expected)

    def test_a_split_model_is_never_built(self) -> None:
        files = [self.file(name) for name in ["m-Q4_K_M-00001-of-00002.gguf", "m-Q4_K_M-00002-of-00002.gguf", "mmproj-Q8_0.gguf"]]
        self.assertIsNone(self.build(files, "Q4_K_M", "Q8_0"))

    def test_every_reviewed_build_is_a_publisher_repository_in_the_shipped_catalog(self) -> None:
        shipped = json.loads((Path(__file__).resolve().parents[1] / "models/catalog.json").read_text())["entries"]
        for spec in catalog.REVIEWED_BUILDS:
            with self.subTest(repo=spec["repo"]):
                self.assertIn(spec["repo"].split("/", 1)[0], catalog.PUBLISHERS)
                self.assertIsNone(catalog.restricted_reason(spec["repo"]))
                entries = [e for e in shipped if e["repo"] == spec["repo"] and e["quantization"] == spec["quantization"]]
                self.assertEqual(len(entries), 1)
                self.assertEqual(entries[0]["role"], spec.get("role", "vision"))
                self.assertEqual([f["role"] for f in entries[0]["files"]], ["model", "projector"] if entries[0]["role"] == "vision" else ["model"])
                if spec.get("revision"):
                    self.assertEqual(entries[0]["revision"], spec["revision"])
                    self.assertEqual(entries[0]["upstream"], spec["upstream"])
                    self.assertEqual(entries[0]["license"], spec["license"])
                    self.assertEqual({f["path"]: f["sha256"] for f in entries[0]["files"]}, spec["files"])
                self.assertTrue(all(len(f["sha256"]) == 64 and f["url"].count(entries[0]["revision"]) == 1 for f in entries[0]["files"]))

    def test_adding_reviewed_builds_leaves_every_other_entry_as_it_is(self) -> None:
        shipped = Path(__file__).resolve().parents[1] / "models/catalog.json"
        before = json.loads(shipped.read_text())
        spec = next(item for item in catalog.REVIEWED_BUILDS
                    if item["repo"] == self.INFO["id"] and item["quantization"] == "Q4_K_M")
        reviewed_id = "qwen3_vl_2b_instruct_gguf_q4_k_m"
        before["entries"] = [entry for entry in before["entries"] if entry["id"] != reviewed_id]
        files = [self.file(name) for name in ["Q-Q4_K_M.gguf", "mmproj-F16.gguf", "mmproj-Q8_0.gguf"]]
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "catalog.json"
            output.write_text(json.dumps(before))
            vetted = ([], "Qwen/Qwen3-VL-2B-Instruct", self.BASE_INFO, "apache-2.0")
            with mock.patch.object(catalog, "get", return_value={**self.INFO, "id": spec["repo"]}), \
                    mock.patch.object(catalog, "vet", return_value=vetted), mock.patch.object(catalog, "gguf_files", return_value=files), \
                    mock.patch.object(catalog, "REVIEWED_BUILDS", [spec]):
                self.assertEqual(catalog.add_reviewed_builds(output, {}), 0)
            after = json.loads(output.read_text())
        by_id = {entry["id"]: entry for entry in before["entries"]}
        for entry in after["entries"]:
            if entry["id"] != reviewed_id:
                self.assertEqual(entry, by_id[entry["id"]])
        self.assertEqual(len(after["entries"]), len(before["entries"]) + 1)
        self.assertEqual(after["entries"], sorted(after["entries"], key=catalog.sort_key))

    def test_reviewed_builds_refuse_to_replace_existing_weights(self) -> None:
        shipped = Path(__file__).resolve().parents[1] / "models/catalog.json"
        original = shipped.read_text()
        spec = {"repo": "test/pinned", "quantization": "Q4_K_M", "role": "vision"}
        conflicting = {"id": "qwen3_vl_2b_instruct_gguf_q4_k_m", "role": "vision", "name": "changed", "files": [], "parametersBillion": 2.0, "activeParametersBillion": None}
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "catalog.json"
            output.write_text(original)
            vetted = ([], "Qwen/Qwen3-VL-2B-Instruct", self.BASE_INFO, "apache-2.0")
            with mock.patch.object(catalog, "get", return_value=self.INFO), \
                    mock.patch.object(catalog, "vet", return_value=vetted), \
                    mock.patch.object(catalog, "build_gguf_entry", return_value=conflicting), \
                    mock.patch.object(catalog, "REVIEWED_BUILDS", [spec]):
                self.assertEqual(catalog.add_reviewed_builds(output, {}), 1)
            self.assertEqual(output.read_text(), original)


class LanguageModelTests(unittest.TestCase):
    def test_image_generators_and_tts_are_not_language_models(self) -> None:
        cases = [
            ({"id": "unsloth/Qwen-Image-GGUF", "gguf": {"architecture": "qwen_image"}}, "Qwen/Qwen-Image", {}),
            ({"id": "unsloth/ERNIE-Image-Turbo-GGUF", "gguf": {"architecture": "wan"}}, "baidu/ERNIE-Image-Turbo", {}),
            ({"id": "mlx-community/Qwen-Image-2512-8bit", "library_name": "mflux"}, "Qwen/Qwen-Image-2512", {}),
            ({"id": "mlx-community/VoxCPM2-8bit", "config": {"model_type": "voxcpm2"}}, "openbmb/VoxCPM2", {}),
            ({"id": "mlx-community/Qwen3-TTS-12Hz-1.7B-CustomVoice-8bit"}, "Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice",
             {"pipeline_tag": "text-to-speech"}),
        ]
        for info, base, base_info in cases:
            with self.subTest(repo=info["id"]):
                self.assertTrue(catalog.not_language_model(info, base, base_info))

    def test_language_and_speech_recognition_models_pass(self) -> None:
        for info, base in [
            ({"id": "ggml-org/Qwen3-VL-2B-Instruct-GGUF", "gguf": {"architecture": "qwen3vl"}}, "Qwen/Qwen3-VL-2B-Instruct"),
            ({"id": "ggml-org/Qwen3-ASR-0.6B-GGUF", "pipeline_tag": "automatic-speech-recognition"}, "Qwen/Qwen3-ASR-0.6B"),
        ]:
            with self.subTest(repo=info["id"]):
                self.assertFalse(catalog.not_language_model(info, base, {}))

    def test_frognano_is_never_offered_as_vision(self) -> None:
        self.assertEqual(catalog.ROLE_OVERRIDES["microsoft/FrogNano-4B-2609"], "text")

    def test_language_model_only_build_is_text(self) -> None:
        self.assertEqual(catalog.ROLE_OVERRIDES["mlx-community/gemma-3n-E2B-it-lm-4bit"], "text")


if __name__ == "__main__":
    unittest.main()
