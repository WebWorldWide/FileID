// SPDX-License-Identifier: Apache-2.0
//! The slice of the Vulkan 1.0 C API this crate uses, declared by hand and resolved at run time
//! through the system loader. Nothing here links against a Vulkan library.

#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms)]

use std::ffi::{c_char, c_void};

pub type VkResult = i32;
pub type Handle = u64;
pub type Dispatchable = *mut c_void;

pub const VK_SUCCESS: VkResult = 0;
pub const VK_INCOMPLETE: VkResult = 5;

pub const STYPE_APPLICATION_INFO: u32 = 0;
pub const STYPE_INSTANCE_CREATE_INFO: u32 = 1;
pub const STYPE_DEVICE_QUEUE_CREATE_INFO: u32 = 2;
pub const STYPE_DEVICE_CREATE_INFO: u32 = 3;
pub const STYPE_SUBMIT_INFO: u32 = 4;
pub const STYPE_MEMORY_ALLOCATE_INFO: u32 = 5;
pub const STYPE_FENCE_CREATE_INFO: u32 = 8;
pub const STYPE_BUFFER_CREATE_INFO: u32 = 12;
pub const STYPE_SHADER_MODULE_CREATE_INFO: u32 = 16;
pub const STYPE_PIPELINE_SHADER_STAGE_CREATE_INFO: u32 = 18;
pub const STYPE_COMPUTE_PIPELINE_CREATE_INFO: u32 = 29;
pub const STYPE_PIPELINE_LAYOUT_CREATE_INFO: u32 = 30;
pub const STYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO: u32 = 32;
pub const STYPE_DESCRIPTOR_POOL_CREATE_INFO: u32 = 33;
pub const STYPE_DESCRIPTOR_SET_ALLOCATE_INFO: u32 = 34;
pub const STYPE_WRITE_DESCRIPTOR_SET: u32 = 35;
pub const STYPE_COMMAND_POOL_CREATE_INFO: u32 = 39;
pub const STYPE_COMMAND_BUFFER_ALLOCATE_INFO: u32 = 40;
pub const STYPE_COMMAND_BUFFER_BEGIN_INFO: u32 = 42;
pub const STYPE_MEMORY_BARRIER: u32 = 46;

pub const BUFFER_USAGE_TRANSFER_SRC: u32 = 0x1;
pub const BUFFER_USAGE_TRANSFER_DST: u32 = 0x2;
pub const BUFFER_USAGE_STORAGE: u32 = 0x20;

pub const MEMORY_DEVICE_LOCAL: u32 = 0x1;
pub const MEMORY_HOST_VISIBLE: u32 = 0x2;
pub const MEMORY_HOST_COHERENT: u32 = 0x4;

pub const QUEUE_COMPUTE: u32 = 0x2;
pub const DESCRIPTOR_TYPE_STORAGE_BUFFER: u32 = 7;
pub const SHADER_STAGE_COMPUTE: u32 = 0x20;
pub const PIPELINE_STAGE_COMPUTE: u32 = 0x800;
pub const PIPELINE_STAGE_TRANSFER: u32 = 0x1000;
pub const ACCESS_SHADER_READ: u32 = 0x20;
pub const ACCESS_SHADER_WRITE: u32 = 0x40;
pub const ACCESS_TRANSFER_READ: u32 = 0x800;
pub const ACCESS_TRANSFER_WRITE: u32 = 0x1000;
pub const COMMAND_POOL_RESET_BUFFER: u32 = 0x2;
pub const COMMAND_BUFFER_ONE_TIME_SUBMIT: u32 = 0x1;
pub const INSTANCE_PORTABILITY_ENUMERATE: u32 = 0x1;

pub const API_VERSION_1_0: u32 = 1 << 22;

pub const DEVICE_TYPE_INTEGRATED: u32 = 1;
pub const DEVICE_TYPE_DISCRETE: u32 = 2;
pub const DEVICE_TYPE_VIRTUAL: u32 = 3;
pub const DEVICE_TYPE_CPU: u32 = 4;

