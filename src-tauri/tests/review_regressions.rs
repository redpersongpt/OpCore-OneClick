use app_lib::domain::model::{
    BuildOptions, BuildPlan, GpuFamily, HardwareProfile, MacOsVersion, PlistScalar,
};
use app_lib::domain::{codec_db, compatibility, planner};

fn fixture(name: &str) -> HardwareProfile {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/profiles")
        .join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn build(profile: &HardwareProfile, target: MacOsVersion) -> BuildPlan {
    planner::plan(
        profile,
        &BuildOptions {
            target,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn legacy_cpu_kernel_boundaries() {
    let p = fixture("x58_xeon_x5670_rx580");
    let monterey = build(&p, MacOsVersion::Monterey);
    let zlib = monterey
        .kexts
        .iter()
        .find(|k| k.catalog_id == "NoAVXFSCompressionTypeZlib")
        .unwrap();
    assert_eq!(zlib.min_kernel.as_deref(), Some("21.5.0"));
    assert_eq!(zlib.max_kernel.as_deref(), Some("21.99.99"));
    let aspp = monterey
        .kexts
        .iter()
        .find(|k| k.catalog_id == "ASPP-Override")
        .unwrap();
    assert_eq!(aspp.min_kernel.as_deref(), Some("21.4.0"));
    let surplus: Vec<_> = monterey
        .kernel_patches
        .iter()
        .filter(|p| p.comment.starts_with("SurPlus"))
        .collect();
    assert_eq!(surplus.len(), 2);
    assert!(surplus
        .iter()
        .all(|p| p.min_kernel == "20.4.0" && p.max_kernel == "21.1.0" && p.count == 1));
    let ventura = build(&p, MacOsVersion::Ventura);
    let zlib = ventura
        .kexts
        .iter()
        .find(|k| k.catalog_id == "NoAVXFSCompressionTypeZlib-AVXpel")
        .unwrap();
    assert_eq!(zlib.min_kernel.as_deref(), Some("22.0.0"));
    assert!(zlib.max_kernel.is_none());
    assert!(ventura
        .notes
        .iter()
        .any(|n| n.detail.contains("USB 2.0 hub")));
    let native = build(&fixture("haswell_i74790k_rx580"), MacOsVersion::Monterey);
    assert!(!native
        .kexts
        .iter()
        .any(|k| k.catalog_id.starts_with("NoAVX") || k.catalog_id == "ASPP-Override"));
    assert!(!native
        .kernel_patches
        .iter()
        .any(|p| p.comment.starts_with("SurPlus")));
}

#[test]
fn scanned_instruction_flags_override_platform_guesses() {
    let mut p = fixture("pentium_g4560_h110");
    p.cpu.has_avx = Some(false);
    assert!(build(&p, MacOsVersion::Monterey)
        .kexts
        .iter()
        .any(|k| k.catalog_id == "NoAVXFSCompressionTypeZlib"));
    p.cpu.has_avx = Some(true);
    assert!(!build(&p, MacOsVersion::Monterey)
        .kexts
        .iter()
        .any(|k| k.catalog_id.starts_with("NoAVX")));
    p.cpu.has_rdrand = Some(false);
    assert_eq!(
        build(&p, MacOsVersion::BigSur)
            .kernel_patches
            .iter()
            .filter(|p| p.comment.starts_with("SurPlus"))
            .count(),
        2
    );
    p.cpu.has_rdrand = Some(true);
    assert!(!build(&p, MacOsVersion::BigSur)
        .kernel_patches
        .iter()
        .any(|p| p.comment.starts_with("SurPlus")));
}

#[test]
fn penryn_metal_graphics_get_sse_emulation() {
    let mut p = fixture("penryn_q9550_hd4670");
    p.gpus = fixture("haswell_i74790k_rx580")
        .gpus
        .into_iter()
        .filter(|g| g.family == GpuFamily::AmdPolaris)
        .collect();
    assert!(build(&p, MacOsVersion::Mojave)
        .kexts
        .iter()
        .any(|k| k.catalog_id == "AAAMouSSE"));
    assert!(!build(&p, MacOsVersion::HighSierra)
        .kexts
        .iter()
        .any(|k| k.catalog_id == "AAAMouSSE"));
}

#[test]
fn risky_helpers_are_opt_in_and_disabled_graphics_are_hidden() {
    let p = build(
        &fixture("alder_i512600k_z690_rx6600"),
        MacOsVersion::Monterey,
    );
    assert!(
        !p.kexts
            .iter()
            .find(|k| k.catalog_id == "CpuTopologyRebuild")
            .unwrap()
            .enabled
    );
    assert!(p.device_properties.iter().any(|e| e
        .properties
        .iter()
        .any(|p| p.key == "class-code" && p.value == PlistScalar::Data("FFFFFFFF".into()))));
    let p = build(&fixture("ryzen_4700u_ideapad5"), MacOsVersion::Sequoia);
    assert!(
        !p.kexts
            .iter()
            .find(|k| k.catalog_id == "GenericUSBXHCI")
            .unwrap()
            .enabled
    );
    assert!(!p.drivers.iter().any(|d| d.path == "ResetNvramEntry.efi"));
}

#[test]
fn touchscreen_coexists_with_rmi_and_low_uma_is_reported() {
    let p = build(&fixture("icelake_i71065g7_xps7390"), MacOsVersion::Ventura);
    assert!(p
        .kexts
        .iter()
        .any(|k| k.bundle == "VoodooI2CHID.kext" && k.enabled));
    let mut apu = fixture("ryzen_4700u_ideapad5");
    apu.gpus
        .iter_mut()
        .find(|g| g.family == GpuFamily::AmdApuVega)
        .unwrap()
        .vram_mb = Some(256);
    assert!(build(&apu, MacOsVersion::Sequoia)
        .notes
        .iter()
        .any(|n| n.title == "Insufficient UMA memory"));
    assert!(
        serde_json::to_string(&compatibility::assess(&apu, Some(MacOsVersion::Sequoia)))
            .unwrap()
            .contains("512 MiB")
    );
}

#[test]
fn chassis_audio_matching_does_not_confuse_similar_models() {
    for (codec, vendor, model, expected) in [
        (0x14f1506e, 0x17aa0000, "ThinkPad T420", 14),
        (0x10ec0269, 0x17aa0000, "ThinkPad T430", 23),
        (0x10ec0292, 0x10280000, "Latitude E6540", 55),
    ] {
        assert_eq!(
            codec_db::ranked_layouts_for_model(codec, Some(vendor), true, Some(model)).first(),
            Some(&expected),
            "{model}"
        );
    }
    assert_ne!(
        codec_db::ranked_layouts_for_model(0x10ec0257, Some(0x17aa0000), true, Some("Legion Y530"))
            .first(),
        Some(&18)
    );
}

#[test]
fn recovery_network_matches_the_default_laptop_efi() {
    use MacOsVersion::*;
    let mut p = fixture("kabyr_i58250u_s510ua");
    let warning = "No network in macOS Recovery";
    for (vendor, device, target, path, needs_adapter) in [
        ("8086", "24fd", Ventura, true, false),
        ("8086", "24fd", Sonoma, true, true),
        ("168c", "002b", HighSierra, true, false),
        ("168c", "002b", HighSierra, false, true),
        ("168c", "0036", HighSierra, true, true),
        ("168c", "002a", BigSur, true, true),
        ("14e4", "43a3", Ventura, false, true),
        ("14e4", "43a3", Ventura, true, false),
        ("10ec", "b822", Catalina, true, true),
        ("10ec", "b822", BigSur, true, true),
    ] {
        let nic = p.wifi.as_mut().unwrap();
        nic.vendor_id = Some(vendor.into());
        nic.device_id = Some(device.into());
        nic.pci_path = path.then(|| "PciRoot(0x0)/Pci(0x1c,0x0)/Pci(0x0,0x0)".into());
        let report = compatibility::assess(&p, Some(target));
        let plan = build(&p, target);
        let issue = report.notes.iter().find(|note| note.title == warning);
        assert_eq!(issue.is_some(), needs_adapter, "report {device} {target:?}");
        assert_eq!(plan.notes.iter().any(|note| note.title == warning), needs_adapter, "EFI {device} {target:?}");
        if vendor == "10ec" {
            let wifi = report.components.iter().find(|c| c.component == "wifi").unwrap();
            assert_eq!(wifi.level == app_lib::contracts::SupportLevel::Unsupported, target < BigSur);
            assert_eq!(issue.unwrap().detail.contains("after installation"), target >= BigSur);
        }
    }
}

#[test]
fn i2c_keyboard_has_a_required_hid_driver_without_a_touchpad() {
    use app_lib::domain::model::{InputBus, ProfileInput};

    let mut p = fixture("kabyr_i58250u_s510ua");
    p.input = ProfileInput {
        keyboard_bus: InputBus::I2c,
        ..Default::default()
    };
    let plan = build(&p, MacOsVersion::Ventura);
    for bundle in ["VoodooI2C.kext", "VoodooI2CHID.kext"] {
        assert!(plan.kexts.iter().any(|k| k.bundle == bundle && k.enabled && k.required), "{bundle}");
    }
    assert!(!plan.kexts.iter().any(|k| k.bundle == "VoodooPS2Controller.kext"));
    assert!(plan.ssdts.iter().any(|s| s.file_name == "SSDT-GPI0.aml"));
}

#[test]
fn i2c_keyboard_shares_input_drivers_with_other_devices() {
    use app_lib::domain::model::{InputBus, TouchpadVendor};

    let mut p = fixture("kabyr_i58250u_s510ua");
    p.input.keyboard_bus = InputBus::I2c;
    p.input.has_touchscreen = true;
    for (bus, vendor) in [
        (InputBus::Ps2, TouchpadVendor::Synaptics),
        (InputBus::I2c, TouchpadVendor::Elan),
        (InputBus::I2c, TouchpadVendor::Synaptics),
        (InputBus::I2c, TouchpadVendor::Alps),
    ] {
        p.input.touchpad_bus = Some(bus);
        p.input.touchpad_vendor = Some(vendor);
        let plan = build(&p, MacOsVersion::Ventura);
        for bundle in ["VoodooI2C.kext", "VoodooI2CHID.kext"] {
            let found: Vec<_> = plan.kexts.iter().filter(|k| k.bundle == bundle && k.enabled).collect();
            assert_eq!(found.len(), 1, "{vendor:?} {bundle}");
            assert!(found[0].required);
        }
        let owners = plan.kexts.iter().filter(|k| k.enabled)
            .flat_map(|k| &k.plugins).filter(|k| k.enabled && k.bundle == "VoodooInput.kext").count();
        assert_eq!(owners, 1, "{vendor:?}");
        assert_eq!(plan.kexts.iter().any(|k| k.bundle == "VoodooPS2Controller.kext"), bus == InputBus::Ps2);
    }
}

#[test]
fn touchscreen_gpio_follows_the_bus_even_with_a_usb_keyboard() {
    use app_lib::domain::model::{InputBus, ProfileInput};

    let mut profile = fixture("kabyr_i58250u_s510ua");
    for bus in [Some(InputBus::I2c), Some(InputBus::Usb), Some(InputBus::Smbus), None] {
        profile.input = ProfileInput {
            keyboard_bus: InputBus::Usb, has_touchscreen: true, touchscreen_bus: bus, ..Default::default()
        };
        let plan = build(&profile, MacOsVersion::Ventura);
        let hid = plan.kexts.iter().any(|k| k.bundle == "VoodooI2CHID.kext" && k.enabled);
        assert_eq!(hid, bus != Some(InputBus::Smbus));
        assert_eq!(plan.ssdts.iter().any(|s| s.file_name == "SSDT-GPI0.aml"), bus == Some(InputBus::I2c));
        assert_eq!(plan.notes.iter().any(|n| n.title == "I2C input devices"), bus == Some(InputBus::I2c));
    }
}
