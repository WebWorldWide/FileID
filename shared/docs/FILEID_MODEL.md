# FileID model pilot

An experimental text adapter has been trained and evaluated locally. The app keeps its existing defaults. The TRAIN tasks in the [production plan](../../design-preview/production.html) track the decision from base model through release.

## First training results

The [pilot](../scripts/training/fileid_pilot.py) trains a low-rank update to the final MLP down projection of Qwen3 0.6B. It scores four possible tokens for a file-selection question. Three represent the listed files and one means there is no unique match. The rest of the model stays frozen. No personal files, prompts, scans or model-generated captions were used in training or evaluation.

| Run | Train | Validation | Test | Unmodified base | With adapter |
| --- | ---: | ---: | ---: | ---: | ---: |
| Rank 8 | 192 | 64 | 96 | 19/96 | 51/96 |
| Rank 32 | 1,280 | 128 | 192 | 43/192 | 123/192 |

The expanded trial achieved 64.1% on a fresh test set. The photo, audio, largest-file and newest-file tasks scored 37, 31, 27 and 28 out of 48 respectively. Each task balances all four answers. Uniform guessing would average 25%. The expansion used the same task templates with different names for validation and test. Changing the test set means the difference between the two rows is not a controlled estimate of the benefit of rank or data size. This is a constrained text task. It does not establish visual understanding, general chat quality or suitability for automated actions.

Validation loss selected epoch 25 in the expanded trial. The final replay loaded the saved weights, merged the update into the frozen layer in memory and reproduced every per-task count. Adapter SHA-256 was `5687cc8b2aa97b416132b27e2611ab9a574d98250c79270c6c608a14f80fb338`. No weights are included in the repository or application. The adapter format is experimental.

