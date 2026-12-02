//! Opt-in checks against the actual host and pinned upstream downloads.

use std::path::{Path, PathBuf};

use app_lib::build::{self, progress::BuildProgress, BuildEnv};
use app_lib::domain::{
    model::{BuildOptions, HardwareProfile, MacOsVersion},
    planner, profile,
};
use app_lib::platform;
use app_lib::safety::disks;
use app_lib::services::http::Downloader;
use app_lib::tasks::cancellation::CancellationToken;

fn output_dir() -> PathBuf {
    let root = std::env::var_os("HOST_SMOKE_OUTPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("target/host-smoke"));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn save(name: &str, value: &impl serde::Serialize) {
    std::fs::write(
        output_dir().join(name),
        serde_json::to_vec_pretty(value).unwrap(),
    )
    .unwrap();
}

#[tokio::test]
#[ignore = "scans the real host and enumerates its disks"]
async fn scan_profile_and_system_disk_guard() {
    let root = output_dir();
    let detected = platform::scan(&root.join("acpi"), &CancellationToken::new())
        .await
        .unwrap();
    save("scan.json", &detected);
    assert!(!detected.cpu.name.trim().is_empty(), "CPU was not detected");
    assert!(
        detected.cpu.cores > 0,
        "physical core count was not detected"
    );
    let profile = profile::build_profile(&detected);
    save("profile.json", &profile);
    assert!(!profile.cpu.name.trim().is_empty());
    let report = app_lib::domain::compatibility::assess(&profile, None);
    save("compatibility.json", &report);
    let inventory = platform::list_disks().await.unwrap();
    save("disks.json", &inventory);
    for disk in inventory.iter().filter(|d| d.is_system_disk) {
        assert!(disks::is_blocked(disk));
        assert!(disk.blocked_reason.as_ref().is_some_and(|r| !r.is_empty()));
    }
    // Internal system disks are normally excluded entirely; a system booted
    // from external storage must instead be listed with a blocking reason.
    for device in system_devices().await {
        if let Some(disk) = inventory
            .iter()
            .find(|d| d.device_path.eq_ignore_ascii_case(&device))
        {
            assert!(
                disks::is_blocked(disk),
                "system disk is selectable: {disk:?}"
            );
        } else {
            assert_eq!(
                platform::disk_info(&device).await.unwrap_err().code,
                "DISK_NOT_FOUND"
            );
        }
    }
    eprintln!(
        "Host scan and disk guard passed; output: {}",
        root.display()
    );
}

async fn system_devices() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        let output = app_lib::services::process::powershell(
            "$ErrorActionPreference='Stop'; Get-Partition -DriveLetter $env:SystemDrive.Substring(0,1) | ForEach-Object { $_.DiskNumber }",
            std::time::Duration::from_secs(60)).await.unwrap().ensure_success("system disk lookup").unwrap();
        let devices: Vec<_> = output
            .stdout
            .lines()
            .filter_map(|s| s.trim().parse::<u32>().ok())
            .map(|n| format!(r"\\.\PhysicalDrive{n}"))
            .collect();
        assert!(!devices.is_empty(), "system disk lookup returned no disk");
        devices
    }
    #[cfg(target_os = "linux")]
    {
        let output = app_lib::services::process::run(
            "lsblk",
            &["-J", "-p", "-o", "NAME,TYPE,MOUNTPOINTS"],
            std::time::Duration::from_secs(30),
        )
        .await
        .unwrap()
        .ensure_success("system disk lookup")
        .unwrap();
        let json: serde_json::Value = serde_json::from_str(&output.stdout).unwrap();
        fn holds_root(v: &serde_json::Value) -> bool {
            v["mountpoints"]
                .as_array()
                .is_some_and(|m| m.iter().any(|p| p.as_str() == Some("/")))
                || v["children"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(holds_root))
        }
        let devices: Vec<_> = json["blockdevices"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| holds_root(v))
            .map(|v| v["name"].as_str().unwrap().to_string())
            .collect();
        assert!(
            !devices.is_empty(),
            "lsblk did not resolve the root filesystem: {json}"
        );
        devices
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        platform::list_disks()
            .await
            .unwrap()
            .into_iter()
            .filter(|d| d.is_system_disk)
            .map(|d| d.device_path)
            .collect()
    }
}

