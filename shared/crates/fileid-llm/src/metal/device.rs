// SPDX-License-Identifier: Apache-2.0
//! Device, buffers, pipelines and command recording over the Objective-C runtime.

use std::ffi::{CString, c_void};

use super::ffi::{
    AutoreleasePool, Id, MTLCreateSystemDefaultDevice, MtlSize, class, error_text, msg, ns_string,
    release, string_of,
};
use crate::error::{LlmError, Result};

const STORAGE_SHARED: usize = 0;
const HAZARD_UNTRACKED: usize = 0x100;
const COMMAND_BUFFER_COMPLETED: isize = 4;
const GPU_FAMILY_APPLE7: isize = 1007;
const DISPATCH_CONCURRENT: usize = 1;
const BARRIER_SCOPE_BUFFERS: usize = 1;

fn unsupported(what: impl Into<String>) -> LlmError {
    LlmError::Unsupported(format!("metal: {}", what.into()))
}

pub struct Device {
    device: Id,
    queue: Id,
    name: String,
}

// SAFETY: MTLDevice and MTLCommandQueue are documented as thread-safe; the wrapper hands out no
// interior references that outlive a call.
unsafe impl Send for Device {}
// SAFETY: as above.
unsafe impl Sync for Device {}

impl Device {
    /// The system's default GPU. Needs an Apple GPU (M1/A14 family or later) for simdgroup
    /// matrices and 32-wide simdgroups.
    pub fn new() -> Result<Self> {
        let _pool = AutoreleasePool::new();
        // SAFETY: plain C entry point; returns a +1 reference or nil.
        let device = unsafe { MTLCreateSystemDefaultDevice() };
        if device.is_null() {
            return Err(unsupported("no Metal device"));
        }
        // SAFETY: `supportsFamily:` takes an NSInteger and returns BOOL.
        let apple7 = unsafe { msg!((isize) -> bool, device, "supportsFamily:", GPU_FAMILY_APPLE7) };
        if !apple7 {
            release(device);
            return Err(unsupported("the GPU is older than the Apple7 family"));
        }
        // SAFETY: `newCommandQueue` returns a +1 queue or nil; `name` an autoreleased NSString.
        let (queue, name) = unsafe {
            (
                msg!(() -> Id, device, "newCommandQueue"),
                string_of(msg!(() -> Id, device, "name")),
            )
        };
        if queue.is_null() {
            release(device);
            return Err(unsupported("no command queue"));
        }
        Ok(Self {
            device,
            queue,
            name,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Zero-filled shared-storage memory, visible to the CPU and the GPU at the same address.
    pub fn buffer(&self, len: usize) -> Result<Buffer> {
        let len = len.max(16);
        // SAFETY: `newBufferWithLength:options:` returns a +1 buffer or nil.
        let id = unsafe {
            msg!((usize, usize) -> Id, self.device, "newBufferWithLength:options:",
                len, STORAGE_SHARED | HAZARD_UNTRACKED)
        };
        if id.is_null() {
            return Err(unsupported(format!("could not allocate {len} bytes")));
        }
        // SAFETY: shared storage has a CPU address for the buffer's lifetime.
        let contents = unsafe { msg!(() -> *mut u8, id, "contents") };
        let buffer = Buffer { id, len, contents };
        // SAFETY: freshly allocated, `len` bytes, nothing else references it yet.
        unsafe { std::ptr::write_bytes(buffer.contents, 0, len) };
        Ok(buffer)
    }

    #[cfg(test)]
    pub fn buffer_with(&self, data: &[u8]) -> Result<Buffer> {
        let buffer = self.buffer(data.len())?;
        buffer.write(0, data);
        Ok(buffer)
    }

    /// Compiles Metal Shading Language source with fast math off, so the compiler cannot
    /// reassociate sums and every kernel instance adds in the order written.
    pub fn library(&self, source: &str) -> Result<Library> {
        let _pool = AutoreleasePool::new();
        let source = CString::new(source).map_err(|_| unsupported("NUL in shader source"))?;
        // SAFETY: standard alloc/init of MTLCompileOptions, then property setters; the source
        // string is autoreleased into the pool above. The library comes back +1 or nil.
        unsafe {
            let options = msg!(() -> Id, class(c"MTLCompileOptions"), "alloc");
            let options = msg!(() -> Id, options, "init");
            msg!((bool) -> (), options, "setFastMathEnabled:", false);
            let mut error: Id = std::ptr::null_mut();
            let library = msg!((Id, Id, *mut Id) -> Id, self.device,
                "newLibraryWithSource:options:error:", ns_string(&source), options, &mut error);
            release(options);
            if library.is_null() {
                return Err(unsupported(format!(
                    "shader compile failed: {}",
                    error_text(error)
                )));
            }
            Ok(Library(library))
        }
    }

    pub fn pipeline(&self, library: &Library, function: &str) -> Result<Pipeline> {
        let _pool = AutoreleasePool::new();
        let name = CString::new(function).map_err(|_| unsupported("NUL in function name"))?;
        // SAFETY: the function and pipeline come back +1 or nil; the function is released once
        // the pipeline holds it.
        unsafe {
            let func = msg!((Id) -> Id, library.0, "newFunctionWithName:", ns_string(&name));
            if func.is_null() {
                return Err(unsupported(format!("no kernel {function}")));
            }
            let mut error: Id = std::ptr::null_mut();
            let state = msg!((Id, *mut Id) -> Id, self.device,
                "newComputePipelineStateWithFunction:error:", func, &mut error);
            release(func);
            if state.is_null() {
                return Err(unsupported(format!(
                    "pipeline {function}: {}",
                    error_text(error)
                )));
            }
            let max_threads = msg!(() -> usize, state, "maxTotalThreadsPerThreadgroup");
            Ok(Pipeline {
                id: state,
                max_threads,
                name: function.to_string(),
            })
        }
    }

    /// Starts one command buffer with one compute encoder. `concurrent` lets dispatches overlap
    /// unless separated by `barrier`.
    pub fn commands(&self, concurrent: bool) -> Commands<'_> {
        let pool = AutoreleasePool::new();
        // SAFETY: both objects are autoreleased into `pool`, which lives as long as `Commands`.
        let (buffer, encoder) = unsafe {
            let buffer = msg!(() -> Id, self.queue, "commandBufferWithUnretainedReferences");
            let encoder = if concurrent {
                msg!((usize) -> Id, buffer, "computeCommandEncoderWithDispatchType:",
                    DISPATCH_CONCURRENT)
            } else {
                msg!(() -> Id, buffer, "computeCommandEncoder")
            };
            (buffer, encoder)
        };
        Commands {
            buffer,
            encoder,
            concurrent,
            _pool: pool,
            _device: std::marker::PhantomData,
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        release(self.queue);
        release(self.device);
    }
}

pub struct Library(Id);

impl Drop for Library {
    fn drop(&mut self) {
        release(self.0);
    }
}

pub struct Buffer {
    id: Id,
    len: usize,
    contents: *mut u8,
}

// SAFETY: MTLBuffer is thread-safe to bind; CPU access goes through `&self`/`&mut self` methods
// that callers only use while no command buffer reading or writing it is in flight.
unsafe impl Send for Buffer {}
// SAFETY: as above.
unsafe impl Sync for Buffer {}

impl Buffer {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn write(&self, offset: usize, data: &[u8]) {
        assert!(
            offset
                .checked_add(data.len())
                .is_some_and(|end| end <= self.len),
            "write past the end of a Metal buffer"
        );
        // SAFETY: bounds checked; shared storage; no command buffer is in flight (the backend
        // waits for every one it commits).
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), self.contents.add(offset), data.len())
        }
    }

