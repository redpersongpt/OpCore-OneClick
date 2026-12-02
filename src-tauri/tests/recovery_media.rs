//! Write a real Apple recovery image to a disposable installer and verify it after remounting.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::path::{Path, PathBuf};
use std::process::Command;

use app_lib::commands::recovery::{fetch_recovery, FetchOptions, RecoveryClient};
use app_lib::contracts::BuildResult;
use app_lib::domain::model::MacOsVersion;
use app_lib::safety::chunklist::{self, Chunklist};
use app_lib::safety::payload::{self, EfiPayload, RecoveryPayload};
use app_lib::tasks::cancellation::CancellationToken;

fn checked(command: &mut Command) -> Vec<u8> {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{command:?}: {}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

#[cfg(target_os = "macos")]
struct Mounted(PathBuf);

#[cfg(target_os = "macos")]
impl Mounted {
    fn attach(image: &Path, mount: &Path, readonly: bool) -> Self {
        let mut command = Command::new("hdiutil");
        command.args(["attach", "-nobrowse", "-owners", "off"]);
        if readonly {
            command.arg("-readonly");
        }
        checked(command.arg("-mountpoint").arg(mount).arg(image));
        Self(mount.to_owned())
    }
}

#[cfg(target_os = "macos")]
impl Drop for Mounted {
    fn drop(&mut self) {
        if let Err(error) = Command::new("hdiutil").arg("detach").arg(&self.0).output().and_then(|output| {
            if output.status.success() { Ok(()) } else { Err(std::io::Error::other(String::from_utf8_lossy(&output.stderr))) }
        }) {
            eprintln!("Could not detach {}: {error}", self.0.display());
        }
    }
}

#[cfg(target_os = "macos")]
async fn check_image(scratch: &Path, efi: &EfiPayload, recovery: &RecoveryPayload, bytes: u64) {
    let image = scratch.join("installer.dmg");
    let mount = scratch.join("installer");
    std::fs::create_dir(&mount).unwrap();
    let size = format!("{}m", bytes.div_ceil(1 << 20));
    checked(Command::new("hdiutil").args(["create", "-size", &size, "-layout", "GPTSPUD", "-fs", "MS-DOS FAT32",
        "-volname", "OPENCORE"]).arg(&image));
    {
        let _mounted = Mounted::attach(&image, &mount, false);
        payload::copy_payload(&mount, efi, Some(recovery), &|_, _, _| {}).await.unwrap();
    }
    let _mounted = Mounted::attach(&image, &mount, true);
    let volume = checked(Command::new("diskutil").args(["info", "-plist"]).arg(&mount));
    let info = plist::Value::from_reader(std::io::Cursor::new(volume)).unwrap();
    let dict = info.as_dictionary().unwrap();
    assert_eq!(dict["FilesystemName"].as_string(), Some("MS-DOS FAT32"));
    assert_eq!(dict["WritableVolume"].as_boolean(), Some(false));
    let files: Vec<_> = std::fs::read_dir(mount.join(payload::RECOVERY_DIR_NAME)).unwrap()
        .map(|e| e.unwrap().file_name()).collect();
    eprintln!("Recovery directory after remount: {files:?}");
    let read = payload::read_target(&mount, efi, Some(recovery)).await.unwrap();
    payload::verify_target(efi, Some(recovery), &read).unwrap();

    let system = scratch.join("system");
    std::fs::create_dir(&system).unwrap();
    let _system = Mounted::attach(&mount.join(&recovery.dmg.rel), &system, true);
    let core = system.join("System/Library/CoreServices");
    assert!(core.join("boot.efi").is_file());
    let plist = plist::Value::from_file(core.join("SystemVersion.plist")).unwrap();
    let values = plist.as_dictionary().unwrap();
    let version = values["ProductVersion"].as_string().unwrap();
    assert!(version.starts_with("13."), "{version}");
    eprintln!("Mounted Apple's signed Recovery {version}, build {}", values["ProductBuildVersion"].as_string().unwrap());
}

#[cfg(target_os = "linux")]
async fn check_image(scratch: &Path, efi: &EfiPayload, recovery: &RecoveryPayload, bytes: u64) {
    use app_lib::safety::flash_plan::LinuxPayloadScript;
    let scripts = LinuxPayloadScript::new(efi, Some(recovery)).unwrap();
    std::fs::create_dir(scratch.join("mount")).unwrap();
    std::fs::write(scratch.join("copy.sh"), scripts.copy).unwrap();
    std::fs::write(scratch.join("read.sh"), scripts.readback).unwrap();
    let project = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = checked(Command::new("sudo").args(["-n", "sh"]).arg(project.join("tests/host_smoke/loop-volume.sh"))
        .arg(scratch).arg("sgdisk").arg(project.join("src/safety/linux_partition.sh")).arg(bytes.to_string()));
    let read = payload::parse_script_report(std::str::from_utf8(&output).unwrap());
    payload::verify_target(efi, Some(recovery), &read).unwrap();
    // The next workflow step boots this same image. Apple files stay out of the uploaded artifacts.
    std::fs::rename(scratch.join("sgdisk.img"), scratch.parent().unwrap().join("recovery-installer.img")).unwrap();
}

#[tokio::test]
#[ignore = "writes a disposable GPT image with Apple Recovery; run after the network EFI smoke test"]
async fn signed_recovery_installer() {
    let root = PathBuf::from(std::env::var_os("HOST_SMOKE_OUTPUT").expect("Set HOST_SMOKE_OUTPUT to the EFI smoke output"));
    let build: BuildResult = serde_json::from_slice(&std::fs::read(root.join("kvm-picker-result.json")).unwrap()).unwrap();
    assert!(build.validation.valid && build.validation.ocvalidate_ran);
    assert_eq!(build.target, MacOsVersion::Ventura);
    let efi = payload::inspect_efi(Path::new(&build.efi_path)).unwrap();
    let scratch = tempfile::Builder::new().prefix("recovery-media-").tempdir_in(&root).unwrap();
    let cached = match std::env::var_os("OPCORE_RECOVERY_DIR") {
        Some(path) => PathBuf::from(path),
        None => {
            let dir = scratch.path().join("apple");
            let mut client = RecoveryClient::new(FetchOptions::apple()).unwrap();
            fetch_recovery(&mut client, build.target, &dir, &mut |_| {}, &CancellationToken::new()).await.unwrap();
            dir
        }
    };
    let recovery = payload::inspect_recovery(&cached).unwrap();
    assert_eq!(recovery.version, build.target.id());
    let list = Chunklist::parse(&std::fs::read(&recovery.chunklist.source).unwrap()).unwrap();
    list.verify_signature().unwrap();
    let digest = chunklist::verified_sha256(&recovery.dmg.source, &list, &|_| Ok(())).unwrap();
    assert_eq!(recovery.dmg.sha256.as_ref(), Some(&digest));
    let volume_bytes = payload::required_capacity(&efi, Some(&recovery));
    let bytes = app_lib::safety::flash_plan::minimum_disk_bytes(volume_bytes).unwrap().div_ceil(1 << 20) * (1 << 20);
    check_image(scratch.path(), &efi, &recovery, bytes).await;
    let evidence = serde_json::json!({
        "product": recovery.product, "dmgBytes": recovery.dmg.size, "sha256": digest,
        "efiFiles": efi.files.len(), "efiTreeSha256": efi.tree_hash, "imageBytes": bytes,
    });
    std::fs::write(root.join("recovery-readback.json"), serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
    eprintln!("Verified installer after read-only remount: {evidence}");
}
