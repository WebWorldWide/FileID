// SPDX-License-Identifier: Apache-2.0
//! Instance, device, buffers, pipelines and command recording on top of the raw bindings.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};

use super::ffi::*;
use super::loader::{Library, open_system_loader};
use crate::error::{LlmError, Result};

/// Storage-buffer bindings every pipeline layout declares.
pub const BINDINGS: usize = 8;
/// Bytes of push constants every pipeline layout declares.
pub const PUSH_BYTES: usize = 64;
const POOL_SETS: u32 = 4096;
const STAGING_BYTES: usize = 32 << 20;

fn fail(what: &str, code: VkResult) -> LlmError {
    LlmError::Unsupported(format!("vulkan: {what} failed with {code}"))
}

fn check(what: &str, code: VkResult) -> Result<()> {
    if code == VK_SUCCESS {
        Ok(())
    } else {
        Err(fail(what, code))
    }
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub name: String,
    pub device_type: u32,
    pub vendor_id: u32,
    pub max_storage_buffer_range: u64,
    pub max_compute_invocations: u32,
    pub max_shared_memory: u32,
    pub unified_memory: bool,
}

impl DeviceInfo {
    pub fn is_cpu(&self) -> bool {
        self.device_type == DEVICE_TYPE_CPU
    }
}

/// A Vulkan instance and one compute device with its queue.
pub struct Context {
    fns: Functions,
    instance: Dispatchable,
    device: Dispatchable,
    queue: Dispatchable,
    queue_family: u32,
    memory: PhysicalDeviceMemoryProperties,
    info: DeviceInfo,
    set_layout: Handle,
    pipeline_layout: Handle,
    pool: Handle,
    command_pool: Handle,
    submit: Mutex<Submit>,
    staging: Mutex<Option<Buffer>>,
    _library: Library,
}

struct Submit {
    command_buffer: Dispatchable,
    fence: Handle,
}

// SAFETY: Vulkan handles are plain identifiers; every use that needs external synchronisation
// (queue submission, the command buffer, descriptor allocation) goes through a mutex or `&mut`.
unsafe impl Send for Context {}
// SAFETY: see above.
unsafe impl Sync for Context {}

impl Context {
    /// Opens the system loader (or `FILEID_VULKAN_LIB`) and picks the best compute device, a
    /// discrete GPU first. `want_cpu` allows a software device such as lavapipe.
    pub fn open(allow_cpu: bool) -> Result<Arc<Self>> {
        // Some loaders (MoltenVK) do not survive two instances being created at the same moment.
        static OPENING: Mutex<()> = Mutex::new(());
        let _opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        let library = open_system_loader()?;
        let get = library.get_instance_proc_addr()?;
        let create_instance = library.create_instance_fn(get)?;

        let app = ApplicationInfo {
            sType: STYPE_APPLICATION_INFO,
            pNext: null(),
            pApplicationName: c"fileid-llm".as_ptr(),
            applicationVersion: 1,
            pEngineName: c"fileid-llm".as_ptr(),
            engineVersion: 1,
            apiVersion: API_VERSION_1_0,
        };
        let portability = c"VK_KHR_portability_enumeration".as_ptr();
        let make = |flags: u32, extensions: &[*const c_char]| {
            let info = InstanceCreateInfo {
                sType: STYPE_INSTANCE_CREATE_INFO,
                pNext: null(),
                flags,
                pApplicationInfo: &app,
                enabledLayerCount: 0,
                ppEnabledLayerNames: null(),
                enabledExtensionCount: extensions.len() as u32,
                ppEnabledExtensionNames: extensions.as_ptr(),
            };
            let mut instance: Dispatchable = null_mut();
            // SAFETY: `info` and everything it points to outlive the call.
            let code = unsafe { create_instance(&info, null(), &mut instance) };
            (code, instance)
        };
        let (mut code, mut instance) = make(0, &[]);
        if code != VK_SUCCESS {
            (code, instance) = make(INSTANCE_PORTABILITY_ENUMERATE, &[portability]);
        }
        check("vkCreateInstance", code)?;
        // SAFETY: `get` and `instance` are valid.
        let fns = match unsafe { Functions::load(get, instance) } {
            Ok(fns) => fns,
            Err(message) => return Err(LlmError::Unsupported(format!("vulkan: {message}"))),
        };
        match Self::finish(fns, instance, library, allow_cpu) {
            Ok(context) => Ok(Arc::new(context)),
            Err(e) => Err(e),
        }
    }