To reproduce the experiment, place only the nine files specified by `PINS` from the [original checkpoint](https://huggingface.co/Qwen/Qwen3-0.6B/tree/c1899de289a04d12100db370d81485cdf75e47ca) in a development directory. The tested environment used Python 3.14, CPU PyTorch 2.12.1, Transformers 5.13.0 and safetensors. The scripts disable remote model code and use local weights. Outputs require a new directory. Seed 319 and six CPU threads were used. Numerical results may vary across builds.

```sh
python -B shared/scripts/training/test_fileid_pilot.py
python -B shared/scripts/training/fileid_pilot.py /local/base /local/trial --expanded
python -B shared/scripts/training/verify_pilot.py /local/base /local/trial
```

## Transfer to new questions

The [transfer test](../scripts/training/transfer.py) uses 96 new examples with different wording, separators, extensions, size ranges, dates, partial ties and multiple matches. On these questions the expanded adapter scored **31/96**, compared with **33/96** for its unmodified base. Metadata rules supplied with the task and structured fields scored **96/96**. Those rules have access to the intended operation and the extension lists used by the generator. That comparison shows why FileID should use code for exact operations. It does not measure natural language understanding by the rules. The adapter has not demonstrated a gain that carries over to this second set.

## Search intent experiment

A separate rank-8 adapter learns to identify one of five requests. The choices are image, audio, largest by bytes, most recently modified or unsupported. It never selects paths or performs actions. The [English requests](../scripts/training/intent.py) are hand-authored, with all variants of each request confined to a single split. The training set has 240 prompts derived from 60 requests. Validation uses 40 prompts derived from 20 more requests. The final evaluation uses 50 separate requests, ten per class.

The unmodified checkpoint scored **26/50** and the adapter scored **41/50**. A simple keyword comparison added after the pilot scored **27/50**. It counts words unique to one training class and returns unsupported for ties or no matches. Scores were 8/10 for images, 9/10 for audio, 9/10 for largest, 8/10 for newest and 7/10 for unsupported or ambiguous requests. Missing three unsupported requests rules out trusting it to decide whether an operation is safe. In particular, language model output cannot authorize any file change. The chosen epoch was 16. Adapter SHA-256 was `4eb1fc72d38a4ddfa4dfde520aabf235b710f1b6256c5e315b06133647bebe07`.

```sh
python -B shared/scripts/training/verify_pilot.py /local/base /local/trial --transfer
python -B shared/scripts/training/fileid_pilot.py /local/base /local/intent --intent
python -B shared/scripts/training/verify_pilot.py /local/base /local/intent
python -B shared/scripts/training/intent.py
```

### Standalone Rust comparison

The [intent baseline](../scripts/training/intent_baseline.rs) trains a five-class linear classifier with word and character features. It uses only the Rust standard library. It embeds the shared [request groups](../scripts/training/intent_groups.tsv) at compile time. The program fits weights in memory at startup and discards them when it exits. It does not need Python, PyTorch, a checkpoint, a network connection or a file catalog. Its output is one category. It has no permission to perform an operation.

Windows and Linux x64 each scored 29/50 on the same requests, including 7/10 for unsupported requests. The adapter is stronger on this set. The Rust comparison was created after seeing the adapter scores, so these are development results. Keep the classifier outside the shipping application.

```sh
cd shared/scripts/training
rustc --edition 2024 -O --test intent_baseline.rs -o intent-check
./intent-check
rustc --edition 2024 -O -C strip=symbols intent_baseline.rs -o intent-baseline
./intent-baseline
./intent-baseline "find the newest file"
```

Both sets are small development checks. Freeze a larger independently authored set for the next comparison. Include mixed requests, ambiguous dates, unsupported operations, negations and other languages. Compare against a simple keyword system as well as stock models, with separate reporting for incorrect acceptance of unsupported requests.

## 1. Choose the base and document rights

Start with original training weights. GGUF files in the deployment catalog are useful evaluation targets. Preserve the source checkpoint revision, tokenizer, chat template, configuration, preprocessing code, projector, licenses and notices in a versioned manifest. Record a digest for every file and review any additional component terms before training, merging or redistribution. Keep executable repository code disabled.

- The compact text baseline is [Qwen3 0.6B at c1899de](https://huggingface.co/Qwen/Qwen3-0.6B/tree/c1899de289a04d12100db370d81485cdf75e47ca). Its [license file](https://huggingface.co/Qwen/Qwen3-0.6B/blob/c1899de289a04d12100db370d81485cdf75e47ca/LICENSE) names Apache 2.0. A text model can answer file questions from given metadata. It cannot observe the contents of an image by itself.
- For image descriptions compare [Qwen3-VL 2B](https://huggingface.co/Qwen/Qwen3-VL-2B-Instruct/tree/89644892e4d85e24eaac8bacfd4f463576704203) and [Qwen3-VL 4B](https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct/tree/ebb281ec70b05090aa6165b016eac8ec08e71b17) against the strongest compatible vision baseline. The repository metadata lists Apache 2.0. Obtain and archive the applicable terms for each component before selecting a base. A catalog label alone cannot settle redistribution rights.

## 2. Separate learning from evaluation

Use generated files or material with documented permission for training, evaluation and any intended distribution. Keep personal libraries, drive scans, prompts from users and benchmark fixtures out of training. Remove sensitive metadata and record source, rights, transformations and deletion requirements. Group near duplicates, related documents, renderings of the same source and media from the same event before assigning splits. Generate augmentations only within the training split.

Freeze an independent holdout before optimization. Include real licensed documents and photos, multilingual names, ambiguous cases, negatives and requests with insufficient evidence. Keep the final answer key separate from development prompts. Log data revisions and split hashes. If a holdout informs tuning, replace it for final evaluation.

## 3. Run a small adapter experiment

Train a low-rank adapter on an isolated development machine with storage on Relay. Start with the unmodified checkpoint as the control. Record the training environment, data manifest, random seeds, precision, target layers, adapter rank, schedule, peak memory, wall time and checkpoint hashes. Select a checkpoint using validation data. Keep training tools and datasets out of the consumer package.

## 4. Compare accuracy first

Use the same inputs, context limit, prompts, decoding settings and scoring rules for the base, adapter and best compatible stock model. Report exact matches separately for filename selection, OCR, grounded attributes, safe names, abstention and structured output. Require correct values as well as valid syntax. Have independent reviewers grade unsupported claims in captions. Report counts and paired uncertainty intervals by source group. Treat dangerous file suggestions and privacy regressions as blockers. Measure latency and memory separately.

The [Model lab](../../design-preview/production.html#models) has three public development checks. The native smoke test has five vision probes and two JSON checks. The second vision test has 16 grid questions and eight digit transcriptions. Four questions can refer to the same grid. The text test has five exact answers. These small, correlated samples help choose candidates for a larger evaluation. They cannot justify a new default.

## 5. Validate the product build

Compare the adapter, merged checkpoint and final quantized files. Repeat on low-memory CPU, integrated and discrete graphics, Apple silicon and any supported NPU. Verify which accelerator actually executes the model and record fallbacks. Test offline startup, memory pressure, thermals, cancellation and rollback. Keep a compact compatible option for smaller machines.

## 6. Decide on the default

Propose a FileID default only if it improves held-out accuracy over the strongest compatible baseline, meets safety and resource targets, and passes component and data rights review. Document limits, findings, hashes, attribution and all required notices in a model card. Obtain release approval. Preserve existing model choices and a tested path back to the previous bundle.

## Development measurements on 31 December 2026

On Windows x64 with an RTX 5080 requested through Vulkan, 33 of 34 installed GGUF variants finished the 24-question v3 test. SmolVLM Instruct Q4 returned HTTP 400 with an invalid token and stays unranked. The model server received the same 64-token budget and a request to disable reasoning for every variant. The answer score permits a terminal period on a word or one code fence around correct JSON. The exact column requires the requested format. Both scores require the correct value.

| Vision candidate | Answers | Exact | Estimated model memory |
| --- | ---: | ---: | ---: |
| Qwen2.5-VL 7B Q4_K_M | 23/24 | 18/24 | 7.54 GB |
| Ministral 3 14B Q4_K_M | 22/24 | 15/24 | 11.09 GB |
| InternVL3 8B Q4_K_M | 21/24 | 14/24 | 6.75 GB |
| Mistral Small 3.2 24B Q4_K_M | 21/24 | 18/24 | 18.09 GB |
| Granite Vision 5.0 4B Q4_K_M | 20/24 | 16/24 | 4.35 GB |

A one-answer lead on these questions is weak evidence. The 7B model tied the 24B model for exact answers. Under a 3 GB estimated model budget, MiniCPM-V 4.6 Q4_K_M and SmolVLM2 2.2B Q4_K_M each got 17/24. Actual memory depends on context, runtime and device. These scores do not establish performance on low-memory hardware.

In the separate CPU text test, Qwen3 4B Instruct 2507 Q4_K_M scored 5/5, Qwen3 1.7B Q8 scored 4/5, Qwen3 0.6B Q8 scored 2/5, Qwen3 0.6B Q4_K_M scored 1/5 and SmolLM2 360M Q4_K_M scored 0/5. The text runner used a fixed ChatML prompt and four CPU threads.

In the native five-probe test, requesting direct answers improved Qwen3.5 0.8B and 2B Q4_K_M from 0/5 to 4/5. JSON validity fell from 1/2 to 0/2 on 0.8B and rose from 1/2 to 2/2 on 2B. Qwen2.5-VL 7B completed a serial retry with 5/5 probes and 2/2 valid JSON after one failed concurrent run. Do not infer comparative latency from overlapping jobs. No default changed.
