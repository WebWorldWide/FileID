# FileID model pilot

This is a development plan. The current app keeps its existing defaults. The six TRAIN tasks in the [production plan](../../design-preview/production.html) track the decision from base model through release.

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
