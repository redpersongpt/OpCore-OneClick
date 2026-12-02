//! Destructive scripts and progress mapping for writing the USB drive:
//! diskpart scripts (Windows), the single elevated shell script (Linux),
//! partition sizing and the overall progress of each flash phase.

use std::path::Path;

use crate::error::AppError;
use crate::safety::device_path::{validate_fat_label, validate_linux_disk};
use crate::services::process::{ps_quote, sh_quote};

/// Volume label of the USB partition.
pub const VOLUME_LABEL: &str = "OPENCORE";

/// `format fs=fat32` refuses volumes over 32 GB, so the partition is capped.
pub const WINDOWS_FAT32_MAX_MB: u64 = 32_000;
/// Room for the GPT, the MSR partition on fixed disks and rounding.
pub const PARTITION_HEADROOM_MB: u64 = 256;
const MIB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashPhase {
    Prepare,
    Partition,
    Format,
    CopyEfi,
    CopyRecovery,
    Verify,
    Complete,
}

impl FlashPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            FlashPhase::Prepare => "prepare",
            FlashPhase::Partition => "partition",
            FlashPhase::Format => "format",
            FlashPhase::CopyEfi => "copy-efi",
            FlashPhase::CopyRecovery => "copy-recovery",
            FlashPhase::Verify => "verify",
            FlashPhase::Complete => "complete",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.trim() {
            "prepare" => FlashPhase::Prepare,
            "partition" => FlashPhase::Partition,
            "format" => FlashPhase::Format,
            "copy-efi" => FlashPhase::CopyEfi,
            "copy-recovery" => FlashPhase::CopyRecovery,
            "verify" => FlashPhase::Verify,
            "complete" => FlashPhase::Complete,
            _ => return None,
        })
    }

    /// Share of the overall progress bar: (start, end).
    fn range(self, with_recovery: bool) -> (f64, f64) {
        match (self, with_recovery) {
            (FlashPhase::Prepare, true) => (0.0, 0.03),
            (FlashPhase::Partition, true) => (0.03, 0.08),
            (FlashPhase::Format, true) => (0.08, 0.12),
            (FlashPhase::CopyEfi, true) => (0.12, 0.20),
            (FlashPhase::CopyRecovery, true) => (0.20, 0.92),
            (FlashPhase::Verify, true) => (0.92, 0.99),
            (FlashPhase::Prepare, false) => (0.0, 0.05),
            (FlashPhase::Partition, false) => (0.05, 0.20),
            (FlashPhase::Format, false) => (0.20, 0.35),
            (FlashPhase::CopyEfi, false) => (0.35, 0.85),
            (FlashPhase::CopyRecovery, false) => (0.85, 0.85),
            (FlashPhase::Verify, false) => (0.85, 0.99),
            (FlashPhase::Complete, _) => (1.0, 1.0),
        }
    }

    /// Overall progress for `fraction` (0..1) of this phase.
    pub fn overall(self, fraction: f64, with_recovery: bool) -> f64 {
        let (start, end) = self.range(with_recovery);
        start + (end - start) * fraction.clamp(0.0, 1.0)
    }
}

/// Minimum raw disk size for the volume the platform writer will create.
pub fn minimum_disk_bytes(volume_bytes: u64) -> Result<u64, AppError> {
    minimum_for(std::env::consts::OS, volume_bytes)
}

fn minimum_for(os: &str, volume_bytes: u64) -> Result<u64, AppError> {
    match os {
        "windows" if volume_bytes > WINDOWS_FAT32_MAX_MB * MIB => Err(AppError::new(
            "PAYLOAD_TOO_LARGE", "The installer exceeds the largest FAT32 volume this Windows writer can create",
        )),
        "windows" => Ok((volume_bytes.div_ceil(MIB) + PARTITION_HEADROOM_MB) * MIB),
        // diskutil creates a separate EFI partition ahead of the FAT32 data volume.
        "macos" => Ok(volume_bytes.saturating_add(210 * MIB)),
        // The first partition is aligned to 1 MiB and the backup GPT occupies the end.
        "linux" => Ok(volume_bytes.saturating_add(2 * MIB)),
        _ => Err(AppError::new("UNSUPPORTED_PLATFORM", "USB writing is unavailable on this operating system")),
    }
}

pub fn check_disk_capacity(disk_bytes: u64, volume_bytes: u64) -> Result<(), AppError> {
    let minimum = minimum_disk_bytes(volume_bytes)?;
    if disk_bytes < minimum {
        return Err(AppError::new("DISK_TOO_SMALL", format!(
            "This installer needs a drive of at least {} MiB; the selected drive has {} MiB",
            minimum.div_ceil(MIB), disk_bytes / MIB,
        )).recoverable());
    }
    Ok(())
}

/// Partition sizes (MiB) to try on Windows, largest first: the disk minus
/// headroom, capped at [`WINDOWS_FAT32_MAX_MB`]; smaller fallbacks are used
/// when Windows still refuses to format the volume as FAT32.
pub fn windows_partition_sizes(disk_bytes: u64) -> Vec<u64> {
    let usable = (disk_bytes / MIB).saturating_sub(PARTITION_HEADROOM_MB);
    if usable == 0 {
        return Vec::new();
    }
    let first = usable.min(WINDOWS_FAT32_MAX_MB);
    let mut sizes = vec![first];
    sizes.extend([16_000u64, 8_000].into_iter().filter(|fallback| *fallback < first));
    sizes
}

/// Bytes available on a partition of `size_mb` MiB.
pub fn partition_capacity(size_mb: u64) -> u64 {
    size_mb * MIB
}