#[repr(C)]
pub struct ApplicationInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub pApplicationName: *const c_char,
    pub applicationVersion: u32,
    pub pEngineName: *const c_char,
    pub engineVersion: u32,
    pub apiVersion: u32,
}

#[repr(C)]
pub struct InstanceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub pApplicationInfo: *const ApplicationInfo,
    pub enabledLayerCount: u32,
    pub ppEnabledLayerNames: *const *const c_char,
    pub enabledExtensionCount: u32,
    pub ppEnabledExtensionNames: *const *const c_char,
}

#[repr(C)]
pub struct ExtensionProperties {
    pub extensionName: [c_char; 256],
    pub specVersion: u32,
}

#[repr(C)]
pub struct QueueFamilyProperties {
    pub queueFlags: u32,
    pub queueCount: u32,
    pub timestampValidBits: u32,
    pub minImageTransferGranularity: [u32; 3],
}

#[repr(C)]
pub struct MemoryType {
    pub propertyFlags: u32,
    pub heapIndex: u32,
}

#[repr(C)]
pub struct MemoryHeap {
    pub size: u64,
    pub flags: u32,
}

#[repr(C)]
pub struct PhysicalDeviceMemoryProperties {
    pub memoryTypeCount: u32,
    pub memoryTypes: [MemoryType; 32],
    pub memoryHeapCount: u32,
    pub memoryHeaps: [MemoryHeap; 16],
}

/// `VkPhysicalDeviceProperties` as raw words: only a prefix of the limits is read, at the offsets
/// the specification fixes.
#[repr(C, align(8))]
pub struct PhysicalDeviceProperties {
    pub raw: [u8; 1024],
}

impl PhysicalDeviceProperties {
    fn word(&self, at: usize) -> u32 {
        u32::from_ne_bytes(self.raw[at..at + 4].try_into().expect("four bytes"))
    }

    pub fn device_type(&self) -> u32 {
        self.word(16)
    }

    pub fn vendor_id(&self) -> u32 {
        self.word(8)
    }

    pub fn name(&self) -> String {
        let bytes = &self.raw[20..276];
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }

    pub fn max_storage_buffer_range(&self) -> u32 {
        self.word(296 + 28)
    }

    pub fn max_push_constants_size(&self) -> u32 {
        self.word(296 + 32)
    }

    pub fn max_per_stage_storage_buffers(&self) -> u32 {
        self.word(296 + 64 + 4 * 3)
    }

    pub fn max_compute_shared_memory(&self) -> u32 {
        self.word(296 + 64 + 4 * 38)
    }

    pub fn max_compute_invocations(&self) -> u32 {
        self.word(296 + 64 + 4 * 42)
    }
}

#[repr(C)]
pub struct DeviceQueueCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub queueFamilyIndex: u32,
    pub queueCount: u32,
    pub pQueuePriorities: *const f32,
}

#[repr(C)]
pub struct DeviceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub queueCreateInfoCount: u32,
    pub pQueueCreateInfos: *const DeviceQueueCreateInfo,
    pub enabledLayerCount: u32,
    pub ppEnabledLayerNames: *const *const c_char,
    pub enabledExtensionCount: u32,
    pub ppEnabledExtensionNames: *const *const c_char,
    pub pEnabledFeatures: *const c_void,
}

#[repr(C)]
pub struct BufferCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub size: u64,
    pub usage: u32,
    pub sharingMode: u32,
    pub queueFamilyIndexCount: u32,
    pub pQueueFamilyIndices: *const u32,
}

#[repr(C)]
#[derive(Default)]
pub struct MemoryRequirements {
    pub size: u64,
    pub alignment: u64,
    pub memoryTypeBits: u32,
}

#[repr(C)]
pub struct MemoryAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub allocationSize: u64,
    pub memoryTypeIndex: u32,
}

#[repr(C)]
pub struct ShaderModuleCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub codeSize: usize,
    pub pCode: *const u32,
}

