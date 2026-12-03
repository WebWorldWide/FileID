// SPDX-License-Identifier: Apache-2.0
//! Opens the system Vulkan loader at run time. This is the crate's only dynamic load.

use std::ffi::{CString, c_char, c_void};
use std::path::{Path, PathBuf};

use super::ffi::{Dispatchable, GetInstanceProcAddr};
use crate::error::{LlmError, Result};

#[cfg(unix)]
mod sys {
    use std::ffi::{c_char, c_int, c_void};

    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    unsafe extern "C" {
        pub fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        pub fn dlclose(handle: *mut c_void) -> c_int;
    }

    pub const RTLD_NOW: c_int = 2;
}

#[cfg(windows)]
mod sys {
    use std::ffi::{c_char, c_void};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn LoadLibraryW(path: *const u16) -> *mut c_void;
        pub fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        pub fn FreeLibrary(module: *mut c_void) -> i32;
    }
}

pub struct Library {
    handle: *mut c_void,
}

// SAFETY: a library handle is a process-wide token; the loader functions it hands out are
// externally synchronised by the callers.
unsafe impl Send for Library {}
// SAFETY: see above.
unsafe impl Sync for Library {}

impl Library {
    fn open(path: &Path) -> Option<Self> {
        #[cfg(unix)]
        let handle = {
            let c = CString::new(path.to_str()?).ok()?;
            // SAFETY: `c` is a valid NUL-terminated string.
            unsafe { sys::dlopen(c.as_ptr(), sys::RTLD_NOW) }
        };
        #[cfg(windows)]
        let handle = {
            use std::os::windows::ffi::OsStrExt;
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: `wide` is a valid NUL-terminated UTF-16 string.
            unsafe { sys::LoadLibraryW(wide.as_ptr()) }
        };
        (!handle.is_null()).then_some(Self { handle })
    }

    fn symbol(&self, name: &str) -> *mut c_void {
        let Ok(c) = CString::new(name) else {
            return std::ptr::null_mut();
        };
        #[cfg(unix)]
        // SAFETY: the handle is live and `c` is NUL-terminated.
        unsafe {
            sys::dlsym(self.handle, c.as_ptr())
        }
        #[cfg(windows)]
        // SAFETY: the handle is live and `c` is NUL-terminated.
        unsafe {
            sys::GetProcAddress(self.handle, c.as_ptr())
        }
    }

    pub fn get_instance_proc_addr(&self) -> Result<GetInstanceProcAddr> {
        let raw = self.symbol("vkGetInstanceProcAddr");
        if raw.is_null() {
            return Err(LlmError::Unsupported(
                "vulkan: the library has no vkGetInstanceProcAddr".into(),
            ));
        }
        // SAFETY: the exported symbol has the documented signature.
        Ok(unsafe { std::mem::transmute::<*mut c_void, GetInstanceProcAddr>(raw) })
    }

    pub fn create_instance_fn(
        &self,
        get: GetInstanceProcAddr,
    ) -> Result<super::ffi::CreateInstance> {
        // SAFETY: a null instance resolves the global commands.
        let raw = unsafe {
            get(
                std::ptr::null_mut::<c_void>() as Dispatchable,
                c"vkCreateInstance".as_ptr() as *const c_char,
            )
        };
        let raw = raw.ok_or_else(|| {
            LlmError::Unsupported("vulkan: the loader has no vkCreateInstance".into())
        })?;
        // SAFETY: vkCreateInstance has this signature.
        Ok(unsafe { std::mem::transmute::<super::ffi::VoidFn, super::ffi::CreateInstance>(raw) })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        #[cfg(unix)]
        // SAFETY: the handle came from `dlopen` and is closed once.
        unsafe {
            sys::dlclose(self.handle);
        }
        #[cfg(windows)]
        // SAFETY: the handle came from `LoadLibraryW` and is freed once.
        unsafe {
            sys::FreeLibrary(self.handle);
        }
    }
}

/// Environment variable naming a loader or driver library to use instead of the system one
/// (MoltenVK on a Mac, a specific driver in tests).
pub const LIBRARY_ENV: &str = "FILEID_VULKAN_LIB";

fn candidates() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os(LIBRARY_ENV) {
        return vec![PathBuf::from(path)];
    }
    let names: &[&str] = if cfg!(windows) {
        &["vulkan-1.dll"]
    } else if cfg!(target_os = "macos") {
        &["libvulkan.1.dylib", "libMoltenVK.dylib"]
    } else {
        &["libvulkan.so.1"]
    };
    names.iter().map(PathBuf::from).collect()
}

pub fn open_system_loader() -> Result<Library> {
    let tried = candidates();
    tried
        .iter()
        .find_map(|path| Library::open(path))
        .ok_or_else(|| {
            let list: Vec<_> = tried.iter().map(|p| p.display().to_string()).collect();
            LlmError::Unsupported(format!("vulkan: no loader found ({})", list.join(", ")))
        })
}