#[cfg(target_os = "windows")]
#[test]
#[ignore = "reads Windows firmware tables"]
fn windows_dsdt_dump() {
    let dir = output_dir().join("firmware-tables");
    let result = platform::windows::acpi_dump::dump(&dir);
    eprintln!(
        "ACPI tables: {:?}; warnings: {:?}",
        result.written, result.warnings
    );
    let dsdt = std::fs::read(dir.join("DSDT.aml")).expect("Windows must expose a DSDT");
    assert_eq!(&dsdt[..4], b"DSDT");
    assert!(dsdt.len() >= 36);
    assert_eq!(
        u32::from_le_bytes(dsdt[4..8].try_into().unwrap()) as usize,
        dsdt.len()
    );
    assert_eq!(dsdt.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)), 0);
}

#[tokio::test]
#[ignore = "downloads real EFI components and executes the host ocvalidate binary"]
async fn network_efi_build_and_ocvalidate() {
    let root = output_dir();
    let downloader = Downloader::new(root.join("cache")).unwrap();
    let cancel = CancellationToken::new();
    let progress = |p: BuildProgress| eprintln!("{p:?}");
    let env = BuildEnv {
        builds_dir: &root.join("builds"),
        work_dir: &root.join("work"),
        downloader: &downloader,
        cancel: &cancel,
        progress: &progress,
        keep_builds: 0,
    };
    // Hosted runners have virtual display adapters; build a known target PC
    // while the other test exercises their real hardware inventory.
    let haswell: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/haswell_i74790k_rx580.json")).unwrap();
    let x58: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/x58_xeon_x5670_rx580.json")).unwrap();
    let maxwell: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/xeon_e31230v3_gtx750ti.json")).unwrap();
    let optimus: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/coffee_i78750h_gtx1060_y530.json")).unwrap();
    let latitude: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/kabyr_i78650u_latitude7490.json")).unwrap();
    let x670e: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/ryzen_7950x_x670e_rx6950xt.json")).unwrap();
    let arrow: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/arrow_ultra9_285k_rx6800xt.json")).unwrap();
    let rtx: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/raptor_i713700kf_rtx4070.json")).unwrap();
    let zenbook: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/ryzen_6800u_zenbook.json")).unwrap();
    let iris_xe: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/tiger_i71165g7_xps9310.json")).unwrap();
    let vm: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/vm_kvm_ryzen5950x.json")).unwrap();
    let mut penryn: HardwareProfile =
        serde_json::from_str(include_str!("fixtures/profiles/penryn_q9550_hd4670.json")).unwrap();
    penryn.gpus = haswell
        .gpus
        .iter()
        .filter(|g| g.family == app_lib::domain::model::GpuFamily::AmdPolaris)
        .cloned()
        .collect();
    for (name, profile, target) in [
        ("haswell-monterey", &haswell, MacOsVersion::Monterey),
        ("kvm-picker", &vm, MacOsVersion::Ventura),
        ("x58-monterey", &x58, MacOsVersion::Monterey),
        ("x58-ventura", &x58, MacOsVersion::Ventura),
        ("penryn-mojave", &penryn, MacOsVersion::Mojave),
        ("maxwell-sequoia", &maxwell, MacOsVersion::Sequoia),
        ("latitude-ventura", &latitude, MacOsVersion::Ventura),
        ("latitude-ventura-mapped", &latitude, MacOsVersion::Ventura),
        ("mt7922-sonoma", &x670e, MacOsVersion::Sonoma),
        ("mt7922-tahoe", &x670e, MacOsVersion::Tahoe),
        ("be200-sequoia", &arrow, MacOsVersion::Sequoia),
        ("optimus-ventura", &optimus, MacOsVersion::Ventura),
        ("rtx4070-sequoia", &rtx, MacOsVersion::Sequoia),
        ("irisxe-sequoia", &iris_xe, MacOsVersion::Sequoia),
        ("rembrandt-tahoe", &zenbook, MacOsVersion::Tahoe),
    ] {
        let mut options = BuildOptions {
            usb_port_map: (name == "latitude-ventura-mapped").then(|| include_str!("fixtures/usb-port-map.plist").to_string()),
            target,
            ..BuildOptions::default()
        };
        if name == "kvm-picker" {
            options.picker = app_lib::domain::model::PickerStyle::Text;
            options.picker_timeout = Some(0);
        }
        let plan = planner::plan(profile, &options).unwrap();
        save(&format!("{name}-plan.json"), &plan);
        let result = build::run(&env, profile, &options, plan).await.unwrap();
        save(&format!("{name}-result.json"), &result);
        assert!(
            result.validation.ocvalidate_ran,
            "ocvalidate did not run: {name}"
        );
        assert!(result.validation.valid, "{name}: {:#?}", result.validation);
        assert!(Path::new(&result.config_plist_path).is_file());
        assert!(Path::new(&result.efi_path)
            .join("EFI/BOOT/BOOTx64.efi")
            .is_file());
        let radio = match name {
            "mt7922-sonoma" => Some(("SimpleMtkWlan.kext", "22.0.0", "23.99.99")),
            "mt7922-tahoe" => Some(("AirportMtkWlan.kext", "25.0.0", "25.99.99")),
            "be200-sequoia" => Some(("AirportItlwm-Sequoia-BE200.kext", "24.2.0", "24.99.99")),
            _ => None,
        };
        if let Some((bundle, min, max)) = radio {
            let config = plist::Value::from_file(&result.config_plist_path).unwrap();
            let kernel = config.as_dictionary().unwrap()["Kernel"].as_dictionary().unwrap();
            let driver = kernel["Add"].as_array().unwrap().iter().filter_map(|v| v.as_dictionary())
                .find(|e| e["BundlePath"].as_string() == Some(bundle)).unwrap();
            assert_eq!(driver["Enabled"].as_boolean(), Some(true));
            assert_eq!(driver["MinKernel"].as_string(), Some(min));
            assert_eq!(driver["MaxKernel"].as_string(), Some(max));
            let exe = driver["ExecutablePath"].as_string().unwrap();
            assert!(!exe.is_empty());
            assert!(Path::new(&result.efi_path).join("EFI/OC/Kexts").join(bundle).join(exe).is_file());
            if name == "mt7922-tahoe" {
                let entries = kernel["Add"].as_array().unwrap();
                let position = |bundle| entries.iter().position(|e| e.as_dictionary().is_some_and(|k|
                    k["BundlePath"].as_string() == Some(bundle) && k["Enabled"].as_boolean() == Some(true)));
                assert!(position("Lilu.kext").unwrap() < position("AirportMtkBtPatcher.kext").unwrap());
                assert!(position("AirportMtkBtFw.kext").is_some() && position("BlueToolFixup.kext").is_none());
            }
            if name.starts_with("mt7922") {
                assert_eq!(kernel["Quirks"].as_dictionary().unwrap()["DisableIoMapper"].as_boolean(), Some(true));
            }
        }
        if name == "latitude-ventura" {
            for bundle in ["AlpsHID.kext", "VoodooI2CHID.kext", "VoodooI2C.kext", "AirportItlwm.kext"] {
                let info = Path::new(&result.efi_path)
                    .join("EFI/OC/Kexts")
                    .join(bundle)
                    .join("Contents/Info.plist");
                assert!(info.is_file(), "{bundle} missing from the Latitude EFI");
            }
        }
        if name == "latitude-ventura-mapped" {
            let kexts = Path::new(&result.efi_path).join("EFI/OC/Kexts");
            assert!(!kexts.join("UTBDefault.kext").exists());
            let xml = std::fs::read(kexts.join("UTBMap.kext/Contents/Info.plist")).unwrap();
            assert_eq!(app_lib::domain::usb_map::inspect(&xml).unwrap().ports, 2);
            let config = plist::Value::from_file(&result.config_plist_path).unwrap();
            let kernel = config.as_dictionary().unwrap()["Kernel"].as_dictionary().unwrap();
            let entries = kernel["Add"].as_array().unwrap();
            let enabled: Vec<_> = entries.iter().map(|v| v.as_dictionary().unwrap())
                .filter(|e| e["Enabled"].as_boolean() == Some(true)).collect();
            let position = |bundle| enabled.iter().position(|e| e["BundlePath"].as_string() == Some(bundle)).unwrap();
            assert!(position("USBToolBox.kext") < position("UTBMap.kext"));
            assert_eq!(enabled[position("UTBMap.kext")]["ExecutablePath"].as_string(), Some(""));
        }
        if name == "rembrandt-tahoe" {
            let kexts = Path::new(&result.efi_path).join("EFI/OC/Kexts");
            assert!(kexts.join("RembrandtGPU.kext/Contents/MacOS/RembrandtGPU").is_file());
            assert!(!kexts.join("RBAMDFramebuffer.kext").exists());
            let config = plist::Value::from_file(&result.config_plist_path).unwrap();
            let add = config.as_dictionary().unwrap()["Kernel"].as_dictionary().unwrap()["Add"].as_array().unwrap();
            let entry = add.iter().filter_map(|v| v.as_dictionary())
                .find(|k| k["BundlePath"].as_string() == Some("RembrandtGPU.kext")).unwrap();
            assert_eq!(entry["Enabled"].as_boolean(), Some(false));
            assert_eq!(entry["MinKernel"].as_string(), Some("25.0.0"));
        }
        if matches!(name, "rtx4070-sequoia" | "irisxe-sequoia") {
            let efi = Path::new(&result.efi_path).join("EFI/OC");
            assert!(result.plan.external_graphics.is_some());
            assert!(!efi.join("Kexts/WhateverGreen.kext").exists());
            assert!(!efi.join("Kexts/NVRM.kext").exists());
            if name == "irisxe-sequoia" {
                assert!(efi.join("ACPI/SSDT-PNLF.aml").is_file());
            }
        }
        eprintln!("EFI build passed ({name}): {}", result.efi_path);
    }
}

