//! `emit_ready`: the engine startup handshake, also the reply to `requestStatus`.

use crate::ipc::HardwareInfo;
#[cfg(feature = "ml")]
use crate::ipc::{sink::Sink, EngineInfo, EventPayload, IpcEvent, Wrap};
use crate::models::runtime::{GpuVendor, RuntimeProbe};
use crate::platform;

#[cfg(windows)]
const NPU_HARDWARE_TYPE: windows::core::GUID = windows::core::GUID::from_u128(
    0xd46140c4_add7_451b_9e56_06fe8c3b58ed,
);

#[cfg(windows)]
fn reports_npu(is_attribute_supported: impl Fn(&windows::core::GUID) -> bool) -> bool {
    is_attribute_supported(&NPU_HARDWARE_TYPE)
}

#[cfg(windows)]
fn npu_present() -> bool {
    use windows::core::{Interface, PCSTR};
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::Graphics::DXCore::{IDXCoreAdapter, IDXCoreAdapterFactory, IDXCoreAdapterList};
    use windows::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };

    // DXCore is optional on older Windows versions, so resolve its factory entry point at runtime.
    unsafe {
        let Ok(module) = LoadLibraryExW(
            windows::core::w!("dxcore.dll"),
            None,
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        ) else {
            return false;
        };
        let entry = GetProcAddress(
            module,
            PCSTR::from_raw(c"DXCoreCreateAdapterFactory".as_ptr().cast()),
        );
        let Some(entry) = entry else {
            let _ = FreeLibrary(module);
            return false;
        };
        let create_factory: unsafe extern "system" fn(
            *const windows::core::GUID,
            *mut *mut std::ffi::c_void,
        ) -> windows::core::HRESULT = std::mem::transmute(entry);

        let result = (|| -> Option<bool> {
            let mut raw_factory = std::ptr::null_mut();
            create_factory(&IDXCoreAdapterFactory::IID, &mut raw_factory).ok().ok()?;
            let factory = IDXCoreAdapterFactory::from_raw(raw_factory);
            let adapters: IDXCoreAdapterList = factory.CreateAdapterList(&[NPU_HARDWARE_TYPE]).ok()?;
            Some((0..adapters.GetAdapterCount()).any(|index| {
                adapters.GetAdapter::<IDXCoreAdapter>(index).is_ok_and(|adapter| {
                    reports_npu(|attribute| adapter.IsAttributeSupported(attribute))
                })
            }))
        })()
        .unwrap_or(false);
        let _ = FreeLibrary(module);
        result
    }
}

#[cfg(not(windows))]
fn npu_present() -> bool {
    false
}

#[cfg(feature = "ml")]
const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The Mac-hosted engine runs picture search and tagging on the graphics chip through MLX (Metal), with the fileid-nn CPU copies as
/// the fallback, so reporting "no GPU, fileid-nn-cpu" would tell diagnostics the opposite.
fn mac_graphics() -> Option<(&'static str, &'static str, &'static str)> {
    (crate::paths::APP_HOSTED && crate::pipeline::tagged::apple_scan_enabled())
        .then_some(("apple", "Apple silicon GPU (Metal)", "apple-metal (MLX), fileid-nn-cpu fallback"))
}

pub(crate) fn build_hardware_info() -> HardwareInfo {
    let probe = RuntimeProbe::detect();
    let mac = mac_graphics();
    let vendor_str = match probe.vendor {
        GpuVendor::Nvidia => "nvidia",
        GpuVendor::Amd => "amd",
        GpuVendor::Intel => "intel",
        GpuVendor::Qualcomm => "qualcomm",
        GpuVendor::Other(_) => "other",
        GpuVendor::None => "none",
    };

    let topo = platform::cpu_topology();
    let mem_tier = platform::memory_tier();
    let ram_avail_mb = platform::available_memory_mb();
    let ram_total_mb = (platform::physical_memory_gb() * 1024.0) as u64;
    let vram_mb = platform::dedicated_vram_mb().unwrap_or(0);
    let (power_src, battery_pct) = platform::power_status();
    HardwareInfo {
        gpu_vendor: mac.map_or(vendor_str, |(vendor, ..)| vendor).into(),
        adapter_name: mac.map(|(_, adapter, _)| adapter.to_owned()).or_else(|| probe.adapter_name.clone()),
        execution_provider: mac.map_or(crate::models::runtime::inference_backend(), |(.., provider)| provider).into(),
        physical_cpu_cores: crate::platform::physical_core_count() as u32,
        recommendation: String::new(),
        p_cores: topo.p_cores,
        e_cores: topo.e_cores,
        logical_cpu_cores: topo.logical,
        worker_cap: topo.worker_cap(),
        ram_total_mb,
        ram_available_mb: ram_avail_mb,
        memory_tier: mem_tier.as_str().into(),
        vram_mb,
        npu_present: npu_present(),
        power_source: power_src.as_str().into(),
        battery_percent: battery_pct,
        // Only "auto" ships; the Eco/Performance selector in Settings is grayed pending the throttling work in NEXT.md.
        active_profile: "auto".into(),
    }
}

#[cfg(all(test, windows))]
mod npu_tests {
    #[test]
    fn only_the_dedicated_npu_hardware_type_is_reported() {
        let npu = windows::core::GUID::from_u128(0xd46140c4_add7_451b_9e56_06fe8c3b58ed);
        let gpu = windows::core::GUID::from_u128(0xb69eb219_3ded_4464_979f_a00bd4687006);
        assert!(super::reports_npu(|attribute| *attribute == npu));
        assert!(!super::reports_npu(|attribute| *attribute == gpu));
        let _ = super::npu_present();
    }
}

#[cfg(feature = "ml")]
pub(crate) async fn emit_ready(sink: &Sink) {
    let hardware = build_hardware_info();
    let info = EngineInfo {
        version: ENGINE_VERSION.into(),
        pid: std::process::id() as i32,
        worker_cap: platform::default_worker_cap(),
        physical_memory_gb: platform::physical_memory_gb(),
        engine: Some("rust".into()),
        hardware: Some(hardware),
    };
    sink.send(IpcEvent::now(EventPayload::Ready(Wrap::new(info))))
        .await;
}

#[cfg(all(test, target_os = "macos", feature = "apple-adapters"))]
mod tests {
    #[test]
    fn the_mac_hosted_engine_reports_the_graphics_chip_it_runs_on() {
        let hardware = super::build_hardware_info();
        assert_eq!(hardware.gpu_vendor, "apple");
        assert!(hardware.execution_provider.starts_with("apple-metal"));
    }
}
