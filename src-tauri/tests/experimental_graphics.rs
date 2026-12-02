use app_lib::domain::compatibility;
use app_lib::domain::model::{BuildOptions, HardwareProfile, MacOsVersion, PlistScalar};
use app_lib::domain::planner;

fn rtx4070() -> HardwareProfile {
    serde_json::from_str(include_str!("fixtures/profiles/raptor_i713700kf_rtx4070.json")).unwrap()
}

#[test]
fn rtx_installer_uses_the_firmware_display_and_defers_the_metal_driver() {
    let mut profile = rtx4070();
    profile.audio = None;
    profile.wifi = None;
    assert!(planner::plan(&profile, &BuildOptions { target: MacOsVersion::Sonoma, ..Default::default() }).is_err());
    for target in [MacOsVersion::Sequoia, MacOsVersion::Tahoe] {
        let report = compatibility::assess(&profile, Some(target));
        let version = report.versions.iter().find(|option| option.version == target).unwrap();
        assert!(!version.supported && !version.needs_root_patch);
        assert!(report.recommended.is_none());
        let plan = planner::plan(&profile, &BuildOptions { target, ..Default::default() }).unwrap();
        assert!(plan.post_install.iter().any(|n| n.detail.contains("NVIDIA") && n.detail.contains("Metal")));
        assert!(!plan.kexts.iter().any(|k| k.enabled && k.bundle == "WhateverGreen.kext"));
        assert!(!plan.boot_args.iter().any(|s| s.starts_with("nvda_drv") || s == "-wegnoegpu" || s == "nv_disable=1"));
        assert_eq!(plan.booter_quirks.get("ResizeAppleGpuBars"), Some(&PlistScalar::Int(0)));
        assert_eq!(plan.uefi_quirks.get("ResizeGpuBars"), Some(&PlistScalar::Int(-1)));
    }
}

#[test]
fn missing_or_unlisted_device_ids_cannot_enable_an_rtx_installer() {
    for device in [None, Some("ffff"), Some("1d81")] {
        let mut profile = rtx4070();
        profile.gpus[0].device_id = device.map(str::to_string);
        assert!(planner::plan(&profile, &BuildOptions { target: MacOsVersion::Sequoia, ..Default::default() }).is_err());
    }
}

#[test]
fn xe_uses_the_physical_id_and_preserves_the_laptop_backlight_device() {
    use app_lib::domain::gpu_db::ExternalDriver;
    const XPS: &str = include_str!("fixtures/profiles/tiger_i71165g7_xps9310.json");
    let mut profile: HardwareProfile = serde_json::from_str(XPS).unwrap();
    for target in [MacOsVersion::BigSur, MacOsVersion::Ventura, MacOsVersion::Sequoia, MacOsVersion::Tahoe] {
        let plan = planner::plan(&profile, &BuildOptions { target, ..Default::default() }).unwrap();
        assert_eq!(plan.external_graphics, Some(ExternalDriver::WhateverXe));
        assert!(plan.ssdts.iter().any(|s| s.file_name == "SSDT-PNLF.aml"));
        let props = plan.device_properties.iter().filter(|e| e.path == "PciRoot(0x0)/Pci(0x2,0x0)")
            .flat_map(|e| &e.properties);
        assert!(!props.into_iter().any(|p| matches!(p.key.as_str(), "AAPL,ig-platform-id" | "device-id" | "disable-gpu")));
    }
    profile.gpus[0].device_id = Some("56a0".into());
    assert!(planner::plan(&profile, &BuildOptions { target: MacOsVersion::Sequoia, ..Default::default() }).is_err());
}

#[test]
fn modern_driver_id_does_not_override_laptop_routing() {
    use app_lib::domain::gpu_db::{external_driver, ExternalDriver};
    use app_lib::domain::model::FormFactor;
    let mut profile = rtx4070();
    let target = MacOsVersion::Sequoia;
    let options = BuildOptions { target, ..Default::default() };
    assert_eq!(external_driver(&profile.gpus[0], target), Some(ExternalDriver::NvidiaMetal));
    profile.form_factor = FormFactor::Laptop;
    let mut unsupported = profile.gpus[0].clone();
    unsupported.vendor = app_lib::domain::model::GpuVendor::Intel;
    unsupported.vendor_id = Some("8086".into());
    unsupported.device_id = Some("7d55".into());
    unsupported.family = app_lib::domain::model::GpuFamily::IntelXe;
    unsupported.is_igpu = true;
    profile.gpus.push(unsupported);
    assert!(planner::plan(&profile, &options).is_err());
    profile.gpus[1].disabled = true;
    assert_eq!(planner::plan(&profile, &options).unwrap().external_graphics, Some(ExternalDriver::NvidiaMetal));
}

#[test]
fn rembrandt_uses_the_firmware_display_until_the_framebuffer_is_installed() {
    use app_lib::domain::gpu_db::ExternalDriver;
    let mut profile: HardwareProfile = serde_json::from_str(include_str!("fixtures/profiles/ryzen_6800u_zenbook.json")).unwrap();
    for target in [MacOsVersion::Sequoia, MacOsVersion::Tahoe] {
        let plan = planner::plan(&profile, &BuildOptions { target, ..Default::default() }).unwrap();
        assert_eq!(plan.external_graphics, Some(ExternalDriver::Radeonized));
        assert!(plan.smbios.reason.contains("integrated RDNA graphics"));
        let plugin = plan.kexts.iter().find(|k| k.bundle == "RembrandtGPU.kext").unwrap();
        assert!(!plugin.enabled && plugin.required);
        assert!(!plan.kexts.iter().any(|k| k.bundle == "WhateverGreen.kext" || k.bundle == "RBAMDFramebuffer.kext"));
    }
    assert!(planner::plan(&profile, &BuildOptions { target: MacOsVersion::Sonoma, ..Default::default() }).is_err());
    for device in ["164d", "15bf", "150e"] {
        profile.gpus[0].device_id = Some(device.into());
        assert!(planner::plan(&profile, &BuildOptions { target: MacOsVersion::Tahoe, ..Default::default() }).is_err());
    }
}