#[repr(C)]
pub struct DescriptorSetLayoutBinding {
    pub binding: u32,
    pub descriptorType: u32,
    pub descriptorCount: u32,
    pub stageFlags: u32,
    pub pImmutableSamplers: *const Handle,
}

#[repr(C)]
pub struct DescriptorSetLayoutCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub bindingCount: u32,
    pub pBindings: *const DescriptorSetLayoutBinding,
}

#[repr(C)]
pub struct PushConstantRange {
    pub stageFlags: u32,
    pub offset: u32,
    pub size: u32,
}

#[repr(C)]
pub struct PipelineLayoutCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub setLayoutCount: u32,
    pub pSetLayouts: *const Handle,
    pub pushConstantRangeCount: u32,
    pub pPushConstantRanges: *const PushConstantRange,
}

#[repr(C)]
pub struct SpecializationMapEntry {
    pub constantID: u32,
    pub offset: u32,
    pub size: usize,
}

#[repr(C)]
pub struct SpecializationInfo {
    pub mapEntryCount: u32,
    pub pMapEntries: *const SpecializationMapEntry,
    pub dataSize: usize,
    pub pData: *const c_void,
}

#[repr(C)]
pub struct PipelineShaderStageCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub stage: u32,
    pub module: Handle,
    pub pName: *const c_char,
    pub pSpecializationInfo: *const SpecializationInfo,
}

#[repr(C)]
pub struct ComputePipelineCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub stage: PipelineShaderStageCreateInfo,
    pub layout: Handle,
    pub basePipelineHandle: Handle,
    pub basePipelineIndex: i32,
}

#[repr(C)]
pub struct DescriptorPoolSize {
    pub descriptorType: u32,
    pub descriptorCount: u32,
}

#[repr(C)]
pub struct DescriptorPoolCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub maxSets: u32,
    pub poolSizeCount: u32,
    pub pPoolSizes: *const DescriptorPoolSize,
}

#[repr(C)]
pub struct DescriptorSetAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub descriptorPool: Handle,
    pub descriptorSetCount: u32,
    pub pSetLayouts: *const Handle,
}

#[repr(C)]
pub struct DescriptorBufferInfo {
    pub buffer: Handle,
    pub offset: u64,
    pub range: u64,
}

#[repr(C)]
pub struct WriteDescriptorSet {
    pub sType: u32,
    pub pNext: *const c_void,
    pub dstSet: Handle,
    pub dstBinding: u32,
    pub dstArrayElement: u32,
    pub descriptorCount: u32,
    pub descriptorType: u32,
    pub pImageInfo: *const c_void,
    pub pBufferInfo: *const DescriptorBufferInfo,
    pub pTexelBufferView: *const Handle,
}

#[repr(C)]
pub struct CommandPoolCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub queueFamilyIndex: u32,
}

#[repr(C)]
pub struct CommandBufferAllocateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub commandPool: Handle,
    pub level: u32,
    pub commandBufferCount: u32,
}

#[repr(C)]
pub struct CommandBufferBeginInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
    pub pInheritanceInfo: *const c_void,
}

#[repr(C)]
pub struct MemoryBarrier {
    pub sType: u32,
    pub pNext: *const c_void,
    pub srcAccessMask: u32,
    pub dstAccessMask: u32,
}

#[repr(C)]
pub struct BufferCopy {
    pub srcOffset: u64,
    pub dstOffset: u64,
    pub size: u64,
}

#[repr(C)]
pub struct FenceCreateInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub flags: u32,
}

#[repr(C)]
pub struct SubmitInfo {
    pub sType: u32,
    pub pNext: *const c_void,
    pub waitSemaphoreCount: u32,
    pub pWaitSemaphores: *const Handle,
    pub pWaitDstStageMask: *const u32,
    pub commandBufferCount: u32,
    pub pCommandBuffers: *const Dispatchable,
    pub signalSemaphoreCount: u32,
    pub pSignalSemaphores: *const Handle,
}