/// One diskpart run: wipe the disk, convert it to GPT (tolerated when the
/// disk already is GPT), create one Basic Data partition of `size_mb` MiB and
/// assign it. Formatting happens in a second step with `Format-Volume`:
/// diskpart's `format` needs volume focus, which a fresh partition does not
/// have even after `select partition` (see the 2.5.6/6.0.1 fixes).
pub fn diskpart_flash_script(disk: u32, size_mb: u64) -> Result<String, AppError> {
    Ok([
        format!("select disk {disk}"),
        "attributes disk clear readonly noerr".to_string(),
        "online disk noerr".to_string(),
        "clean".to_string(),
        "convert gpt noerr".to_string(),
        format!("create partition primary size={size_mb}"),
        "assign noerr".to_string(),
        "exit".to_string(),
        String::new(),
    ]
    .join("\r\n"))
}

/// Ask the Virtual Disk Service to re-read the disks after a failure.
pub fn diskpart_rescan_script() -> String {
    "rescan\r\nexit\r\n".to_string()
}

/// "Virtual Disk Service" and device-busy failures are often transient.
pub fn diskpart_error_is_transient(output: &str, exit_code: i32) -> bool {
    let lower = output.to_lowercase();
    exit_code == 4
        || lower.contains("virtual disk service")
        || lower.contains("device is not ready")
        || lower.contains("not up to date")
        || lower.contains("access is denied")
}

/// The FAT32 volume was too large for Windows' formatter.
pub fn diskpart_error_is_size(output: &str) -> bool {
    let lower = output.to_lowercase();
    lower.contains("too big") || lower.contains("too large")
}

/// What the disk must still look like right before diskpart runs.
#[derive(Debug, Clone)]
pub struct WindowsIdentity<'a> {
    pub size_bytes: u64,
    pub serial: Option<&'a str>,
    pub model: Option<&'a str>,
    pub transport: Option<&'a str>,
}

fn windows_identity_check(disk: u32, identity: &WindowsIdentity<'_>) -> String {
    let serial = identity.serial.map(|s| s.trim()).unwrap_or("");
    format!(
        "$d = Get-Disk -Number {disk} -ErrorAction SilentlyContinue\n\
         if ($null -eq $d) {{ Write-Output 'IDENTITY:changed'; exit 0 }}\n\
         $serial = ([string]$d.SerialNumber).Trim()\n\
         $model = ([string]$d.FriendlyName).Trim()\n\
         if (-not $model) {{ $model = ([string]$d.Model).Trim() }}\n\
         if (({model} -and $model -ne {model}) -or ({bus} -and ([string]$d.BusType) -ne {bus})) {{ Write-Output 'IDENTITY:changed'; exit 0 }}\n\
         $expectedSerial = {serial}\n\
         if ([uint64]$d.Size -ne {size} -or $d.IsBoot -or $d.IsSystem -or ($expectedSerial -ne '' -and $serial -ne $expectedSerial)) {{ Write-Output 'IDENTITY:changed'; exit 0 }}\n",
        model = ps_quote(identity.model.unwrap_or("").trim()),
        bus = ps_quote(identity.transport.unwrap_or("").trim()),
        serial = ps_quote(serial),
        size = identity.size_bytes,
    )
}

