// SPDX-License-Identifier: Apache-2.0
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Instant;

use super::args::Args;
use fileid_llm::error::{LlmError, Result};
use fileid_llm::gguf::Gguf;
use fileid_llm::kernel::Isa;
use fileid_llm::model::{Model, ModelOptions};
use fileid_llm::tokenizer::Tokenizer;

pub struct Session {
    pub model: Model,
    pub tokenizer: Tokenizer,
    pub stop_tokens: Vec<u32>,
    pub load_seconds: f64,
}

impl Session {
    pub fn open(args: &Args) -> Result<Self> {
        let started = Instant::now();
        let path = Path::new(args.required("model")?);
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let gguf = Gguf::read(BufReader::new(file), len)?;
        let isa = match args.optional("isa") {
            None => None,
            Some("scalar") => Some(Isa::Scalar),
            #[cfg(target_arch = "aarch64")]
            Some("neon") => Some(Isa::Neon),
            #[cfg(target_arch = "x86_64")]
            Some("avx2") => Some(Isa::Avx2),
            #[cfg(target_arch = "x86_64")]
            Some("avxvnni") => Some(Isa::AvxVnni),
            #[cfg(target_arch = "x86_64")]
            Some("avx512vnni") => Some(Isa::Avx512Vnni),
            Some(other) => return Err(LlmError::Unsupported(format!("--isa {other}"))),
        };
        let options = ModelOptions {
            threads: args.number("threads", 4)?,
            max_ctx: args.number("ctx", 2048)?,
            isa,
        };
        let mut source = BufReader::with_capacity(1 << 20, File::open(path)?);
        let mut model = if args.flag("metal") {
            load_metal(&gguf, &mut source, options)?
        } else if args.flag("vulkan") {
            Model::load_vulkan(
                &gguf,
                &mut source,
                options,
                std::env::var_os("FILEID_VULKAN_SOFTWARE").is_some(),
            )?
        } else {
            Model::load(&gguf, &mut source, options)?
        };
        model.set_llama_attention(
            !args.flag("fast-attention")
                && (args.flag("llama-attention") || fileid_llm::vlm::llama_arithmetic_is_native()),
        );
        let tokenizer = Tokenizer::from_gguf(&gguf)?;
        let stop_tokens = ["<|im_end|>", "<|endoftext|>", "<end_of_turn>", "<eos>"]
            .iter()
            .filter_map(|t| tokenizer.token_id(t))
            .collect();
        Ok(Self {
            model,
            tokenizer,
            stop_tokens,
            load_seconds: started.elapsed().as_secs_f64(),
        })
    }
}

#[cfg(all(feature = "metal", target_os = "macos"))]
fn load_metal(gguf: &Gguf, source: &mut BufReader<File>, options: ModelOptions) -> Result<Model> {
    Model::load_metal(gguf, source, options)
}

#[cfg(not(all(feature = "metal", target_os = "macos")))]
fn load_metal(_: &Gguf, _: &mut BufReader<File>, _: ModelOptions) -> Result<Model> {
    Err(LlmError::Unsupported(
        "--metal needs a macOS build with --features metal".into(),
    ))
}

/// One-minute load average, or `NaN` when the platform will not say.
pub fn load_average() -> f64 {
    std::process::Command::new("sysctl")
        .args(["-n", "vm.loadavg"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.split_whitespace().find_map(|w| w.parse::<f64>().ok()))
        .unwrap_or(f64::NAN)
}

#[cfg(not(windows))]
#[repr(C)]
struct Timeval {
    seconds: i64,
    micros: i32,
}

#[cfg(not(windows))]
#[repr(C)]
struct Rusage {
    user: Timeval,
    system: Timeval,
    rest: [i64; 14],
}

#[cfg(not(windows))]
unsafe extern "C" {
    fn getrusage(who: i32, usage: *mut Rusage) -> i32;
}

/// User plus system CPU seconds this process has used on every thread, or `NaN` when unknown.
/// Unlike wall time it does not grow when other processes crowd the cores.
#[cfg(windows)]
pub fn cpu_seconds() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn GetProcessTimes(
            process: *mut core::ffi::c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let (mut creation, mut exit, mut kernel, mut user) = (
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
        FileTime::default(),
    );
    // SAFETY: the pseudo-handle from GetCurrentProcess needs no closing, and each FILETIME outlives the call.
    if unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return f64::NAN;
    }
    let seconds = |t: &FileTime| ((u64::from(t.high) << 32) | u64::from(t.low)) as f64 * 1e-7;
    seconds(&kernel) + seconds(&user)
}

/// User plus system CPU seconds this process has used on every thread, or `NaN` when unknown.
/// Unlike wall time it does not grow when other processes crowd the cores.
#[cfg(not(windows))]
pub fn cpu_seconds() -> f64 {
    let mut usage = Rusage {
        user: Timeval {
            seconds: 0,
            micros: 0,
        },
        system: Timeval {
            seconds: 0,
            micros: 0,
        },
        rest: [0; 14],
    };
    // SAFETY: `usage` matches the C `struct rusage` layout on 64-bit Unix and lives for the call;
    // 0 is RUSAGE_SELF.
    if unsafe { getrusage(0, &mut usage) } != 0 {
        return f64::NAN;
    }
    let seconds = |t: &Timeval| t.seconds as f64 + f64::from(t.micros) * 1e-6;
    seconds(&usage.user) + seconds(&usage.system)
}