macro_rules! functions {
    ($( $field:ident = $name:literal : fn($($arg:ty),*) $(-> $ret:ty)? ;)*) => {
        /// Function pointers resolved through `vkGetInstanceProcAddr`.
        pub struct Functions {
            $( pub $field: unsafe extern "system" fn($($arg),*) $(-> $ret)?, )*
        }

        impl Functions {
            /// # Safety
            /// `get` must be a valid `vkGetInstanceProcAddr` and `instance` the instance (or null
            /// for the global commands) it should resolve against.
            pub unsafe fn load(
                get: GetInstanceProcAddr,
                instance: Dispatchable,
            ) -> Result<Self, String> {
                Ok(Self {
                    $( $field: {
                        // SAFETY: the loader returns a pointer of the documented signature or null.
                        let raw = unsafe { get(instance, concat!($name, "\0").as_ptr().cast()) };
                        match raw {
                            // SAFETY: the pointer has the signature declared for this name.
                            Some(f) => unsafe { std::mem::transmute::<VoidFn, unsafe extern "system" fn($($arg),*) $(-> $ret)?>(f) },
                            None => return Err(format!("{} is missing from the Vulkan loader", $name)),
                        }
                    }, )*
                })
            }
        }
    };
}

pub type CreateInstance = unsafe extern "system" fn(
    *const InstanceCreateInfo,
    *const c_void,
    *mut Dispatchable,
) -> VkResult;
pub type VoidFn = unsafe extern "system" fn();
pub type GetInstanceProcAddr =
    unsafe extern "system" fn(Dispatchable, *const c_char) -> Option<VoidFn>;