    pub fn write_f32(&self, offset: usize, values: &[f32]) {
        // SAFETY: f32 has no padding; the byte view covers exactly the slice.
        let bytes = unsafe {
            std::slice::from_raw_parts(values.as_ptr().cast::<u8>(), std::mem::size_of_val(values))
        };
        self.write(offset, bytes);
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `len` bytes of shared storage live as long as `self`; no GPU write is in flight
        // while the CPU holds this borrow.
        unsafe { std::slice::from_raw_parts(self.contents, self.len) }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as `bytes`, with exclusive access through `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(self.contents, self.len) }
    }

    /// `count` floats starting at byte `offset`.
    pub fn f32s(&self, offset: usize, count: usize) -> &[f32] {
        assert!(
            offset.is_multiple_of(4)
                && count
                    .checked_mul(4)
                    .and_then(|n| n.checked_add(offset))
                    .is_some_and(|end| end <= self.len),
            "read past the end of a Metal buffer"
        );
        // SAFETY: bounds and alignment checked (Metal buffers are page aligned).
        unsafe { std::slice::from_raw_parts(self.contents.add(offset).cast::<f32>(), count) }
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
    pub name: String,
}

// SAFETY: MTLComputePipelineState is immutable and thread-safe.
unsafe impl Send for Pipeline {}
// SAFETY: as above.
unsafe impl Sync for Pipeline {}

impl Drop for Pipeline {
    fn drop(&mut self) {
        release(self.id);
    }
}

/// GPU start-to-end time of a finished command buffer, in seconds.
#[derive(Debug, Clone, Copy)]
pub struct GpuTime(pub f64);

pub struct Commands<'a> {
    buffer: Id,
    encoder: Id,
    concurrent: bool,
    _pool: AutoreleasePool,
    _device: std::marker::PhantomData<&'a Device>,
}

impl Commands<'_> {
    /// Binds `buffers` at indices 0.., `args` as constant bytes at the next index, and launches
    /// `groups` threadgroups of `threads` threads.
    pub fn dispatch(
        &mut self,
        pipeline: &Pipeline,
        buffers: &[(&Buffer, usize)],
        args: &[u32],
        groups: [usize; 3],
        threads: [usize; 3],
    ) {
        let per_group = threads[0] * threads[1] * threads[2];
        assert!(
            per_group > 0 && per_group <= pipeline.max_threads,
            "{}: {per_group} threads per group, at most {}",
            pipeline.name,
            pipeline.max_threads
        );
        if groups.contains(&0) {
            return;
        }
        // SAFETY: live encoder; buffers and the pipeline outlive the command buffer because the
        // caller waits for it before dropping them; `args` is copied by `setBytes`.
        unsafe {
            msg!((Id) -> (), self.encoder, "setComputePipelineState:", pipeline.id);
            for (index, (buffer, offset)) in buffers.iter().enumerate() {
                debug_assert!(*offset <= buffer.len);
                msg!((Id, usize, usize) -> (), self.encoder, "setBuffer:offset:atIndex:",
                    buffer.id, *offset, index);
            }
            if !args.is_empty() {
                msg!((*const c_void, usize, usize) -> (), self.encoder, "setBytes:length:atIndex:",
                    args.as_ptr().cast(), std::mem::size_of_val(args), buffers.len());
            }
            let size = |v: [usize; 3]| MtlSize {
                width: v[0],
                height: v[1],
                depth: v[2],
            };
            msg!((MtlSize, MtlSize) -> (), self.encoder,
                "dispatchThreadgroups:threadsPerThreadgroup:", size(groups), size(threads));
        }
    }

    /// Makes every earlier dispatch's buffer writes visible to the later ones. Serial encoders
    /// already run dispatches in order.
    pub fn barrier(&mut self) {
        if self.concurrent {
            // SAFETY: live encoder; MTLBarrierScopeBuffers.
            unsafe {
                msg!((usize) -> (), self.encoder, "memoryBarrierWithScope:", BARRIER_SCOPE_BUFFERS)
            };
        }
    }

    /// Commits, waits, and reports the GPU time or the command buffer's error.
    pub fn finish(self) -> Result<GpuTime> {
        // SAFETY: live encoder and buffer, retained by the pool until `self` drops.
        unsafe {
            msg!(() -> (), self.encoder, "endEncoding");
            msg!(() -> (), self.buffer, "commit");
            msg!(() -> (), self.buffer, "waitUntilCompleted");
            let status = msg!(() -> isize, self.buffer, "status");
            if status != COMMAND_BUFFER_COMPLETED {
                let error = msg!(() -> Id, self.buffer, "error");
                return Err(unsupported(format!(
                    "command buffer failed: {}",
                    error_text(error)
                )));
            }
            let start = msg!(() -> f64, self.buffer, "GPUStartTime");
            let end = msg!(() -> f64, self.buffer, "GPUEndTime");
            Ok(GpuTime(end - start))
        }
    }
}
