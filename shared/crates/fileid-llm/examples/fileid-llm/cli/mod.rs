// SPDX-License-Identifier: Apache-2.0
//! Command-line front end shared by the `fileid-llm` binary and the gate driver.

mod args;
mod batch;
mod commands;
mod describe;
mod json_out;
mod session;

use args::Args;
use fileid_llm::error::Result;

pub fn run(args: &[String]) -> Result<String> {
    let Some((command, rest)) = args.split_first() else {
        return Ok(commands::USAGE.to_string());
    };
    let parsed = Args::parse(
        rest,
        &[
            "chat",
            "image-last",
            "exact",
            "llama-attention",
            "fast-attention",
            "vulkan",
            "metal",
            "sequential",
            "no-prefix-cache",
        ],
    )?;
    match command.as_str() {
        "gen" => commands::generate(&parsed),
        "tokenize" => commands::tokenize(&parsed),
        "logits" => commands::dump_logits(&parsed),
        "bench" => commands::bench(&parsed),
        "describe" => describe::describe(&parsed),
        "describe-many" => describe::describe_many(&parsed),
        "describe-batch" => batch::describe_batch(&parsed),
        "embed-image" => describe::embed(&parsed),
        _ => Ok(commands::USAGE.to_string()),
    }
}

#[cfg(test)]
mod tests;