functions! {
    enumerate_physical_devices = "vkEnumeratePhysicalDevices": fn(Dispatchable, *mut u32, *mut Dispatchable) -> VkResult;
    get_physical_device_properties = "vkGetPhysicalDeviceProperties": fn(Dispatchable, *mut PhysicalDeviceProperties);
    get_physical_device_memory_properties = "vkGetPhysicalDeviceMemoryProperties": fn(Dispatchable, *mut PhysicalDeviceMemoryProperties);
    get_physical_device_queue_family_properties = "vkGetPhysicalDeviceQueueFamilyProperties": fn(Dispatchable, *mut u32, *mut QueueFamilyProperties);
    enumerate_device_extension_properties = "vkEnumerateDeviceExtensionProperties": fn(Dispatchable, *const c_char, *mut u32, *mut ExtensionProperties) -> VkResult;
    create_device = "vkCreateDevice": fn(Dispatchable, *const DeviceCreateInfo, *const c_void, *mut Dispatchable) -> VkResult;
    get_device_queue = "vkGetDeviceQueue": fn(Dispatchable, u32, u32, *mut Dispatchable);
    destroy_instance = "vkDestroyInstance": fn(Dispatchable, *const c_void);
    destroy_device = "vkDestroyDevice": fn(Dispatchable, *const c_void);
    device_wait_idle = "vkDeviceWaitIdle": fn(Dispatchable) -> VkResult;
    create_buffer = "vkCreateBuffer": fn(Dispatchable, *const BufferCreateInfo, *const c_void, *mut Handle) -> VkResult;
    destroy_buffer = "vkDestroyBuffer": fn(Dispatchable, Handle, *const c_void);
    get_buffer_memory_requirements = "vkGetBufferMemoryRequirements": fn(Dispatchable, Handle, *mut MemoryRequirements);
    allocate_memory = "vkAllocateMemory": fn(Dispatchable, *const MemoryAllocateInfo, *const c_void, *mut Handle) -> VkResult;
    free_memory = "vkFreeMemory": fn(Dispatchable, Handle, *const c_void);
    bind_buffer_memory = "vkBindBufferMemory": fn(Dispatchable, Handle, Handle, u64) -> VkResult;
    map_memory = "vkMapMemory": fn(Dispatchable, Handle, u64, u64, u32, *mut *mut c_void) -> VkResult;
    unmap_memory = "vkUnmapMemory": fn(Dispatchable, Handle);
    create_shader_module = "vkCreateShaderModule": fn(Dispatchable, *const ShaderModuleCreateInfo, *const c_void, *mut Handle) -> VkResult;
    destroy_shader_module = "vkDestroyShaderModule": fn(Dispatchable, Handle, *const c_void);
    create_descriptor_set_layout = "vkCreateDescriptorSetLayout": fn(Dispatchable, *const DescriptorSetLayoutCreateInfo, *const c_void, *mut Handle) -> VkResult;
    destroy_descriptor_set_layout = "vkDestroyDescriptorSetLayout": fn(Dispatchable, Handle, *const c_void);
    create_pipeline_layout = "vkCreatePipelineLayout": fn(Dispatchable, *const PipelineLayoutCreateInfo, *const c_void, *mut Handle) -> VkResult;
    destroy_pipeline_layout = "vkDestroyPipelineLayout": fn(Dispatchable, Handle, *const c_void);
    create_compute_pipelines = "vkCreateComputePipelines": fn(Dispatchable, Handle, u32, *const ComputePipelineCreateInfo, *const c_void, *mut Handle) -> VkResult;
    destroy_pipeline = "vkDestroyPipeline": fn(Dispatchable, Handle, *const c_void);
    create_descriptor_pool = "vkCreateDescriptorPool": fn(Dispatchable, *const DescriptorPoolCreateInfo, *const c_void, *mut Handle) -> VkResult;
    destroy_descriptor_pool = "vkDestroyDescriptorPool": fn(Dispatchable, Handle, *const c_void);
    allocate_descriptor_sets = "vkAllocateDescriptorSets": fn(Dispatchable, *const DescriptorSetAllocateInfo, *mut Handle) -> VkResult;
    update_descriptor_sets = "vkUpdateDescriptorSets": fn(Dispatchable, u32, *const WriteDescriptorSet, u32, *const c_void);
    create_command_pool = "vkCreateCommandPool": fn(Dispatchable, *const CommandPoolCreateInfo, *const c_void, *mut Handle) -> VkResult;
    destroy_command_pool = "vkDestroyCommandPool": fn(Dispatchable, Handle, *const c_void);
    allocate_command_buffers = "vkAllocateCommandBuffers": fn(Dispatchable, *const CommandBufferAllocateInfo, *mut Dispatchable) -> VkResult;
    begin_command_buffer = "vkBeginCommandBuffer": fn(Dispatchable, *const CommandBufferBeginInfo) -> VkResult;
    end_command_buffer = "vkEndCommandBuffer": fn(Dispatchable) -> VkResult;
    reset_command_buffer = "vkResetCommandBuffer": fn(Dispatchable, u32) -> VkResult;
    cmd_bind_pipeline = "vkCmdBindPipeline": fn(Dispatchable, u32, Handle);
    cmd_bind_descriptor_sets = "vkCmdBindDescriptorSets": fn(Dispatchable, u32, Handle, u32, u32, *const Handle, u32, *const u32);
    cmd_push_constants = "vkCmdPushConstants": fn(Dispatchable, Handle, u32, u32, u32, *const c_void);
    cmd_dispatch = "vkCmdDispatch": fn(Dispatchable, u32, u32, u32);
    cmd_pipeline_barrier = "vkCmdPipelineBarrier": fn(Dispatchable, u32, u32, u32, u32, *const MemoryBarrier, u32, *const c_void, u32, *const c_void);
    cmd_copy_buffer = "vkCmdCopyBuffer": fn(Dispatchable, Handle, Handle, u32, *const BufferCopy);
    create_fence = "vkCreateFence": fn(Dispatchable, *const FenceCreateInfo, *const c_void, *mut Handle) -> VkResult;
    destroy_fence = "vkDestroyFence": fn(Dispatchable, Handle, *const c_void);
    reset_fences = "vkResetFences": fn(Dispatchable, u32, *const Handle) -> VkResult;
    wait_for_fences = "vkWaitForFences": fn(Dispatchable, u32, *const Handle, u32, u64) -> VkResult;
    queue_submit = "vkQueueSubmit": fn(Dispatchable, u32, *const SubmitInfo, Handle) -> VkResult;
}