#[cfg(any(target_os = "linux", windows))]
use app_lib::safety::payload::{self, EfiPayload, PayloadFile, RecoveryPayload};

#[cfg(windows)]
use app_lib::safety::payload::TargetReport;

#[cfg(windows)]
async fn volume_report(root: &Path, efi: &EfiPayload, recovery: &RecoveryPayload, copy: bool) -> Result<TargetReport, app_lib::error::AppError> {
    if copy {
        payload::copy_payload(root, efi, Some(recovery), &|_, _, _| {}).await?;
    }
    payload::read_target(root, efi, Some(recovery)).await
}

#[cfg(any(target_os = "linux", windows))]
fn installer_payload(source: &Path) -> Result<(EfiPayload, RecoveryPayload), app_lib::error::AppError> {
    use sha2::{Digest, Sha256};
    use app_lib::error::AppError;

    for name in payload::EFI_REQUIRED {
        let path = source.join(name);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, b"payload")?;
    }
    std::fs::write(source.join("EFI/OC/._config.plist"), b"metadata")?;
    std::fs::write(source.join("EFI/OC/test's file.aml"), b"aml")?;
    let efi = payload::inspect_efi(source)?;
    let dir = source.join(payload::RECOVERY_DIR_NAME);
    std::fs::create_dir(&dir)?;
    let file = |name: &str, content: &[u8]| -> Result<PayloadFile, AppError> {
        let path = dir.join(name);
        std::fs::write(&path, content)?;
        Ok(PayloadFile {
            rel: format!("{}/{name}", payload::RECOVERY_DIR_NAME),
            source: path, size: content.len() as u64, sha256: Some(format!("{:x}", Sha256::digest(content))),
        })
    };
    let recovery = RecoveryPayload {
        dmg: file("BaseSystem.dmg", b"image")?, chunklist: file("BaseSystem.chunklist", b"chunks")?,
        dir, version: "test".into(), product: String::new(), binding: String::new(),
    };
    Ok((efi, recovery))
}

