// SPDX-License-Identifier: Apache-2.0
//! Minimal Metal compute bindings through the Objective-C runtime (no crates).
//! Metal and Foundation are OS frameworks. Objects from `new*` are owned and released on drop.
//! Everything is `unsafe` at the FFI edge; the public surface checks lengths and nil returns.

use std::ffi::{CStr, CString, c_char, c_void};

type Id = *mut c_void;
type Sel = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {
    fn MTLCreateSystemDefaultDevice() -> Id;
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[repr(C)]
#[derive(Clone, Copy)]
struct MtlSize {
    width: usize,
    height: usize,
    depth: usize,
}

fn sel(name: &str) -> Sel {
    let c = CString::new(name).expect("selector has no NUL");
    // SAFETY: valid NUL-terminated string.
    unsafe { sel_registerName(c.as_ptr()) }
}

/// Sends a message with a typed signature. SAFETY: the caller must give the real Objective-C
/// signature of the selector (argument and return types) and a valid receiver.
macro_rules! msg {
    (($($at:ty),*) -> $r:ty, $obj:expr, $name:expr $(, $a:expr)*) => {{
        let f: unsafe extern "C" fn(Id, Sel $(, $at)*) -> $r =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        unsafe { f($obj, sel($name) $(, $a)*) }
    }};
}

fn ns_string(s: &str) -> Id {
    let c = CString::new(s).expect("no NUL in source");
    let cls = unsafe { objc_getClass(c"NSString".as_ptr()) };
    msg!((*const c_char) -> Id, cls, "stringWithUTF8String:", c.as_ptr())
}

fn error_text(err: Id) -> String {
    if err.is_null() {
        return "unknown error".into();
    }
    let desc = msg!(() -> Id, err, "localizedDescription");
    let utf8 = msg!(() -> *const c_char, desc, "UTF8String");
    if utf8.is_null() {
        return "unknown error".into();
    }
    // SAFETY: UTF8String returns a NUL-terminated string valid while the pool lives.
    unsafe { CStr::from_ptr(utf8) }
        .to_string_lossy()
        .into_owned()
}

fn release(obj: Id) {
    if !obj.is_null() {
        msg!(() -> (), obj, "release");
    }
}

pub struct Buffer {
    id: Id,
    len: usize,
}

impl Buffer {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Shared-storage memory; CPU and GPU see the same bytes.
    pub fn contents(&self) -> *mut u8 {
        msg!(() -> *mut u8, self.id, "contents")
    }

    pub fn write_bytes(&self, offset: usize, data: &[u8]) {
        assert!(
            offset
                .checked_add(data.len())
                .is_some_and(|end| end <= self.len),
            "write past the buffer"
        );
        // SAFETY: bounds checked above; storage mode shared.
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), self.contents().add(offset), data.len())
        }
    }

    pub fn read_f32(&self, count: usize) -> Vec<f32> {
        assert!(
            count.checked_mul(4).is_some_and(|n| n <= self.len),
            "read past the buffer"
        );
        let mut out = vec![0f32; count];
        // SAFETY: bounds checked above; kernels have finished (callers wait on completion).
        unsafe {
            std::ptr::copy_nonoverlapping(self.contents(), out.as_mut_ptr().cast::<u8>(), count * 4)
        }
        out
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        release(self.id);
    }
}

pub struct Pipeline {
    id: Id,
    pub max_threads: usize,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        release(self.id);
    }
}

pub struct Device {
    dev: Id,
    queue: Id,
}

/// One kernel launch: buffers bound at indices 0.., then `args` as constant bytes at index `args_slot`.
pub struct Dispatch<'a> {
    pub pipeline: &'a Pipeline,
    pub buffers: Vec<(usize, &'a Buffer)>,
    pub args: [u32; 2],
    pub args_slot: usize,
    pub groups: usize,
    pub threads_per_group: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub wall_s: f64,
    pub gpu_s: f64,
}

impl Device {
    pub fn new() -> Result<Self, String> {
        let dev = unsafe { MTLCreateSystemDefaultDevice() };
        if dev.is_null() {
            return Err("no Metal device".into());
        }
        let queue = msg!(() -> Id, dev, "newCommandQueue");
        if queue.is_null() {
            return Err("no command queue".into());
        }
        Ok(Self { dev, queue })
    }