    fn finish(
        fns: Functions,
        instance: Dispatchable,
        library: Library,
        allow_cpu: bool,
    ) -> Result<Self> {
        let destroy_instance = fns.destroy_instance;
        let cleanup = |e: LlmError| {
            // SAFETY: the instance was created above and nothing else uses it yet.
            unsafe { destroy_instance(instance, null()) };
            e
        };
        let mut count = 0u32;
        // SAFETY: `count` is a valid out pointer.
        check("vkEnumeratePhysicalDevices", unsafe {
            (fns.enumerate_physical_devices)(instance, &mut count, null_mut())
        })
        .map_err(cleanup)?;
        let mut devices = vec![null_mut(); count as usize];
        // SAFETY: `devices` has room for `count` handles.
        let code =
            unsafe { (fns.enumerate_physical_devices)(instance, &mut count, devices.as_mut_ptr()) };
        if code != VK_SUCCESS && code != VK_INCOMPLETE {
            return Err(cleanup(fail("vkEnumeratePhysicalDevices", code)));
        }
        devices.truncate(count as usize);

        let mut best: Option<(u32, Dispatchable, u32, PhysicalDeviceProperties)> = None;
        for &physical in &devices {
            let mut props = PhysicalDeviceProperties { raw: [0; 1024] };
            // SAFETY: the buffer is larger than VkPhysicalDeviceProperties.
            unsafe { (fns.get_physical_device_properties)(physical, &mut props) };
            if props.device_type() == DEVICE_TYPE_CPU && !allow_cpu {
                continue;
            }
            let Some(family) = compute_family(&fns, physical) else {
                continue;
            };
            if props.max_per_stage_storage_buffers() < BINDINGS as u32
                || props.max_push_constants_size() < PUSH_BYTES as u32
            {
                continue;
            }
            let rank = match props.device_type() {
                DEVICE_TYPE_DISCRETE => 4,
                DEVICE_TYPE_INTEGRATED => 3,
                DEVICE_TYPE_VIRTUAL => 2,
                _ => 1,
            };
            if best.as_ref().is_none_or(|b| rank > b.0) {
                best = Some((rank, physical, family, props));
            }
        }
        let Some((_, physical, family, props)) = best else {
            return Err(cleanup(LlmError::Unsupported(
                "vulkan: no usable compute device".into(),
            )));
        };

        let mut extension_count = 0u32;
        // SAFETY: valid out pointer, no layer name.
        unsafe {
            (fns.enumerate_device_extension_properties)(
                physical,
                null(),
                &mut extension_count,
                null_mut(),
            )
        };
        let mut extensions = Vec::with_capacity(extension_count as usize);
        extensions.resize_with(extension_count as usize, || ExtensionProperties {
            extensionName: [0; 256],
            specVersion: 0,
        });
        // SAFETY: `extensions` has room for `extension_count` entries.
        unsafe {
            (fns.enumerate_device_extension_properties)(
                physical,
                null(),
                &mut extension_count,
                extensions.as_mut_ptr(),
            )
        };
        let subset = c"VK_KHR_portability_subset";
        let needs_subset = extensions.iter().take(extension_count as usize).any(|e| {
            // SAFETY: the driver NUL-terminates extension names.
            unsafe { CStr::from_ptr(e.extensionName.as_ptr()) == subset }
        });
        let enabled: Vec<*const c_char> = if needs_subset {
            vec![subset.as_ptr()]
        } else {
            Vec::new()
        };

        let priority = 1.0f32;
        let queue_info = DeviceQueueCreateInfo {
            sType: STYPE_DEVICE_QUEUE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            queueFamilyIndex: family,
            queueCount: 1,
            pQueuePriorities: &priority,
        };
        let device_info = DeviceCreateInfo {
            sType: STYPE_DEVICE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            queueCreateInfoCount: 1,
            pQueueCreateInfos: &queue_info,
            enabledLayerCount: 0,
            ppEnabledLayerNames: null(),
            enabledExtensionCount: enabled.len() as u32,
            ppEnabledExtensionNames: enabled.as_ptr(),
            pEnabledFeatures: null(),
        };
        let mut device: Dispatchable = null_mut();
        // SAFETY: all pointers in `device_info` outlive the call.
        check("vkCreateDevice", unsafe {
            (fns.create_device)(physical, &device_info, null(), &mut device)
        })
        .map_err(cleanup)?;
        let mut queue: Dispatchable = null_mut();
        // SAFETY: the queue family and index were requested above.
        unsafe { (fns.get_device_queue)(device, family, 0, &mut queue) };

        // SAFETY: an all-zero memory-properties struct is valid.
        let mut memory: PhysicalDeviceMemoryProperties = unsafe { std::mem::zeroed() };
        // SAFETY: valid out pointer.
        unsafe { (fns.get_physical_device_memory_properties)(physical, &mut memory) };
        let unified_memory = memory.memoryTypes[..memory.memoryTypeCount as usize]
            .iter()
            .any(|t| {
                let both = MEMORY_DEVICE_LOCAL | MEMORY_HOST_VISIBLE;
                t.propertyFlags & both == both
            })
            && props.device_type() != DEVICE_TYPE_DISCRETE;
        let info = DeviceInfo {
            name: props.name(),
            device_type: props.device_type(),
            vendor_id: props.vendor_id(),
            max_storage_buffer_range: u64::from(props.max_storage_buffer_range()),
            max_compute_invocations: props.max_compute_invocations(),
            max_shared_memory: props.max_compute_shared_memory(),
            unified_memory,
        };

        let mut context = Self {
            fns,
            instance,
            device,
            queue,
            queue_family: family,
            memory,
            info,
            set_layout: 0,
            pipeline_layout: 0,
            pool: 0,
            command_pool: 0,
            submit: Mutex::new(Submit {
                command_buffer: null_mut(),
                fence: 0,
            }),
            staging: Mutex::new(None),
            _library: library,
        };
        context.create_fixed_objects()?;
        Ok(context)
    }