#[cfg(windows)]
async fn check_installer_volume(source: &Path, volume: &Path) -> Result<(), app_lib::error::AppError> {
    use app_lib::error::AppError;

    let (efi, recovery) = installer_payload(source)?;
    let read = volume_report(volume, &efi, &recovery, true).await?;
    payload::verify_target(&efi, Some(&recovery), &read)?;
    if volume.join("EFI/OC/._config.plist").exists() {
        return Err(AppError::new("SMOKE_FAILED", "Copied an excluded metadata file"));
    }
    let dmg = volume.join(&recovery.dmg.rel);
    std::fs::write(&dmg, b"IMAGE")?;
    let damaged = volume_report(volume, &efi, &recovery, false).await?;
    match payload::verify_target(&efi, Some(&recovery), &damaged) {
        Err(error) if error.code == "VERIFY_FAILED" && error.message.contains("BaseSystem.dmg") => Ok(()),
        _ => Err(AppError::new("SMOKE_FAILED", "Damaged recovery image passed readback")),
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "partitions a temporary loop device with sudo"]
fn checks_gpt_installer_on_a_loop_device() {
    use app_lib::safety::flash_plan::LinuxPayloadScript;
    use std::os::unix::fs::DirBuilderExt;
    use std::process::Command;

    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    std::fs::create_dir(dir.join("mount")).unwrap();
    let (efi, recovery) = installer_payload(&dir.join("source")).unwrap();
    let steps = LinuxPayloadScript::new(&efi, Some(&recovery)).unwrap();
    std::fs::write(dir.join("copy.sh"), steps.copy).unwrap();
    std::fs::write(dir.join("read.sh"), steps.readback).unwrap();
    let project = Path::new(env!("CARGO_MANIFEST_DIR"));
    for tool in ["sgdisk", "sfdisk", "parted"] {
        let output = Command::new("sudo").args(["-n", "sh"])
            .arg(project.join("tests/host_smoke/loop-volume.sh")).arg(&dir).arg(tool)
            .arg(project.join("src/safety/linux_partition.sh")).output().unwrap();
        assert!(output.status.success(), "{tool}: {}", String::from_utf8_lossy(&output.stderr));
        let stdout = String::from_utf8(output.stdout).unwrap();
        let (intact, damaged) = stdout.split_once("DAMAGED\n").unwrap();
        payload::verify_target(&efi, Some(&recovery), &payload::parse_script_report(intact)).unwrap();
        let err = payload::verify_target(&efi, Some(&recovery), &payload::parse_script_report(damaged)).unwrap_err();
        assert_eq!(err.code, "VERIFY_FAILED");
        assert!(err.message.contains("BaseSystem.dmg"));
        eprintln!("Verified {tool} GPT, FAT32 and installer readback");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "erases a temporary virtual disk and checks the installer on its FAT32 volume"]
async fn writes_installer_on_a_temporary_vhd() {
    use app_lib::error::AppError;
    use app_lib::safety::flash_plan::{
        diskpart_flash_script, format_volume_ps, parse_diskpart_result, parse_format_volume_result,
        parse_partition_number, parse_volume_root, windows_diskpart_ps, windows_partition_query_ps,
        windows_partition_sizes, windows_volume_query_ps, DiskpartResult, FormatVolumeResult, WindowsIdentity,
    };
    use app_lib::services::process::{powershell, ps_quote};
    use std::time::Duration;

    #[derive(serde::Deserialize)]
    struct TestDisk {
        number: u32,
        serial: String,
        model: String,
        bus: String,
    }

    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let image = dir.join("installer-test.vhd");
    let script = dir.join("create.txt");
    std::fs::write(&script, format!("create vdisk file=\"{}\" maximum=1024 type=expandable\r\nexit\r\n", image.display())).unwrap();
    let image = ps_quote(&image.to_string_lossy());
    let timeout = Duration::from_secs(120);
    let setup = format!(
        "$ErrorActionPreference='Stop'\n\
         $null = & diskpart.exe /s {script}\n\
         if ($LASTEXITCODE -ne 0) {{ throw 'VHD creation failed' }}\n\
         $disk = Mount-DiskImage -ImagePath {image} -PassThru | Get-Disk\n\
         if ($disk.IsBoot -or $disk.IsSystem -or $disk.Size -ne 1GB) {{ throw 'Unexpected test disk' }}\n\
         Initialize-Disk -InputObject $disk -PartitionStyle GPT\n\
         $null = New-Partition -DiskNumber $disk.Number -Size 128MB\n\
         $null = New-Partition -DiskNumber $disk.Number -Size 128MB\n\
         @{{ number=$disk.Number; serial=[string]$disk.SerialNumber; model=[string]$disk.FriendlyName; bus=[string]$disk.BusType }} | ConvertTo-Json -Compress",
        script = ps_quote(&script.to_string_lossy()),
    );
    let result = async {
        let output = powershell(&setup, timeout).await?.ensure_success("Creating test VHD")?;
        let device: TestDisk = serde_json::from_str(output.stdout.trim())?;
        let disk = device.number;
        let identity = WindowsIdentity {
            size_bytes: 1 << 30,
            serial: Some(&device.serial), model: Some(&device.model), transport: Some(&device.bus),
        };
        let image_guard = format!(
            "$ErrorActionPreference='Stop'\n\
             $testDisk = Get-DiskImage -ImagePath {image} | Get-Disk\n\
             if ($testDisk.Number -ne {disk} -or $testDisk.Size -ne 1GB -or $testDisk.IsBoot -or $testDisk.IsSystem) {{ throw 'Test disk changed' }}\n"
        );
        let size = windows_partition_sizes(identity.size_bytes)[0];
        let partitioner = windows_diskpart_ps(disk, &diskpart_flash_script(disk, size)?, Some(&identity));
        let output = powershell(&format!("{image_guard}{partitioner}"), timeout).await?.ensure_success("Partitioning test VHD")?;
        match parse_diskpart_result(&output.stdout) {
            DiskpartResult::Finished { exit_code: 0, .. } => {}
            other => return Err(AppError::new("VHD_PARTITION", format!("{other:?}"))),
        }
        let query = windows_partition_query_ps(disk);
        let output = powershell(&format!("{image_guard}{query}"), timeout).await?.ensure_success("Finding new partition")?;
        let partition = parse_partition_number(&output.stdout)
            .ok_or_else(|| AppError::new("VHD_PARTITION", output.summary()))?;
        let formatter = format_volume_ps(disk, partition, "OPENCORE", &identity)?;
        let output = powershell(&format!("{image_guard}{formatter}"), timeout).await?.ensure_success("Formatting test VHD")?;
        let formatted = parse_format_volume_result(&output.stdout);
        if formatted != FormatVolumeResult::Ok {
            return Err(AppError::new("VHD_FORMAT", format!("{formatted:?}")));
        }
        let query = windows_volume_query_ps(disk, partition);
        let basic = app_lib::safety::disks::windows::BASIC_DATA_GPT_TYPE;
        let check = format!(
            "{image_guard}$data = @(Get-Partition -DiskNumber {disk} | Where-Object {{ $_.GptType -eq '{basic}' }})\n\
             if ($data.Count -ne 1 -or $data[0].Size -ne {size}MB) {{ throw 'Unexpected test layout' }}\n\
             $v = $data[0] | Get-Volume\n\
             if ($v.FileSystem -ne 'FAT32' -or $v.FileSystemLabel -ne 'OPENCORE') {{ throw 'Unexpected test volume' }}\n\
             {query}"
        );
        let output = powershell(&check, timeout).await?.ensure_success("Checking new FAT32 volume")?;
        let root = parse_volume_root(&output.stdout).ok_or_else(|| AppError::new("VHD_MOUNT", output.summary()))?;
        check_installer_volume(&dir.join("source"), Path::new(&root)).await
    }.await;
    let cleanup = format!("if ((Get-DiskImage -ImagePath {image} -ErrorAction SilentlyContinue).Attached) {{ Dismount-DiskImage -ImagePath {image} -ErrorAction Stop }}");
    powershell(&cleanup, timeout).await.unwrap().ensure_success("Unmounting test VHD").unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    result.unwrap();
}