    pub fn name(&self) -> String {
        let n = msg!(() -> Id, self.dev, "name");
        if n.is_null() {
            return "unnamed device".into();
        }
        let utf8 = msg!(() -> *const c_char, n, "UTF8String");
        if utf8.is_null() {
            return "unnamed device".into();
        }
        // SAFETY: NUL-terminated string owned by the autoreleased NSString.
        unsafe { CStr::from_ptr(utf8) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn pipeline(&self, source: &str, function: &str) -> Result<Pipeline, String> {
        let pool = unsafe { objc_autoreleasePoolPush() };
        let result = (|| {
            let mut err: Id = std::ptr::null_mut();
            let lib = msg!((Id, Id, *mut Id) -> Id, self.dev, "newLibraryWithSource:options:error:",
                ns_string(source), std::ptr::null_mut(), &mut err);
            if lib.is_null() {
                return Err(format!("shader compile failed: {}", error_text(err)));
            }
            let func = msg!((Id) -> Id, lib, "newFunctionWithName:", ns_string(function));
            release(lib);
            if func.is_null() {
                return Err(format!("no function {function}"));
            }
            let pso = msg!((Id, *mut Id) -> Id, self.dev, "newComputePipelineStateWithFunction:error:", func, &mut err);
            release(func);
            if pso.is_null() {
                return Err(format!("pipeline failed: {}", error_text(err)));
            }
            let max_threads = msg!(() -> usize, pso, "maxTotalThreadsPerThreadgroup");
            Ok(Pipeline {
                id: pso,
                max_threads,
            })
        })();
        unsafe { objc_autoreleasePoolPop(pool) };
        result
    }

    pub fn buffer_from(&self, data: &[u8]) -> Result<Buffer, String> {
        let id = msg!((*const c_void, usize, usize) -> Id, self.dev, "newBufferWithBytes:length:options:",
            data.as_ptr().cast(), data.len(), 0usize);
        if id.is_null() {
            return Err(format!("could not allocate {} bytes", data.len()));
        }
        Ok(Buffer {
            id,
            len: data.len(),
        })
    }

    pub fn buffer(&self, len: usize) -> Result<Buffer, String> {
        let id = msg!((usize, usize) -> Id, self.dev, "newBufferWithLength:options:", len, 0usize);
        if id.is_null() {
            return Err(format!("could not allocate {len} bytes"));
        }
        Ok(Buffer { id, len })
    }

    /// Encodes `reps` copies of the whole `sequence` into one command buffer, runs it, and returns
    /// wall time and the GPU's own start-to-end time for the whole command buffer.
    pub fn run(&self, sequence: &[Dispatch], reps: usize) -> Result<Timing, String> {
        for d in sequence {
            if d.threads_per_group == 0 || d.threads_per_group > d.pipeline.max_threads {
                return Err(format!(
                    "threads per group {} outside 1..={}",
                    d.threads_per_group, d.pipeline.max_threads
                ));
            }
        }
        let pool = unsafe { objc_autoreleasePoolPush() };
        let start = std::time::Instant::now();
        let cb = msg!(() -> Id, self.queue, "commandBuffer");
        let enc = msg!(() -> Id, cb, "computeCommandEncoder");
        for _ in 0..reps {
            for d in sequence {
                msg!((Id) -> (), enc, "setComputePipelineState:", d.pipeline.id);
                for (slot, buf) in &d.buffers {
                    msg!((Id, usize, usize) -> (), enc, "setBuffer:offset:atIndex:", buf.id, 0usize, *slot);
                }
                msg!((*const c_void, usize, usize) -> (), enc, "setBytes:length:atIndex:",
                    d.args.as_ptr().cast(), 8usize, d.args_slot);
                let groups = MtlSize {
                    width: d.groups,
                    height: 1,
                    depth: 1,
                };
                let threads = MtlSize {
                    width: d.threads_per_group,
                    height: 1,
                    depth: 1,
                };
                msg!((MtlSize, MtlSize) -> (), enc, "dispatchThreadgroups:threadsPerThreadgroup:", groups, threads);
            }
        }
        msg!(() -> (), enc, "endEncoding");
        msg!(() -> (), cb, "commit");
        msg!(() -> (), cb, "waitUntilCompleted");
        let wall_s = start.elapsed().as_secs_f64();
        let status = msg!(() -> isize, cb, "status");
        let t0 = msg!(() -> f64, cb, "GPUStartTime");
        let t1 = msg!(() -> f64, cb, "GPUEndTime");
        unsafe { objc_autoreleasePoolPop(pool) };
        if status != 4 {
            return Err(format!("command buffer status {status} (4 = completed)"));
        }
        Ok(Timing {
            wall_s,
            gpu_s: t1 - t0,
        })
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        release(self.queue);
        release(self.dev);
    }
}