/// PowerShell that (optionally) re-checks the disk identity and then runs a
/// diskpart script, decoding diskpart's OEM-code-page output correctly.
/// Prints `IDENTITY:changed` or the diskpart output followed by
/// `DISKPART-EXIT:<code>`.
pub fn windows_diskpart_ps(disk: u32, script: &str, identity: Option<&WindowsIdentity<'_>>) -> String {
    let lines: Vec<String> = script.lines().filter(|l| !l.trim().is_empty()).map(ps_quote).collect();
    let check = identity.map(|id| windows_identity_check(disk, id)).unwrap_or_default();
    format!(
        "{check}$file = Join-Path ([IO.Path]::GetTempPath()) ('opcore-' + [guid]::NewGuid().ToString('N') + '.txt')\n\
         [IO.File]::WriteAllLines($file, [string[]]@({lines}))\n\
         $previous = [Console]::OutputEncoding\n\
         try {{ [Console]::OutputEncoding = [Text.Encoding]::GetEncoding([Globalization.CultureInfo]::CurrentCulture.TextInfo.OEMCodePage) }} catch {{}}\n\
         $ErrorActionPreference = 'Continue'\n\
         $out = & \"$env:SystemRoot\\System32\\diskpart.exe\" /s $file 2>&1 | Out-String\n\
         $code = $LASTEXITCODE\n\
         try {{ [Console]::OutputEncoding = $previous }} catch {{}}\n\
         Remove-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue\n\
         Write-Output $out\n\
         Write-Output ('DISKPART-EXIT:' + $code)\n",
        lines = lines.join(","),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskpartResult {
    IdentityChanged,
    Finished { exit_code: i32, output: String },
}

pub fn parse_diskpart_result(stdout: &str) -> DiskpartResult {
    if stdout.lines().any(|l| l.trim() == "IDENTITY:changed") {
        return DiskpartResult::IdentityChanged;
    }
    let exit_code = stdout
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("DISKPART-EXIT:"))
        .and_then(|c| c.trim().parse().ok())
        .unwrap_or(-1);
    let output = stdout.lines().filter(|l| !l.trim().starts_with("DISKPART-EXIT:")).collect::<Vec<_>>().join("\n");
    DiskpartResult::Finished { exit_code, output: output.trim().to_string() }
}

/// PowerShell that formats the Basic Data partition of `disk` as FAT32 with
/// the Storage cmdlet. Unlike diskpart's `format`, this does not depend on the
/// volume focus of a newly created partition.
/// Prints `FORMAT_VOLUME_OK` or `FORMAT_VOLUME_FAILED: <message>`.
pub fn format_volume_ps(disk: u32, partition: u32, label: &str, identity: &WindowsIdentity<'_>) -> Result<String, AppError> {
    let label = validate_fat_label(label)?;
    Ok(format!(
        "{check}$p = @(Get-Partition -DiskNumber {disk} -PartitionNumber {partition} -ErrorAction SilentlyContinue)\n\
         if ($p.Count -eq 0) {{ Write-Output 'FORMAT_VOLUME_FAILED: partition not found'; exit 0 }}\n\
         if (([string]$p[0].GptType).ToLower() -ne '{basic}') {{ Write-Output 'IDENTITY:changed'; exit 0 }}\n\
         $v = @($p[0] | Get-Volume -ErrorAction SilentlyContinue)\n\
         if ($v.Count -eq 0) {{ Write-Output 'FORMAT_VOLUME_FAILED: volume not found'; exit 0 }}\n\
         try {{ $v[0] | Format-Volume -FileSystem FAT32 -NewFileSystemLabel {label} -Confirm:$false -Force -ErrorAction Stop | Out-Null; Write-Output 'FORMAT_VOLUME_OK' }}\n\
         catch {{ Write-Output ('FORMAT_VOLUME_FAILED: ' + $_.Exception.Message) }}\n",
        check = windows_identity_check(disk, identity),
        basic = crate::safety::disks::windows::BASIC_DATA_GPT_TYPE,
        label = ps_quote(label),
    ))
}

/// A volume that is still appearing or held by Explorer is often retryable.
pub fn format_error_is_transient(output: &str) -> bool {
    let lower = output.to_lowercase();
    lower.contains("being used by another process")
        || lower.contains("access is denied")
        || lower.contains("not found")
        || lower.contains("not ready")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatVolumeResult {
    Ok,
    IdentityChanged,
    Failed(String),
}

pub fn parse_format_volume_result(stdout: &str) -> FormatVolumeResult {
    for line in stdout.lines() {
        let line = line.trim();
        if line == "IDENTITY:changed" {
            return FormatVolumeResult::IdentityChanged;
        }
        if line == "FORMAT_VOLUME_OK" {
            return FormatVolumeResult::Ok;
        }
        if let Some(message) = line.strip_prefix("FORMAT_VOLUME_FAILED:") {
            return FormatVolumeResult::Failed(message.trim().to_string());
        }
    }
    FormatVolumeResult::Failed(format!("unexpected formatter output: {}", stdout.trim()))
}

/// PowerShell printing `PARTITION:<n>` for the first Basic Data partition.
pub fn windows_partition_query_ps(disk: u32) -> String {
    format!(
        "Update-Disk -Number {disk} -ErrorAction SilentlyContinue\n\
         $p = @(Get-Partition -DiskNumber {disk} -ErrorAction SilentlyContinue | Where-Object {{ ([string]$_.GptType).ToLower() -eq '{basic}' }} | Sort-Object Offset)\n\
         if ($p.Count -gt 0) {{ Write-Output ('PARTITION:' + $p[0].PartitionNumber) }} else {{ Write-Output 'PARTITION:none' }}\n",
        basic = crate::safety::disks::windows::BASIC_DATA_GPT_TYPE,
    )
}

pub fn parse_partition_number(stdout: &str) -> Option<u32> {
    stdout.lines().find_map(|l| l.trim().strip_prefix("PARTITION:")).and_then(|n| n.trim().parse().ok())
}

/// PowerShell printing the drive letter and access paths of a partition as JSON.
pub fn windows_volume_query_ps(disk: u32, partition: u32) -> String {
    format!(
        "Update-Disk -Number {disk} -ErrorAction SilentlyContinue\n\
         $part = Get-Partition -DiskNumber {disk} -PartitionNumber {partition} -ErrorAction Stop\n\
         $letter = [string]$part.DriveLetter\n\
         if ($letter -notmatch '^[A-Za-z]$') {{ $letter = '' }}\n\
         [pscustomobject]@{{ Letter = $letter; Paths = @($part.AccessPaths | Where-Object {{ $_ }}) }} | ConvertTo-Json -Compress\n"
    )
}

/// Root of the new volume: `E:\`, or the `\\?\Volume{…}\` path when no
/// letter was assigned.
pub fn parse_volume_root(stdout: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    if let Some(letter) = value.get("Letter").and_then(|l| l.as_str()).and_then(|l| l.chars().next()) {
        if letter.is_ascii_alphabetic() {
            return Some(format!("{}:\\", letter.to_ascii_uppercase()));
        }
    }
    let paths: Vec<String> = match value.get("Paths") {
        Some(serde_json::Value::Array(list)) => list.iter().filter_map(|p| p.as_str().map(str::to_string)).collect(),
        Some(serde_json::Value::String(single)) => vec![single.clone()],
        _ => Vec::new(),
    };
    paths.into_iter().find(|p| p.starts_with(r"\\?\Volume{")).map(|p| if p.ends_with('\\') { p } else { format!("{p}\\") })
}

/// Inputs of the Linux flash script.
#[derive(Debug, Clone)]
pub struct LinuxFlashScript<'a> {
    pub device: &'a str,
    pub expected_size: u64,
    pub expected_serial: Option<&'a str>,
    pub payload: LinuxPayloadScript,
    pub mount_dir: &'a Path,
    pub owner_uid: u32,
    pub owner_gid: u32,
    pub label: &'a str,
}

/// Commands for copying and reading back an inspected payload on a mounted FAT volume.
#[derive(Debug, Clone)]
pub struct LinuxPayloadScript {
    preflight: String,
    pub copy: String,
    pub readback: String,
}

impl LinuxPayloadScript {
    pub fn new(efi: &super::payload::EfiPayload, recovery: Option<&super::payload::RecoveryPayload>) -> Result<Self, AppError> {
        use super::payload::{fat_name_allowed, RECOVERY_DIR_NAME};

        let efi_paths = efi.dirs.iter().chain(efi.files.iter().map(|file| &file.rel));
        for rel in efi_paths {
            let mut parts = rel.split('/');
            if parts.next() != Some("EFI") || !parts.all(fat_name_allowed) {
                return Err(AppError::new("INVALID_PAYLOAD", format!("Unexpected EFI path {rel}")));
            }
        }
        if let Some(payload) = recovery {
            for file in payload.files() {
                if !file.rel.split_once('/').is_some_and(|(dir, name)| dir == RECOVERY_DIR_NAME && fat_name_allowed(name)) {
                    return Err(AppError::new("INVALID_PAYLOAD", format!("Unexpected recovery path {}", file.rel)));
                }
            }
        }

        let mut preflight = String::new();
        let mut copy = String::from("step copy-efi\n");
        for dir in &efi.dirs {
            let rel = sh_quote(dir);
            copy.push_str(&format!("mkdir -p -- \"$MNT\"/{rel} || fail COPY_FAILED {rel}\n"));
        }
        let mut readback = String::from(r#"report_file() {
  [ -f "$MNT/$1" ] || return 0
  size=$(stat -c %s -- "$MNT/$1") || fail VERIFY_FAILED "$1"
  digest=$(sha256sum < "$MNT/$1") || fail VERIFY_FAILED "$1"
  printf 'SIZE %s %s\nHASH %s %s\n' "$size" "$1" "${digest%% *}" "$1"
}
"#);
        for dir in &efi.dirs {
            let rel = sh_quote(dir);
            readback.push_str(&format!("[ ! -d \"$MNT\"/{rel} ] || printf 'DIR %s\\n' {rel}\n"));
        }
        let mut add_file = |file: &super::payload::PayloadFile, commands: &mut String| {
            let src = sh_quote(&file.source.to_string_lossy());
            let rel = sh_quote(&file.rel);
            preflight.push_str(&format!("[ -f {src} ] && [ ! -L {src} ] || fail SOURCE_MISSING {rel}\n"));
            commands.push_str(&format!("cp -P -- {src} \"$MNT\"/{rel} || fail COPY_FAILED {rel}\n"));
            readback.push_str(&format!("report_file {rel}\n"));
        };
        for file in &efi.files {
            add_file(file, &mut copy);
        }
        if let Some(payload) = recovery {
            copy.push_str("step copy-recovery\nmkdir -p \"$MNT/com.apple.recovery.boot\" || fail COPY_FAILED com.apple.recovery.boot\n");
            for file in payload.files() {
                add_file(file, &mut copy);
            }
            readback.push_str(r#"count=0
for dmg in "$MNT"/com.apple.recovery.boot/*.[dD][mM][gG]; do
  [ ! -f "$dmg" ] || count=$((count + 1))
done
printf 'DMGCOUNT %s\n' "$count"
"#);
        }
        Ok(Self { preflight, copy, readback })
    }
}

impl LinuxFlashScript<'_> {
    /// Build the POSIX sh script run as root. Every step re-checks its
    /// preconditions; nothing destructive happens before the identity check.
    /// Progress lines `STEP <phase>` are appended to `$SCRATCH_DIR/progress`.
    pub fn render(&self) -> Result<String, AppError> {
        let device = validate_linux_disk(self.device)?;
        let label = validate_fat_label(self.label)?;
        let q = |p: &Path| sh_quote(&p.to_string_lossy());
        let serial_check = match self.expected_serial.map(|s| s.split_whitespace().collect::<String>()) {
            Some(serial) if !serial.is_empty() => format!(
                "SERIAL=$(lsblk -dno SERIAL \"$DEV\" 2>/dev/null | tr -d ' \\t')\n[ \"$SERIAL\" = {} ] || fail IDENTITY_CHANGED \"serial $SERIAL\"\n",
                sh_quote(&serial)
            ),
            _ => String::new(),
        };
        Ok(format!(
            r#"set -u
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export PATH
LC_ALL=C
export LC_ALL
DEV={device}
MNT={mnt}
PROGRESS="${{SCRATCH_DIR:-/nonexistent}}/progress"
MOUNTED=
step() {{ echo "STEP $1"; echo "STEP $1" >>"$PROGRESS" 2>/dev/null || true; }}
fail() {{ echo "FAIL $*" >&2; exit 3; }}
cleanup() {{ if [ -n "$MOUNTED" ]; then umount "$MNT" 2>/dev/null || true; fi; }}
trap cleanup EXIT
release() {{
  n=0
  while findmnt -rn -S "$1" >/dev/null 2>&1; do
    n=$((n + 1))
    [ "$n" -le 16 ] || return 1
    umount "$1" 2>/dev/null || udisksctl unmount --no-user-interaction -b "$1" >/dev/null 2>&1 || return 1
  done
  return 0
}}

step prepare
for tool in lsblk findmnt wipefs blockdev mount umount sha256sum stat; do
  command -v "$tool" >/dev/null 2>&1 || fail TOOL_MISSING "$tool"
done
MKFS=
for tool in mkfs.vfat mkfs.fat; do
  if command -v "$tool" >/dev/null 2>&1; then MKFS=$tool; break; fi
done
[ -n "$MKFS" ] || fail TOOL_MISSING mkfs.vfat
PARTTOOL=
for tool in sgdisk sfdisk parted; do
  if command -v "$tool" >/dev/null 2>&1; then PARTTOOL=$tool; break; fi
done
[ -n "$PARTTOOL" ] || fail TOOL_MISSING sgdisk
[ -b "$DEV" ] || fail DEVICE_MISSING
[ "$(lsblk -dno TYPE "$DEV" 2>/dev/null)" = disk ] || fail NOT_A_DISK
SIZE=$(blockdev --getsize64 "$DEV") || fail DEVICE_MISSING
[ "$SIZE" = "{size}" ] || fail IDENTITY_CHANGED "size $SIZE"
{serial_check}[ "$(blockdev --getro "$DEV")" = 0 ] || fail READ_ONLY
{sources}[ -d "$MNT" ] || fail MOUNT_FAILED "$MNT"
for NODE in $(lsblk -lnpo NAME "$DEV"); do
  if grep -q "^$NODE[[:space:]]" /proc/swaps 2>/dev/null; then fail SYSTEM_DISK "$NODE"; fi
  for TARGET in $(findmnt -rn -o TARGET -S "$NODE" 2>/dev/null); do
    case "$TARGET" in
      {protected_mounts}) fail SYSTEM_DISK "$NODE" ;;
    esac
  done
done
HOLDERS=$(lsblk -lnpo NAME,TYPE "$DEV" | awk '$2 != "disk" && $2 != "part" {{ print $1 }}')
[ -z "$HOLDERS" ] || fail HOLDERS_ACTIVE "$HOLDERS"
# Only now touch the user's mounts; wipefs below opens the disk with O_EXCL
# and fails if anything (ZFS, btrfs, md) still holds a partition.
for NODE in $(lsblk -lnpo NAME "$DEV"); do
  release "$NODE" || fail UNMOUNT_FAILED "$NODE"
done

LABEL={label}
{partition}
mount -t vfat -o "uid={uid},gid={gid},umask=022,flush" "$PART" "$MNT" || fail MOUNT_FAILED
MOUNTED=1

{copy}step verify
sync
umount "$MNT" || fail UNMOUNT_FAILED "$MNT"
MOUNTED=
# A desktop automounter may have mounted the new volume elsewhere.
release "$PART" || fail UNMOUNT_FAILED "$PART"
blockdev --flushbufs "$PART" 2>/dev/null || true
mount -t vfat -o ro "$PART" "$MNT" || fail MOUNT_FAILED
MOUNTED=1
{readback}umount "$MNT" || fail UNMOUNT_FAILED "$MNT"
MOUNTED=
release "$PART" || true
sync
step complete
"#,
            partition = include_str!("linux_partition.sh"),
            protected_mounts = crate::safety::disks::linux::SYSTEM_MOUNTS.iter().map(|p| p.to_string())
                .chain(crate::safety::disks::linux::LIVE_MEDIA_MOUNTS.iter().map(|p| format!("{p}|{p}/*")))
                .collect::<Vec<_>>().join("|"),
            device = sh_quote(device),
            mnt = q(self.mount_dir),
            size = self.expected_size,
            serial_check = serial_check,
            sources = self.payload.preflight,
            label = label,
            uid = self.owner_uid,
            gid = self.owner_gid,
            copy = self.payload.copy,
            readback = self.payload.readback,
        ))
    }
}

/// Map a `FAIL <CODE> [detail]` line of the Linux script to an error.
pub fn linux_script_error(stderr: &str, status: i32) -> AppError {
    let line = stderr.lines().rev().find(|l| l.starts_with("FAIL ")).unwrap_or("");
    let mut parts = line.trim_start_matches("FAIL ").splitn(2, ' ');
    let code = parts.next().unwrap_or("").trim();
    let detail = parts.next().unwrap_or("").trim();
    let (code, message, suggestion): (&str, String, Option<&str>) = match code {
        "TOOL_MISSING" => (
            "TOOL_MISSING",
            format!("The system tool \"{detail}\" is not installed"),
            Some("Install dosfstools, gdisk (or util-linux) and coreutils, then try again."),
        ),
        "DEVICE_MISSING" | "NOT_A_DISK" => ("DISK_NOT_FOUND", "The USB drive disappeared".into(), Some("Reconnect it and select it again.")),
        "IDENTITY_CHANGED" => (
            "DISK_IDENTITY_CHANGED",
            format!("The disk no longer matches the one you confirmed ({detail})"),
            Some("Select the USB drive again."),
        ),
        "READ_ONLY" => ("DISK_READ_ONLY", "The USB drive is write-protected".into(), Some("Check the lock switch on the drive or SD adapter.")),
        "SOURCE_MISSING" => ("SOURCE_MISSING", format!("A file to copy is missing: {detail}"), None),
        "SYSTEM_DISK" => ("SYSTEM_DISK", format!("{detail} holds the running system"), None),
        "UNMOUNT_FAILED" => (
            "DISK_BUSY",
            format!("{detail} could not be unmounted"),
            Some("Close any window or program that uses the USB drive and try again."),
        ),
        "SWAP_ACTIVE" => ("DISK_BUSY", format!("Swap is active on {detail}"), None),
        "HOLDERS_ACTIVE" => (
            "DISK_BUSY",
            format!("The disk is in use by {detail}"),
            Some("Close encrypted or LVM volumes on the drive first."),
        ),
        "WIPE_FAILED" | "PARTITION_FAILED" | "PARTITION_MISSING" => (
            "PARTITION_FAILED",
            "Creating the partition table failed".into(),
            Some("Reconnect the drive and try again, or try another drive."),
        ),
        "FORMAT_FAILED" => ("FORMAT_FAILED", "Formatting the USB drive as FAT32 failed".into(), None),
        "MOUNT_FAILED" => ("MOUNT_FAILED", "The new FAT32 volume could not be mounted".into(), None),
        "COPY_FAILED" => ("COPY_FAILED", format!("Copying {detail} to the USB drive failed"), Some("The drive may be full or faulty.")),
        _ => ("FLASH_FAILED", format!("The disk script stopped with exit code {status}: {}", stderr.trim()), None),
    };
    let mut error = AppError::new(code, message);
    if let Some(suggestion) = suggestion {
        error = error.with_suggestion(suggestion);
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_and_partitioning_agree_at_the_size_boundary() {
        for needed in [MIB, 80 * MIB + 1, 710_918_897, WINDOWS_FAT32_MAX_MB * MIB] {
            let minimum = minimum_for("windows", needed).unwrap();
            assert!(windows_partition_sizes(minimum).iter().any(|mb| partition_capacity(*mb) >= needed));
            assert!(windows_partition_sizes(minimum - 1).iter().all(|mb| partition_capacity(*mb) < needed));
            assert_eq!(minimum_for("macos", needed).unwrap(), needed + 210 * MIB);
            assert_eq!(minimum_for("linux", needed).unwrap(), needed + 2 * MIB);
            let host_minimum = minimum_disk_bytes(needed).unwrap();
            assert!(check_disk_capacity(host_minimum, needed).is_ok());
            assert_eq!(check_disk_capacity(host_minimum - 1, needed).unwrap_err().code, "DISK_TOO_SMALL");
        }
        assert_eq!(minimum_for("windows", WINDOWS_FAT32_MAX_MB * MIB + 1).unwrap_err().code, "PAYLOAD_TOO_LARGE");
    }

    #[test]
    fn partition_sizes_respect_the_fat32_cap() {
        // 8 GB stick: the whole disk minus headroom.
        assert_eq!(windows_partition_sizes(8_000_000_000), vec![7_373]);
        assert_eq!(windows_partition_sizes(30_752_000_000), vec![29_071, 16_000, 8_000]);
        assert_eq!(windows_partition_sizes(64_000_000_000), vec![32_000, 16_000, 8_000]);
        assert_eq!(windows_partition_sizes(2_000_000_000_000), vec![32_000, 16_000, 8_000]);
        assert_eq!(windows_partition_sizes(32_000 * MIB + PARTITION_HEADROOM_MB * MIB)[0], 32_000);
        assert_eq!(windows_partition_sizes(40_000 * MIB)[0], 32_000);
        assert!(windows_partition_sizes(100 * MIB).is_empty());
        assert_eq!(partition_capacity(32_000), 32_000 * MIB);
    }

    #[test]
    fn diskpart_scripts() {
        let script = diskpart_flash_script(2, 32_000).unwrap();
        assert_eq!(
            script,
            "select disk 2\r\nattributes disk clear readonly noerr\r\nonline disk noerr\r\nclean\r\nconvert gpt noerr\r\n\
             create partition primary size=32000\r\nassign noerr\r\nexit\r\n"
        );
        // Formatting is done by Format-Volume, not by diskpart.
        assert!(!script.contains("format"));
        assert!(diskpart_error_is_transient("Virtual Disk Service error:\nThe device is not ready.", 0));
        assert!(diskpart_error_is_transient("", 4));
        assert!(!diskpart_error_is_transient("DiskPart succeeded", 0));
        assert!(diskpart_error_is_size("Virtual Disk Service error:\nThe volume size is too big."));
    }

    #[test]
    fn format_volume_script_and_result() {
        let identity = WindowsIdentity { size_bytes: 4_000_000_000, model: Some("DT 101 G2"), transport: Some("usb"), serial: Some("usb123") };
        let ps = format_volume_ps(2, 1, "OPENCORE", &identity).unwrap();
        assert!(ps.find("IDENTITY:changed").unwrap() < ps.find("Format-Volume").unwrap());
        assert_eq!(parse_format_volume_result("IDENTITY:changed"), FormatVolumeResult::IdentityChanged);
        assert!(ps.contains("Get-Partition -DiskNumber 2 -PartitionNumber 1"));
        assert!(ps.contains("Format-Volume -FileSystem FAT32 -NewFileSystemLabel 'OPENCORE'"));
        assert!(ps.contains("FORMAT_VOLUME_OK"));
        assert!(format_volume_ps(2, 1, "bad label", &identity).is_err());
        assert_eq!(parse_format_volume_result("FORMAT_VOLUME_OK\n"), FormatVolumeResult::Ok);
        match parse_format_volume_result("FORMAT_VOLUME_FAILED: access is denied\n") {
            FormatVolumeResult::Failed(message) => assert_eq!(message, "access is denied"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse_format_volume_result("noise"), FormatVolumeResult::Failed(_)));
        assert!(format_error_is_transient("The process cannot access the file because it is being used by another process"));
        assert!(format_error_is_transient("FORMAT_VOLUME_FAILED: volume not found"));
        assert!(!format_error_is_transient("FAT32 format is not supported"));
    }

    #[test]
    fn diskpart_powershell_wrapper() {
        let identity = WindowsIdentity { size_bytes: 30_752_000_000, model: None, transport: None, serial: Some(" 4C53'01 ") };
        let ps = windows_diskpart_ps(2, &diskpart_flash_script(2, 32_000).unwrap(), Some(&identity));
        assert!(ps.starts_with("$d = Get-Disk -Number 2 "));
        assert!(ps.contains("$expectedSerial = '4C53''01'"));
        assert!(ps.contains("[uint64]$d.Size -ne 30752000000"));
        assert!(ps.contains(
            "'select disk 2','attributes disk clear readonly noerr','online disk noerr','clean','convert gpt noerr',\
             'create partition primary size=32000','assign noerr','exit'"
        ));
        // The identity check comes before diskpart runs.
        assert!(ps.find("IDENTITY:changed").unwrap() < ps.find("diskpart.exe").unwrap());
        let rescan = windows_diskpart_ps(2, &diskpart_rescan_script(), None);
        assert!(!rescan.contains("Get-Disk"));
        assert!(rescan.contains("@('rescan','exit')"));
    }

    #[test]
    fn windows_scripts_fit_on_the_command_line() {
        // `process::powershell` refuses encoded scripts over 30 000 characters.
        let identity = WindowsIdentity { size_bytes: u64::MAX, model: None, transport: None, serial: Some("WD-WCC4N0123456789012345678901234") };
        let flash = windows_diskpart_ps(127, &diskpart_flash_script(127, 32_000).unwrap(), Some(&identity));
        let format = format_volume_ps(127, 1, "OPENCORE", &identity).unwrap();
        for script in [
            flash.as_str(),
            format.as_str(),
            crate::safety::disks::windows::INVENTORY_SCRIPT,
            &windows_partition_query_ps(127),
            &windows_volume_query_ps(127, 12),
        ] {
            assert!(crate::services::process::encode_powershell(script).len() < 30_000);
        }
    }

    #[test]
    fn diskpart_results() {
        assert_eq!(parse_diskpart_result("IDENTITY:changed\n"), DiskpartResult::IdentityChanged);
        let ok = "\nMicrosoft DiskPart version 10.0\n\nDiskPart succeeded in creating the specified partition.\n\nDISKPART-EXIT:0\n";
        match parse_diskpart_result(ok) {
            DiskpartResult::Finished { exit_code, output } => {
                assert_eq!(exit_code, 0);
                assert!(output.ends_with("specified partition."));
            }
            other => panic!("{other:?}"),
        }
        match parse_diskpart_result("Virtual Disk Service error:\nThe volume size is too big.\nDISKPART-EXIT:4") {
            DiskpartResult::Finished { exit_code, output } => {
                assert_eq!(exit_code, 4);
                assert!(diskpart_error_is_size(&output));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse_diskpart_result("garbage"), DiskpartResult::Finished { exit_code: -1, .. }));
    }

    #[test]
    fn partition_and_volume_queries() {
        assert!(windows_partition_query_ps(3).contains("{ebd0a0a2-b9e5-4433-87c0-68b6b72699c7}"));
        assert_eq!(parse_partition_number("PARTITION:2\n"), Some(2));
        assert_eq!(parse_partition_number("PARTITION:none\n"), None);
        assert!(windows_volume_query_ps(3, 2).contains("-PartitionNumber 2"));
        assert_eq!(parse_volume_root(r#"{"Letter":"e","Paths":["E:\\","\\\\?\\Volume{abc}\\"]}"#).as_deref(), Some("E:\\"));
        assert_eq!(
            parse_volume_root(r#"{"Letter":"","Paths":"\\\\?\\Volume{abc}\\"}"#).as_deref(),
            Some(r"\\?\Volume{abc}\")
        );
        assert_eq!(parse_volume_root(r#"{"Letter":"","Paths":[]}"#), None);
        assert_eq!(parse_volume_root("nope"), None);
    }

    #[test]
    fn progress_ranges_are_monotonic() {
        for with_recovery in [true, false] {
            let mut last = 0.0;
            for phase in [
                FlashPhase::Prepare,
                FlashPhase::Partition,
                FlashPhase::Format,
                FlashPhase::CopyEfi,
                FlashPhase::CopyRecovery,
                FlashPhase::Verify,
                FlashPhase::Complete,
            ] {
                let start = phase.overall(0.0, with_recovery);
                let end = phase.overall(1.0, with_recovery);
                assert!(start >= last && end >= start, "{phase:?}");
                last = end;
                assert_eq!(FlashPhase::parse(phase.as_str()), Some(phase));
            }
            assert!((last - 1.0).abs() < 1e-9);
        }
        assert!((FlashPhase::CopyRecovery.overall(2.0, true) - 0.92).abs() < 1e-9);
    }

    fn linux_payload(recovery: bool) -> LinuxPayloadScript {
        use crate::safety::payload::{inspect_efi, inspect_recovery, tests::{make_efi, make_recovery, TempDir}};

        let tmp = TempDir::new();
        let source = tmp.0.join("user's files");
        make_efi(&source);
        let efi = inspect_efi(&source).unwrap();
        let recovery = recovery.then(|| {
            make_recovery(&source);
            inspect_recovery(&source).unwrap()
        });
        LinuxPayloadScript::new(&efi, recovery.as_ref()).unwrap()
    }

    fn script() -> String {
        LinuxFlashScript {
            device: "/dev/sdb",
            expected_size: 30_752_000_000,
            expected_serial: Some("4C53 0001"),
            payload: linux_payload(true),
            mount_dir: Path::new("/tmp/opcore-x/mnt"),
            owner_uid: 1000,
            owner_gid: 1000,
            label: "OPENCORE",
        }
        .render()
        .unwrap()
    }

    #[test]
    fn linux_script_checks_identity_before_any_write() {
        let s = script();
        let identity = s.find("fail IDENTITY_CHANGED \"size $SIZE\"").unwrap();
        let serial = s.find("[ \"$SERIAL\" = '4C530001' ]").unwrap();
        let first_wipe = s.find("wipefs -a").unwrap();
        assert!(identity < first_wipe && serial < first_wipe);
        assert!(s.find("command -v \"$tool\"").unwrap() < first_wipe);
        // Refusals (system mount, open crypt/LVM holders) come before any unmount.
        let first_release = s.find("release \"$NODE\"").unwrap();
        assert!(s.find("fail SYSTEM_DISK").unwrap() < first_release);
        assert!(s.find("fail HOLDERS_ACTIVE").unwrap() < first_release);
        assert!(first_release < first_wipe);
        assert!(s.contains("DEV='/dev/sdb'"));
        assert!(s.contains("[ \"$SIZE\" = \"30752000000\" ]"));
    }

    #[test]
    fn linux_script_partitions_formats_and_copies() {
        let s = script();
        assert!(s.contains("sgdisk -o -n 1:0:0 -t 1:EF00 -c 1:\"$LABEL\" \"$DEV\""));
        assert!(s.contains("printf 'label: gpt\\n,,U\\n' | sfdisk --wipe always \"$DEV\""));
        assert!(s.contains("\"$MKFS\" -F 32 -n \"$LABEL\" \"$PART\""));
        assert!(s.contains("mount -t vfat -o \"uid=1000,gid=1000,umask=022,flush\" \"$PART\" \"$MNT\""));
        assert!(s.contains("cp -P -- "));
        assert!(s.contains(r"user'\''s files"));
        let copy = s.split_once("step copy-recovery").unwrap().1;
        assert!(copy.find("BaseSystem.chunklist").unwrap() < copy.find("BaseSystem.dmg").unwrap());
        assert!(s.contains("report_file 'EFI/BOOT/BOOTx64.efi'"));
        assert!(s.contains("report_file 'com.apple.recovery.boot/BaseSystem.dmg'"));
        assert!(s.contains("mount -t vfat -o ro \"$PART\" \"$MNT\""));
        // Read-back happens on a fresh mount with every other mount released.
        let remount = s.find("mount -t vfat -o ro").unwrap();
        assert!(s[..remount].rfind("release \"$PART\"").unwrap() > s.find("step verify").unwrap());
        let steps: Vec<_> = s.lines().filter(|l| l.starts_with("step ")).collect();
        assert_eq!(steps, ["step prepare", "step partition", "step format", "step copy-efi", "step copy-recovery", "step verify", "step complete"]);
    }

    #[cfg(unix)]
    #[test]
    fn linux_script_is_valid_sh() {
        let path = std::env::temp_dir().join(format!("opcore-flash-{}.sh", uuid::Uuid::new_v4().simple()));
        std::fs::write(&path, script()).unwrap();
        let status = std::process::Command::new("/bin/sh").arg("-n").arg(&path).status().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(status.success());
    }

    #[test]
    fn linux_commands_require_paths_inside_the_payload() {
        use crate::safety::payload::{inspect_efi, inspect_recovery, tests::{make_efi, make_recovery, TempDir}};
        let tmp = TempDir::new();
        make_efi(&tmp.0);
        make_recovery(&tmp.0);
        let mut efi = inspect_efi(&tmp.0).unwrap();
        let mut recovery = inspect_recovery(&tmp.0).unwrap();
        recovery.dmg.rel = "com.apple.recovery.boot/../wrong".into();
        assert_eq!(LinuxPayloadScript::new(&efi, Some(&recovery)).unwrap_err().code, "INVALID_PAYLOAD");
        efi.dirs.push("EFI/../wrong".into());
        assert_eq!(LinuxPayloadScript::new(&efi, None).unwrap_err().code, "INVALID_PAYLOAD");
    }

    #[test]
    fn linux_script_refuses_partitions() {
        let mut params = LinuxFlashScript {
            device: "/dev/sdb1",
            expected_size: 1,
            expected_serial: None,
            payload: linux_payload(false),
            mount_dir: Path::new("/tmp/m"),
            owner_uid: 0,
            owner_gid: 0,
            label: "OPENCORE",
        };
        assert_eq!(params.render().unwrap_err().code, "INVALID_DEVICE");
        params.device = "/dev/sdb";
        let s = params.render().unwrap();
        assert!(!s.contains("SERIAL="));
        assert!(!s.contains("step copy-recovery"));
    }

    #[test]
    fn linux_errors_are_mapped() {
        let err = linux_script_error("some noise\nFAIL TOOL_MISSING mkfs.vfat\n", 3);
        assert_eq!(err.code, "TOOL_MISSING");
        assert!(err.message.contains("mkfs.vfat"));
        assert_eq!(linux_script_error("FAIL IDENTITY_CHANGED size 1\n", 3).code, "DISK_IDENTITY_CHANGED");
        assert_eq!(linux_script_error("FAIL UNMOUNT_FAILED /dev/sdb1\n", 3).code, "DISK_BUSY");
        assert_eq!(linux_script_error("Segmentation fault\n", 139).code, "FLASH_FAILED");
    }
}