    fn create_fixed_objects(&mut self) -> Result<()> {
        let f = &self.fns;
        let bindings: Vec<DescriptorSetLayoutBinding> = (0..BINDINGS as u32)
            .map(|binding| DescriptorSetLayoutBinding {
                binding,
                descriptorType: DESCRIPTOR_TYPE_STORAGE_BUFFER,
                descriptorCount: 1,
                stageFlags: SHADER_STAGE_COMPUTE,
                pImmutableSamplers: null(),
            })
            .collect();
        let layout_info = DescriptorSetLayoutCreateInfo {
            sType: STYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
            pNext: null(),
            flags: 0,
            bindingCount: BINDINGS as u32,
            pBindings: bindings.as_ptr(),
        };
        // SAFETY (all creation calls below): the info structs and their arrays outlive the call
        // and the out pointers are valid.
        check("vkCreateDescriptorSetLayout", unsafe {
            (f.create_descriptor_set_layout)(
                self.device,
                &layout_info,
                null(),
                &mut self.set_layout,
            )
        })?;
        let range = PushConstantRange {
            stageFlags: SHADER_STAGE_COMPUTE,
            offset: 0,
            size: PUSH_BYTES as u32,
        };
        let pipeline_info = PipelineLayoutCreateInfo {
            sType: STYPE_PIPELINE_LAYOUT_CREATE_INFO,
            pNext: null(),
            flags: 0,
            setLayoutCount: 1,
            pSetLayouts: &self.set_layout,
            pushConstantRangeCount: 1,
            pPushConstantRanges: &range,
        };
        check("vkCreatePipelineLayout", unsafe {
            (f.create_pipeline_layout)(
                self.device,
                &pipeline_info,
                null(),
                &mut self.pipeline_layout,
            )
        })?;
        let size = DescriptorPoolSize {
            descriptorType: DESCRIPTOR_TYPE_STORAGE_BUFFER,
            descriptorCount: POOL_SETS * BINDINGS as u32,
        };
        let pool_info = DescriptorPoolCreateInfo {
            sType: STYPE_DESCRIPTOR_POOL_CREATE_INFO,
            pNext: null(),
            flags: 0,
            maxSets: POOL_SETS,
            poolSizeCount: 1,
            pPoolSizes: &size,
        };
        check("vkCreateDescriptorPool", unsafe {
            (f.create_descriptor_pool)(self.device, &pool_info, null(), &mut self.pool)
        })?;
        let command_pool_info = CommandPoolCreateInfo {
            sType: STYPE_COMMAND_POOL_CREATE_INFO,
            pNext: null(),
            flags: COMMAND_POOL_RESET_BUFFER,
            queueFamilyIndex: self.queue_family,
        };
        check("vkCreateCommandPool", unsafe {
            (f.create_command_pool)(
                self.device,
                &command_pool_info,
                null(),
                &mut self.command_pool,
            )
        })?;
        let allocate = CommandBufferAllocateInfo {
            sType: STYPE_COMMAND_BUFFER_ALLOCATE_INFO,
            pNext: null(),
            commandPool: self.command_pool,
            level: 0,
            commandBufferCount: 1,
        };
        let mut command_buffer: Dispatchable = null_mut();
        check("vkAllocateCommandBuffers", unsafe {
            (f.allocate_command_buffers)(self.device, &allocate, &mut command_buffer)
        })?;
        let fence_info = FenceCreateInfo {
            sType: STYPE_FENCE_CREATE_INFO,
            pNext: null(),
            flags: 0,
        };
        let mut fence = 0;
        check("vkCreateFence", unsafe {
            (f.create_fence)(self.device, &fence_info, null(), &mut fence)
        })?;
        *self.submit.get_mut().expect("unpoisoned") = Submit {
            command_buffer,
            fence,
        };
        Ok(())
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn memory_type(&self, bits: u32, wanted: u32, avoid: u32) -> Option<u32> {
        let types = &self.memory.memoryTypes[..self.memory.memoryTypeCount as usize];
        let pick = |strict: bool| {
            types.iter().enumerate().find_map(|(i, t)| {
                let allowed = bits & (1 << i) != 0;
                let flags = t.propertyFlags;
                (allowed && flags & wanted == wanted && (!strict || flags & avoid == 0))
                    .then_some(i as u32)
            })
        };
        pick(true).or_else(|| pick(false))
    }

    /// Records one command buffer with `record` and runs it to completion.
    pub fn run(&self, record: impl FnOnce(&mut Recorder<'_>) -> Result<()>) -> Result<()> {
        let submit = self.submit.lock().expect("submission lock");
        let f = &self.fns;
        // SAFETY: the command buffer is idle (the previous run waited on its fence).
        check("vkResetCommandBuffer", unsafe {
            (f.reset_command_buffer)(submit.command_buffer, 0)
        })?;
        let begin = CommandBufferBeginInfo {
            sType: STYPE_COMMAND_BUFFER_BEGIN_INFO,
            pNext: null(),
            flags: COMMAND_BUFFER_ONE_TIME_SUBMIT,
            pInheritanceInfo: null(),
        };
        // SAFETY: `begin` outlives the call.
        check("vkBeginCommandBuffer", unsafe {
            (f.begin_command_buffer)(submit.command_buffer, &begin)
        })?;
        let mut recorder = Recorder {
            context: self,
            command_buffer: submit.command_buffer,
            bound: 0,
        };
        let recorded = record(&mut recorder);
        // SAFETY: the buffer is in the recording state.
        let ended = check("vkEndCommandBuffer", unsafe {
            (f.end_command_buffer)(submit.command_buffer)
        });
        recorded?;
        ended?;
        let stage = PIPELINE_STAGE_COMPUTE;
        let info = SubmitInfo {
            sType: STYPE_SUBMIT_INFO,
            pNext: null(),
            waitSemaphoreCount: 0,
            pWaitSemaphores: null(),
            pWaitDstStageMask: &stage,
            commandBufferCount: 1,
            pCommandBuffers: &submit.command_buffer,
            signalSemaphoreCount: 0,
            pSignalSemaphores: null(),
        };
        // SAFETY: the fence is unsignalled and the submission lock serialises queue use.
        unsafe {
            check(
                "vkResetFences",
                (f.reset_fences)(self.device, 1, &submit.fence),
            )?;
            check(
                "vkQueueSubmit",
                (f.queue_submit)(self.queue, 1, &info, submit.fence),
            )?;
            check(
                "vkWaitForFences",
                (f.wait_for_fences)(self.device, 1, &submit.fence, 1, u64::MAX),
            )
        }
    }

    /// Copies `data` into a device buffer through a reusable staging buffer.
    pub fn upload(self: &Arc<Self>, dst: &Buffer, offset: usize, data: &[u8]) -> Result<()> {
        let mut guard = self.staging.lock().expect("staging lock");
        if guard.is_none() {
            *guard = Some(Buffer::new(self, STAGING_BYTES, Kind::Upload)?);
        }
        let staging = guard.as_ref().expect("staging buffer");
        let mut done = 0;
        while done < data.len() {
            let n = (data.len() - done).min(STAGING_BYTES);
            staging.write(0, &data[done..done + n]);
            self.run(|r| {
                r.copy(staging, 0, dst, offset + done, n);
                Ok(())
            })?;
            done += n;
        }
        Ok(())
    }

    /// Uploads several `(buffer, bytes)` pairs, packing them into the staging buffer so a whole
    /// batch costs one submission rather than one each.
    pub fn upload_all(self: &Arc<Self>, items: &[(&Buffer, &[u8])]) -> Result<()> {
        let (large, small): (Vec<_>, Vec<_>) = items
            .iter()
            .partition(|(_, data)| data.len() > STAGING_BYTES);
        for (dst, data) in large {
            self.upload(dst, 0, data)?;
        }
        let mut guard = self.staging.lock().expect("staging lock");
        if guard.is_none() {
            *guard = Some(Buffer::new(self, STAGING_BYTES, Kind::Upload)?);
        }
        let staging = guard.as_ref().expect("staging buffer");
        let flush = |batch: &[(&Buffer, usize, usize)]| {
            self.run(|r| {
                for (dst, at, len) in batch {
                    r.copy(staging, *at, dst, 0, *len);
                }
                Ok(())
            })
        };
        let mut batch = Vec::new();
        let mut used = 0;
        for (dst, data) in small {
            if used + data.len() > STAGING_BYTES {
                flush(&batch)?;
                batch.clear();
                used = 0;
            }
            staging.write(used, data);
            batch.push((dst, used, data.len()));
            used = (used + data.len()).next_multiple_of(16);
        }
        if batch.is_empty() {
            return Ok(());
        }
        flush(&batch)
    }

    /// Reads `len` bytes of a device buffer back through a staging buffer.
    pub fn download(self: &Arc<Self>, src: &Buffer, offset: usize, out: &mut [u8]) -> Result<()> {
        let mut guard = self.staging.lock().expect("staging lock");
        if guard.is_none() {
            *guard = Some(Buffer::new(self, STAGING_BYTES, Kind::Upload)?);
        }
        let staging = guard.as_ref().expect("staging buffer");
        let mut done = 0;
        while done < out.len() {
            let n = (out.len() - done).min(STAGING_BYTES);
            self.run(|r| {
                r.copy(src, offset + done, staging, 0, n);
                Ok(())
            })?;
            staging.read(0, &mut out[done..done + n]);
            done += n;
        }
        Ok(())
    }
}

fn compute_family(fns: &Functions, physical: Dispatchable) -> Option<u32> {
    let mut count = 0u32;
    // SAFETY: valid out pointer.
    unsafe { (fns.get_physical_device_queue_family_properties)(physical, &mut count, null_mut()) };
    let mut families: Vec<QueueFamilyProperties> = (0..count)
        .map(|_| QueueFamilyProperties {
            queueFlags: 0,
            queueCount: 0,
            timestampValidBits: 0,
            minImageTransferGranularity: [0; 3],
        })
        .collect();
    // SAFETY: `families` has room for `count` entries.
    unsafe {
        (fns.get_physical_device_queue_family_properties)(
            physical,
            &mut count,
            families.as_mut_ptr(),
        )
    };
    families
        .iter()
        .position(|f| f.queueFlags & QUEUE_COMPUTE != 0 && f.queueCount > 0)
        .map(|i| i as u32)
}

impl Drop for Context {
    fn drop(&mut self) {
        *self.staging.get_mut().expect("unpoisoned") = None;
        let f = &self.fns;
        let submit = self.submit.get_mut().expect("unpoisoned");
        // SAFETY: every object below was created by this context and nothing uses it any more;
        // destroying a null handle is allowed.
        unsafe {
            (f.device_wait_idle)(self.device);
            (f.destroy_fence)(self.device, submit.fence, null());
            (f.destroy_command_pool)(self.device, self.command_pool, null());
            (f.destroy_descriptor_pool)(self.device, self.pool, null());
            (f.destroy_pipeline_layout)(self.device, self.pipeline_layout, null());
            (f.destroy_descriptor_set_layout)(self.device, self.set_layout, null());
            (f.destroy_device)(self.device, null());
            (f.destroy_instance)(self.instance, null());
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Device-local, filled by `Context::upload` or by shaders.
    Device,
    /// Host-visible and coherent, written by the CPU and read by copies.
    Upload,
    /// Host-visible and coherent, written by copies and read by the CPU.
    Readback,
}

pub struct Buffer {
    context: Arc<Context>,
    pub(super) handle: Handle,
    memory: Handle,
    size: usize,
    mapped: *mut u8,
}

// SAFETY: the mapped pointer is only used through `write`/`read`, whose callers hold the buffer
// exclusively or only use disjoint ranges; Vulkan handles are plain identifiers.
unsafe impl Send for Buffer {}
// SAFETY: see above.
unsafe impl Sync for Buffer {}

impl Buffer {
    pub fn new(context: &Arc<Context>, size: usize, kind: Kind) -> Result<Self> {
        let size = size.max(16).next_multiple_of(16);
        let f = &context.fns;
        let usage = BUFFER_USAGE_STORAGE | BUFFER_USAGE_TRANSFER_SRC | BUFFER_USAGE_TRANSFER_DST;
        let info = BufferCreateInfo {
            sType: STYPE_BUFFER_CREATE_INFO,
            pNext: null(),
            flags: 0,
            size: size as u64,
            usage,
            sharingMode: 0,
            queueFamilyIndexCount: 0,
            pQueueFamilyIndices: null(),
        };
        let mut handle = 0;
        // SAFETY: valid create info and out pointer.
        check("vkCreateBuffer", unsafe {
            (f.create_buffer)(context.device, &info, null(), &mut handle)
        })?;
        let mut requirements = MemoryRequirements::default();
        // SAFETY: `handle` was just created.
        unsafe { (f.get_buffer_memory_requirements)(context.device, handle, &mut requirements) };
        let host = MEMORY_HOST_VISIBLE | MEMORY_HOST_COHERENT;
        let (wanted, avoid) = match kind {
            Kind::Device => (MEMORY_DEVICE_LOCAL, MEMORY_HOST_VISIBLE),
            Kind::Upload | Kind::Readback => (host, MEMORY_DEVICE_LOCAL),
        };
        let release = |h: Handle| {
            // SAFETY: the buffer has no memory bound yet.
            unsafe { (f.destroy_buffer)(context.device, h, null()) }
        };
        let Some(type_index) = context.memory_type(requirements.memoryTypeBits, wanted, avoid)
        else {
            release(handle);
            return Err(LlmError::Unsupported(
                "vulkan: no suitable memory type".into(),
            ));
        };
        let allocate = MemoryAllocateInfo {
            sType: STYPE_MEMORY_ALLOCATE_INFO,
            pNext: null(),
            allocationSize: requirements.size,
            memoryTypeIndex: type_index,
        };
        let mut memory = 0;
        // SAFETY: valid allocate info and out pointer.
        let code = unsafe { (f.allocate_memory)(context.device, &allocate, null(), &mut memory) };
        if code != VK_SUCCESS {
            release(handle);
            return Err(fail("vkAllocateMemory", code));
        }
        let mut buffer = Self {
            context: Arc::clone(context),
            handle,
            memory,
            size,
            mapped: null_mut(),
        };
        // SAFETY: the memory is unbound and large enough per the requirements.
        check("vkBindBufferMemory", unsafe {
            (f.bind_buffer_memory)(context.device, handle, memory, 0)
        })?;
        if kind != Kind::Device {
            let mut pointer: *mut c_void = null_mut();
            // SAFETY: host-visible memory, mapped once for the buffer's whole life.
            check("vkMapMemory", unsafe {
                (f.map_memory)(context.device, memory, 0, size as u64, 0, &mut pointer)
            })?;
            buffer.mapped = pointer.cast();
        }
        Ok(buffer)
    }

    pub fn len(&self) -> usize {
        self.size
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    pub fn write(&self, offset: usize, data: &[u8]) {
        assert!(!self.mapped.is_null() && offset + data.len() <= self.size);
        // SAFETY: the range is inside the mapping and `data` cannot overlap device memory.
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), self.mapped.add(offset), data.len())
        };
    }

    pub fn read(&self, offset: usize, out: &mut [u8]) {
        assert!(!self.mapped.is_null() && offset + out.len() <= self.size);
        // SAFETY: the range is inside the mapping.
        unsafe {
            std::ptr::copy_nonoverlapping(self.mapped.add(offset), out.as_mut_ptr(), out.len())
        };
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        let f = &self.context.fns;
        // SAFETY: the buffer and memory belong to this context and no submission is in flight.
        unsafe {
            if !self.mapped.is_null() {
                (f.unmap_memory)(self.context.device, self.memory);
            }
            (f.destroy_buffer)(self.context.device, self.handle, null());
            (f.free_memory)(self.context.device, self.memory, null());
        }
    }
}

pub struct Pipeline {
    context: Arc<Context>,
    handle: Handle,
}

impl Pipeline {
    /// `spirv` is a SPIR-V binary; `constants` fill specialisation constants 0, 1, ...
    pub fn new(context: &Arc<Context>, spirv: &[u8], constants: &[u32]) -> Result<Self> {
        if !spirv.len().is_multiple_of(4) || spirv.is_empty() {
            return Err(LlmError::Format(
                "SPIR-V is not a whole number of words".into(),
            ));
        }
        let words: Vec<u32> = spirv
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        let f = &context.fns;
        let module_info = ShaderModuleCreateInfo {
            sType: STYPE_SHADER_MODULE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            codeSize: spirv.len(),
            pCode: words.as_ptr(),
        };
        let mut module = 0;
        // SAFETY: `words` outlives the call.
        check("vkCreateShaderModule", unsafe {
            (f.create_shader_module)(context.device, &module_info, null(), &mut module)
        })?;
        let entries: Vec<SpecializationMapEntry> = (0..constants.len())
            .map(|i| SpecializationMapEntry {
                constantID: i as u32,
                offset: (i * 4) as u32,
                size: 4,
            })
            .collect();
        let specialization = SpecializationInfo {
            mapEntryCount: entries.len() as u32,
            pMapEntries: entries.as_ptr(),
            dataSize: constants.len() * 4,
            pData: constants.as_ptr().cast(),
        };
        let info = ComputePipelineCreateInfo {
            sType: STYPE_COMPUTE_PIPELINE_CREATE_INFO,
            pNext: null(),
            flags: 0,
            stage: PipelineShaderStageCreateInfo {
                sType: STYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                pNext: null(),
                flags: 0,
                stage: SHADER_STAGE_COMPUTE,
                module,
                pName: c"main".as_ptr(),
                pSpecializationInfo: if constants.is_empty() {
                    null()
                } else {
                    &specialization
                },
            },
            layout: context.pipeline_layout,
            basePipelineHandle: 0,
            basePipelineIndex: -1,
        };
        let mut handle = 0;
        // SAFETY: all referenced data outlives the call.
        let code = unsafe {
            (f.create_compute_pipelines)(context.device, 0, 1, &info, null(), &mut handle)
        };
        // SAFETY: the module is no longer needed once the pipeline exists (or failed).
        unsafe { (f.destroy_shader_module)(context.device, module, null()) };
        check("vkCreateComputePipelines", code)?;
        Ok(Self {
            context: Arc::clone(context),
            handle,
        })
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // SAFETY: the pipeline belongs to this context and is idle.
        unsafe {
            (self.context.fns.destroy_pipeline)(self.context.device, self.handle, null());
        }
    }
}

/// A descriptor set binding up to [`BINDINGS`] buffers; sets live as long as the context.
#[derive(Clone, Copy)]
pub struct Bindings(Handle);

/// A descriptor pool of its own, for a user whose sets are rebuilt as a whole: dropping the pool
/// frees every set allocated from it.
pub struct DescriptorPool {
    context: Arc<Context>,
    handle: Handle,
}

impl DescriptorPool {
    pub fn new(context: &Arc<Context>, sets: u32) -> Result<Self> {
        let size = DescriptorPoolSize {
            descriptorType: DESCRIPTOR_TYPE_STORAGE_BUFFER,
            descriptorCount: sets * BINDINGS as u32,
        };
        let info = DescriptorPoolCreateInfo {
            sType: STYPE_DESCRIPTOR_POOL_CREATE_INFO,
            pNext: null(),
            flags: 0,
            maxSets: sets,
            poolSizeCount: 1,
            pPoolSizes: &size,
        };
        let mut handle = 0;
        // SAFETY: `info` and `size` outlive the call and the out pointer is valid.
        check("vkCreateDescriptorPool", unsafe {
            (context.fns.create_descriptor_pool)(context.device, &info, null(), &mut handle)
        })?;
        Ok(Self {
            context: Arc::clone(context),
            handle,
        })
    }

    /// Like [`Context::bindings`], allocated from this pool.
    pub fn bindings(&self, buffers: &[&Buffer]) -> Result<Bindings> {
        self.context.allocate_set(self.handle, buffers)
    }
}

impl Drop for DescriptorPool {
    fn drop(&mut self) {
        // SAFETY: the pool belongs to this context and no submission using its sets is in flight
        // (every run waits for its fence).
        unsafe {
            (self.context.fns.destroy_descriptor_pool)(self.context.device, self.handle, null());
        }
    }
}

impl Context {
    /// Binds `buffers[i]` to slot `i`; unused slots repeat the first buffer.
    pub fn bindings(&self, buffers: &[&Buffer]) -> Result<Bindings> {
        self.allocate_set(self.pool, buffers)
    }

    fn allocate_set(&self, pool: Handle, buffers: &[&Buffer]) -> Result<Bindings> {
        assert!(!buffers.is_empty() && buffers.len() <= BINDINGS);
        let f = &self.fns;
        let allocate = DescriptorSetAllocateInfo {
            sType: STYPE_DESCRIPTOR_SET_ALLOCATE_INFO,
            pNext: null(),
            descriptorPool: pool,
            descriptorSetCount: 1,
            pSetLayouts: &self.set_layout,
        };
        let mut set = 0;
        // SAFETY: descriptor allocation is serialised by the callers' `&mut` access to the model.
        check("vkAllocateDescriptorSets", unsafe {
            (f.allocate_descriptor_sets)(self.device, &allocate, &mut set)
        })?;
        let infos: Vec<DescriptorBufferInfo> = (0..BINDINGS)
            .map(|i| {
                let b = buffers.get(i).copied().unwrap_or(buffers[0]);
                DescriptorBufferInfo {
                    buffer: b.handle,
                    offset: 0,
                    range: b.size as u64,
                }
            })
            .collect();
        let writes: Vec<WriteDescriptorSet> = infos
            .iter()
            .enumerate()
            .map(|(i, info)| WriteDescriptorSet {
                sType: STYPE_WRITE_DESCRIPTOR_SET,
                pNext: null(),
                dstSet: set,
                dstBinding: i as u32,
                dstArrayElement: 0,
                descriptorCount: 1,
                descriptorType: DESCRIPTOR_TYPE_STORAGE_BUFFER,
                pImageInfo: null(),
                pBufferInfo: info,
                pTexelBufferView: null(),
            })
            .collect();
        // SAFETY: `writes` and `infos` outlive the call.
        unsafe {
            (f.update_descriptor_sets)(self.device, writes.len() as u32, writes.as_ptr(), 0, null())
        };
        Ok(Bindings(set))
    }
}

pub struct Recorder<'a> {
    context: &'a Context,
    command_buffer: Dispatchable,
    bound: Handle,
}

impl Recorder<'_> {
    pub fn dispatch(
        &mut self,
        pipeline: &Pipeline,
        bindings: Bindings,
        push: &[u32],
        groups: [u32; 3],
    ) {
        assert!(push.len() * 4 <= PUSH_BYTES);
        let f = &self.context.fns;
        let mut block = [0u32; PUSH_BYTES / 4];
        block[..push.len()].copy_from_slice(push);
        // SAFETY: the command buffer is recording; handles belong to this context.
        unsafe {
            if self.bound != pipeline.handle {
                (f.cmd_bind_pipeline)(self.command_buffer, 1, pipeline.handle);
                self.bound = pipeline.handle;
            }
            (f.cmd_bind_descriptor_sets)(
                self.command_buffer,
                1,
                self.context.pipeline_layout,
                0,
                1,
                &bindings.0,
                0,
                null(),
            );
            (f.cmd_push_constants)(
                self.command_buffer,
                self.context.pipeline_layout,
                SHADER_STAGE_COMPUTE,
                0,
                PUSH_BYTES as u32,
                block.as_ptr().cast(),
            );
            (f.cmd_dispatch)(self.command_buffer, groups[0], groups[1], groups[2]);
        }
    }

