// SPDX-License-Identifier: Apache-2.0
use std::path::PathBuf;
use std::process::ExitCode;

use fileid_llm::convert::convert;
use fileid_llm::gguf::GgmlType;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [model_dir, output, dtype] = args.as_slice() else {
        eprintln!("usage: fileid-llm-convert <mlx-model-dir> <output.gguf> <q8_0|f16|q4_k>");
        return ExitCode::from(2);
    };
    let dtype = match dtype.as_str() {
        "q8_0" => GgmlType::Q8_0,
        "f16" => GgmlType::F16,
        "q4_k" => GgmlType::Q4K,
        other => {
            eprintln!("unknown type {other}");
            return ExitCode::from(2);
        }
    };
    match convert(&PathBuf::from(model_dir), &PathBuf::from(output), dtype) {
        Ok(report) => {
            println!(
                "{{\"tensors\":{},\"bytes\":{},\"dtype\":\"{dtype:?}\"}}",
                report.tensors, report.bytes
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("conversion failed: {e}");
            ExitCode::FAILURE
        }
    }
}