    /// Makes every earlier write visible to every later read and write.
    pub fn barrier(&mut self) {
        let stages = PIPELINE_STAGE_COMPUTE | PIPELINE_STAGE_TRANSFER;
        let access =
            ACCESS_SHADER_READ | ACCESS_SHADER_WRITE | ACCESS_TRANSFER_READ | ACCESS_TRANSFER_WRITE;
        let barrier = MemoryBarrier {
            sType: STYPE_MEMORY_BARRIER,
            pNext: null(),
            srcAccessMask: access,
            dstAccessMask: access,
        };
        // SAFETY: the command buffer is recording.
        unsafe {
            (self.context.fns.cmd_pipeline_barrier)(
                self.command_buffer,
                stages,
                stages,
                0,
                1,
                &barrier,
                0,
                null(),
                0,
                null(),
            );
        }
    }

    pub fn copy(
        &mut self,
        src: &Buffer,
        src_offset: usize,
        dst: &Buffer,
        dst_offset: usize,
        bytes: usize,
    ) {
        let region = BufferCopy {
            srcOffset: src_offset as u64,
            dstOffset: dst_offset as u64,
            size: bytes as u64,
        };
        // SAFETY: the command buffer is recording and the ranges are inside both buffers.
        unsafe {
            (self.context.fns.cmd_copy_buffer)(
                self.command_buffer,
                src.handle,
                dst.handle,
                1,
                &region,
            );
        }
        self.barrier();
    }
}
