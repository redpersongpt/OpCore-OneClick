# Changelog

All notable changes to OpCore-OneClick. Versions before 4.0.0 describe the
earlier Electron app; 4.0.0 moved to Tauri and a new app-data location.

## 6.2.0 — 2026-12-02

### Laptop hardware

- Follow the keyboard, touchpad and touchscreen connections separately, including composite HID devices. Select the input drivers from the actual bus.
- Match Intel BE200-family and MediaTek MT7921/MT7922 Wi-Fi modules by PCI ID and macOS version. Match MediaTek Bluetooth firmware to the companion USB device. The plan explains when Recovery needs another network connection.
- Distinguish firmware display output from acceleration on newer NVIDIA and Intel Xe laptops. Offer experimental post-install setup for the Radeon 660M and 680M on Sequoia and Tahoe. The review and offline packages describe what each driver supports.
- Include the files needed for offline graphics setup and show post-install steps for the hardware in the current build. Refresh the pinned downloads for Realtek network adapters and Navi 22 graphics.

### Installer and USB ports

- Import a USBToolBox port map, check its controller and port limits, and load it after USBToolBox in the EFI. Reopening the same hardware profile restores the imported map.
- Write a GPT EFI System Partition on Linux with any of the three supported partitioning tools. Check the space required on FAT32 before erasing the drive.
- Discard an old flash confirmation when the device or payload changes. Reopening the app brings the running window forward and keeps an active write or build intact.
- Preserve the signed Recovery image through copying and readback. On macOS, remove AppleDouble metadata from the installer payload before verification.

### Verification

- Build complete OpenCore 1.0.8 EFIs across 355 hardware and macOS combinations and validate each configuration with the matching ocvalidate.
- Exercise the Windows writer on a repartitioned virtual disk and the Linux writer on loop devices. The extended Linux test boots the written installer in OVMF, checks the Recovery picker entry and launches OpenShell.

## 6.1.1 — 2026-12-02

- Follow the Windows HID parent to identify internal I²C devices, including Alps touchpads that expose a USB-style vendor and product ID.
- Show when Intel Wi-Fi needs HeliPort and an Ethernet connection for Recovery. Account for the selected macOS release and required PCI properties on Realtek, Atheros and Broadcom cards.
- Build a Latitude 7490 Ventura EFI in the Windows and Linux hardware smoke tests.

## 6.1.0 — 2026-11-29

### Graphics and laptop input

- Recognize 105 notebook NVIDIA PCI IDs and ask for a chip or PCI ID when a GeForce model name covers different architectures.
- Offer experimental post-install OpenGL acceleration for Fermi, Maxwell and Pascal on Big Sur through Sequoia. Applications that require Metal remain unavailable on this path.
- Keep muxless laptop displays on the integrated GPU. Use the same graphics preference in the compatibility report and the EFI planner for multi-card desktops.
- Identify Linux RMI touchpad transports from the parent driver. Prefer an active touchpad over an unbound firmware device when selecting its driver.

### USB installers

- Read back the complete recovery image and compare its SHA-256 after writing. Existing verified downloads also work.
- Reject empty boot files and incompatible FAT32 names before erasing the destination. Include empty EFI directories in flash confirmation and readback.
- Copy the inspected payload on Linux. Windows VHD and Linux FAT32 loop tests check that same-size corruption is reported.

## 6.0.2 — 2026-11-26

### Windows USB flash
- DiskPart now only wipes, converts to GPT and creates/assigns the partition.
  FAT32 formatting moved to the documented `Format-Volume` cmdlet: diskpart's
  `format` requires *volume* focus, which a freshly created partition does not
  have even after `select partition` ("No volume is selected"). This restores
  the two-phase preparation the Electron app had in 2.7.17.
- Formatting failures are now reported as `FORMAT_FAILED` and retried when the
  volume is still appearing or held by Explorer.

## 6.0.1 — 2026-11-25

### Windows USB flash
- Restored the explicit `select partition 1` before `format fs=fat32` in the
  diskpart script. Without it, diskpart could keep focus on the disk and fail
  with "No volume is selected" (the 2.5.6 fix was lost in the 6.0.0 rewrite).
- Made `convert gpt` tolerant of disks that are already GPT (`noerr`), so a
  previously converted drive no longer stops the flash with "The specified
  disk is not formatted with MBR".

## 6.0.0 — 2026-10-06

A rebuild of the backend around one idea: the scan produces a hardware
profile, a planner turns that profile into a declarative build plan, and the
EFI, the installer USB and every screen are derived from that plan.

### EFI generation
- OpenCore 1.0.8. `config.plist` is generated from that release's own
  `Docs/Sample.plist` and validated with the `ocvalidate` from the same package,
  so the config schema always matches the bootloader (1.0.8 added
  `UEFI/Drivers[]/HideVerbose`).
- New planner that follows the Dortania guide per platform: SMBIOS model,
  kexts and their load order, SSDTs, ACPI patches, Booter/Kernel/UEFI quirks,
  DeviceProperties, NVRAM and boot arguments. The Review step shows the whole
  plan before anything is downloaded.
- Hardware knowledge bases for CPUs (CPUID family/model), GPUs (PCI ids with
  their macOS range), chipsets, Ethernet/Wi-Fi/Bluetooth/touchpad/storage
  controllers, HDA codecs with AppleALC layouts, and Apple's SMBIOS models.
- SSDTs are generated from the machine's own ACPI tables, which the scan now
  saves, instead of relying only on prebuilt tables.
- Kernel → Add order is computed from the downloaded bundles' dependencies.
- SMBIOS serials, MLB, UUID and ROM come from `macserial`; an identity can be
  kept across rebuilds so iServices stay stable.
- All downloads are verified by SHA-256, including NootRX's rolling build.
  A changed NootRX archive requires a new verified pin. Default
  builds no longer call the GitHub API, so rate limits cannot break a build.
  "Use latest releases" resolves newer versions and falls back to the pins.

### Hardware and macOS coverage
- macOS 10.13 High Sierra through macOS 26 Tahoe. macOS 27 runs on Apple
  silicon only and is not offered.
- Tahoe: Tahoe-capable SMBIOS selection (MacPro7,1, iMac20,x,
  MacBookPro16,x), `SecureBootModel` `Disabled` for 14.4+ and Tahoe, current
  Lilu/WhateverGreen, Intel Wi-Fi through itlwm with HeliPort, notes for the
  removed AppleHDA.
- Intel Penryn through Comet Lake, Ice Lake laptops, Rocket/Alder/Raptor Lake
  desktops with a supported AMD GPU, and HEDT from X58 to X299.
- AMD FX, Ryzen and Threadripper (Zen 1–5) with the current AMD_Vanilla patch
  set and core-count patches; AMD Vega APUs through NootedRed; RX 6700-series
  cards through NootRX.
- macOS 13+ needs AVX2. Older CPUs stop at Monterey; CryptexFixup is the only
  way past that, and its drawbacks are shown before it is used.
- Skylake graphics run as Kaby Lake (device-id spoof) on Ventura and newer.
- Unsupported GPUs (NVIDIA Turing and newer, AMD RDNA3/4, Navi 24) are
  disabled so another GPU can drive the display.

### Compatibility corrections
- AVX and RDRAND detection selects the Zlib workarounds, SurPlus patches and
  ASPP-Override for older CPUs; Penryn with AMD Metal graphics gets AAAMouSSE.
- CpuTopologyRebuild and the Ryzen XHCI workaround start disabled, with
  guidance for enabling them when needed.
- Board-specific NVRAM, USB and BIOS warnings; corrected graphics, Bluetooth,
  virtual-machine and root-patching guidance; model-aware AppleALC layouts.

### Installer USB
- The macOS recovery image is now written to the USB drive
  (`com.apple.recovery.boot/BaseSystem.dmg` and `BaseSystem.chunklist`) next to
  the EFI, so the drive boots straight into the installer.
- Recovery board ids updated for every supported release; downloads resume
  after interruptions and are verified against Apple's chunklist.
- The flash confirmation now covers the EFI hash and the recovery image, and
  the target disk is identified again right before it is erased.

### Platforms
- macOS host: import a profile exported on the target PC, build the EFI and
  write the USB drive on a Mac. Profiles can be exported from any host.
- Windows: the app runs as administrator, child processes no longer open
  console windows, and the FAT32 partition is capped at 32 GB so large USB
  drives format correctly.
- Linux: the app no longer has to run as root; only the disk operations are
  elevated through `pkexec`.

### App
- New Hardware step to check and correct the detected profile before the
  compatibility check, and a build plan preview before anything is downloaded.
- IPC types are generated from Rust (`src/bridge/generated`), so the frontend
  and backend can no longer drift apart. This fixes the recovery progress bar
  and the flash progress steps.

### Build, CI and packaging
- New CI workflow for pushes to `main`, `overhaul` and pull requests: type check, unit
  tests and production build of the frontend; `cargo clippy -D warnings` and
  `cargo test` on Linux, Windows and macOS; a check that the generated
  TypeScript bindings are committed.
- Windows/Linux host smoke tests scan the real runner, verify system-disk
  protection, dump Windows DSDT and build four EFI configurations from real
  downloads. Every EFI passes ocvalidate; scans and builds are saved as artifacts.
- Release workflow: Node 22 and current actions, a universal macOS `.dmg`
  next to the AppImage, `.deb` and NSIS installer, `SHA256SUMS.txt`, build
  provenance attestation, release notes taken from this file, safe re-runs,
  and manual runs that build the requested tag.
- Bundles: macOS `app`/`dmg` targets (macOS 10.15+), `.deb` dependencies on the
  disk tools the app uses instead of Electron-era libraries.
- Webview: the CSP allows Tauri's IPC origins and drops unused sources;
  capabilities are reduced to what the UI uses, and opening links is limited to
  `https://` URLs.

### Removed
- The empty embedded-kext bundle (`src-tauri/resources/kexts`) and the
  obsolete `scripts/fetch-embedded-kexts.sh` with its checksum file. Kexts are
  always downloaded from upstream and verified.

## 5.0.0 - 2026-04-10

- AMD builds now carry the detected core count into the AMD_Vanilla
  `cpuid_cores_per_package` patches.
- Unique SMBIOS serial, MLB, UUID and ROM per build instead of placeholders.
- macOS version picker on the compatibility step; the choice drives the build.
- Intel and Broadcom Bluetooth kexts, desktop Intel Wi-Fi, CPUFriend,
  XHCI-unsupported, LucyRTL8125Ethernet, wider NVMeFix coverage, Ethernet kexts
  chosen by chipset, SSDT-PLUG skipped on macOS 12.3+.
- dGPU + iGPU desktops pass both GPUs to the generator (headless iGPU).
- Troubleshooting screen, bug report from Settings, update check on start and a
  post-install guide on the completion screen.
- New app icon on all platforms.

## 4.0.0 - 2026-04-09

- Rewrite from Electron to Tauri v2: Rust backend and a redesigned React
  frontend. The app-data location changed with the new app identifier.
- Not carried over from 3.x: the command-line interface, the self-updating
  installer, partition (non-USB) deployment and the embedded kext fallbacks.

## 3.2.8 - 2026-04-03

### Fix Broadcom Wi-Fi planning/generation drift
- Stop auto-injecting `itlwm.kext` into modern laptops unless the detected Wi-Fi chipset is actually Intel. Broadcom laptops were incorrectly inheriting the Intel Wi-Fi path before.
- Add a conservative Broadcom Wi-Fi policy: supported BCM4352/BCM43602 paths now pull in `AirportBrcmFixup.kext` on Ventura and older, while BCM4360 stays on the native-style pre-Sonoma path.
- Sonoma and newer now report Broadcom Wi-Fi honestly in compatibility analysis instead of implying a clean native route where OCLP/root patches or a card swap are the real next step.
- Add `AirportBrcmFixup.kext` to the app kext registries so the generated Broadcom Wi-Fi path is fetchable and visible in resource planning.

## 2.7.20 - 2026-03-23

### Global Network Auto-Retry and Auto-Resume
- **App Updates:** The in-app updater now supports auto-resuming partial downloads and automatically retries requests if the connection drops, eliminating the need to restart large update downloads from scratch on unstable internet.
- **API Resilience:** GitHub API queries for the latest release versions are now wrapped in an exponential backoff retry mechanism (up to 3 attempts), protecting the app against transient API network drops.

## 2.7.19 - 2026-03-23

### Fix #43 Recovery download ECONNRESET crash
- The app's download utility now automatically catches network drops (`ECONNRESET`, `ETIMEDOUT`, stall timeouts) and seamlessly retries from the exact byte where it left off, up to 5 times. This prevents the entire fallback process from crashing and forcing manual retries on unstable connections.
- Fixed a cache policy bug where valid partial downloads under 350MB were being discarded instead of marked resumable.

## 2.7.18 - 2026-03-23

### Fix #42 Recovery download HTTP 416 (Requested Range Not Satisfiable)
- Implemented self-healing resume logic in the download utility: if a server returns HTTP 416 during a resume attempt (indicating the local partial file is larger than the server file or otherwise invalid), the app now automatically deletes the local cache and restarts the download from scratch.
- Added specific error classification for HTTP 416 errors to provide clearer guidance if a download mismatch occurs.

## 2.7.17 - 2026-03-23

### Fix #38/#41 USB flash format failures and error misclassification
- Split Windows diskpart prep into two phases: partition creation (noerr) and format (NO noerr), ensuring format failures surface instead of being silently swallowed.
- Added handle-lock clearing (`detachWindowsDriveLetters`) between phases to break Explorer/Shell locks that frequently block FAT32 formatting on new volumes.
- Increased Windows flash-prep retries from 2 to 3 with progressive delays (500ms → 1500ms → 3000ms) to handle slow USB controllers and mount-timing races.
- Added dedicated error classification for disk format failures in `main.ts`, preventing them from being misclassified as recovery download or generic hardware errors.

## 2.7.16 - 2026-03-23

### Fix #40 kext unavailability for IntelMausi, ECEnabler, USBInjectAll
- Bundled IntelMausi.kext (1.0.8), ECEnabler.kext (1.0.6), and USBInjectAll.kext (0.7.6) as embedded fallbacks. These were added to the config generator in v2.7.7/v2.7.10 but never bundled, so any GitHub API failure (rate limit, network) hard-failed the build.
- Added USBInjectAll.kext to the kext registry — it was generated by the config generator but had no source entry, causing unconditional build failure on Intel desktop systems.
- Updated ECEnabler.kext repo from 1Revenger1/ECEnabler to averycblack/ECEnabler (GitHub repo transfer).

## 2.7.15 - 2026-03-23

### Fix #39 diskpart format error misclassified as hardware scan failure
- Diskpart format failures containing "antivirus scans" in the remediation text were matching the `hardware_scan_failed` suggestion pattern because `m.includes('scan')` matched. User saw "Hardware detection failed" instead of actionable format-retry guidance.
- Added dedicated `diskpart_format_failed` suggestion pattern with correct remediation (close Explorer, retry, manual Disk Management fallback).
- Narrowed `hardware_scan_failed` to exclude messages containing diskpart/format/partition/fat32/flash/opencore context.
- Widened `flash_write_error` to also match `diskpart` keyword so diskpart partition failures route correctly after IPC prefix stripping.

## 2.7.14 - 2026-03-23

### Fix Windows in-app updater install loop
- Replaced the PowerShell update worker with a `.cmd` batch script. PowerShell silently failed on systems with restrictive execution policies, leaving the app in an infinite "install again" loop on every relaunch.
- The batch approach has no execution policy dependency and uses `cmd.exe` with `windowsHide: true` so no visible console window flashes during the install handoff.
- Added startup cleanup of stale update-worker scripts from previous versions.

## 2.7.13 - 2026-03-23

### Fix #38 diskpart error misclassified as recovery download failure
- Suggestion engine's "recovery download" pattern was matching diskpart errors because v2.7.11's compound format message contained "Format-Volume recovery failed" — the word "recovery" + "failed" triggered the wrong pattern.
- Narrowed recovery download pattern to exclude diskpart/flash-usb/partition/format-volume context.
- Renamed "Format-Volume recovery" to "Format-Volume fallback" everywhere to prevent future classifier poisoning.
- Removed duplicate `void checkForAppUpdates()` call in `handlePrimaryUpdateAction` (introduced in v2.7.11).

## 2.7.12 - 2026-03-23

### Fix electron:dev startup and browser black screen
- `electron:dev` now pre-compiles electron code before starting concurrently. Electron opens ~300ms after Vite is ready instead of waiting for a full tsc run (~10s) after Vite is up. No more duplicate parallel compilation.
- Guard startup updater effects with `'electron' in window` check. In browser context (plain localhost:5173), the app no longer throws on mount from trying to call `window.electron.checkForUpdates()` when the preload isn't wired.

## 2.7.11 - 2026-03-23

### Fix #36 kext fail-fast, #37A updater dead-click, #37B/#37C flash error classification
- **#36**: Required kexts with no valid source (e.g. NootedRed offline, no embedded fallback) now fail fast before EFI validation. Removed pre-creation of empty kext directories that masked fetch failures. Stub directories from failed fetches are cleaned up.
- **#37A**: "Check for updates" button no longer silently does nothing — falls through to `checkForAppUpdates()` when no other state matches.
- **#37B**: Flash-usb errors containing "hardware" or "scan" no longer falsely match `hardware_scan_failed`. Hardware scan classifier narrowed to actual scan/detection context only.
- **#37C**: Compound diskpart + Format-Volume failures now report both stages failed. Generic diskpart fallback includes stage annotation.

## 2.7.10 - 2026-03-23

### EFI Generation fixes for Coffee Lake, Z390, and Tahoe
- SIP disabled (csr-active-config /w8AAA==) for the Coffee Lake and newer path used at the time.
- Dual-boot safety: Set UpdateSMBIOSMode to 'Custom' to prevent SMBIOS leaking into Windows.
- Intel NIC stability: Added dk.e1000=0 boot-arg for I219/I225 controllers.
- RTC stability: DisableRtcChecksum=true for Z390/Z370 boards (Fixes BIOS resets).
- Added USBInjectAll.kext for Intel desktop systems to ensure USB port enumeration.
- Added FixupAppleEfiImages quirk for Tahoe (26+) on Coffee Lake and newer.

## 2.7.9 - 2026-03-23

### Simulation and Kext Probing
- Fix simulation hard-blocking on directUrl probe failures (NootRX/NootedRed).
- directUrl unreachable now results in 'may_fail' certainty instead of 'will_fail', allowing build to proceed with warnings.

## 2.7.8 - 2026-03-23

### Kext Fetcher fixes
- Fix NootedRed hard-fail by adding nightly.link direct URL fallback.
- Fix [object Object] error string in kext fetcher logs.

## 2.7.7 - 2026-03-23

### Reference Audit & SSDT Updates
- Added SSDT-RHUB for Alder/Raptor Lake and Comet Lake Z490 boards.
- Added ECEnabler.kext to laptop profiles.
- Added ECEnabler, SMCProcessor, SMCSuperIO, IntelMausi to kext registry.

## 2.7.6 - 2026-03-23

### EFI generator hardening
- Corrected ig-platform-ids, quirks, audio path, and SSDT coverage.
- Fix flash error routing and updater state polling bugs.

## 2.7.4 - 2026-03-23

### In-app MBR to GPT conversion
- Added an in-app destructive conversion path for selected USB targets that are still MBR, so the app can erase them, convert them to GPT, and leave behind a FAT32 `OPENCORE` volume instead of forcing a manual shell step first.
- Reused the same Windows GPT/FAT32 preparation logic for both direct conversion and flash preparation so the diskpart path stays consistent across both flows.
- Tightened reuse rules so an existing `OPENCORE` volume is only reused when the disk itself already reports GPT, preventing an MBR disk from slipping through on label alone.

## 2.7.3 - 2026-03-23

### Updater install / relaunch fix
- Downloaded updates now persist as a real staged updater session instead of living only in memory, so reopening the app no longer drops back into a fake “download again” loop.
- Windows installer handoff now records the pending install, closes the app only after a valid detached worker is launched, and relaunches the app after a successful silent install.
- Startup reconciliation now distinguishes applied, failed, interrupted, stale, and already-installed update states and restores the correct updater UI instead of falling back to a generic idle/download state.
- The updater panel now shows an explicit “Applying update…” state while install handoff is in progress.

## 2.7.2 - 2026-03-23

### Windows flash error-surface fix
- The Windows flash watchdog no longer fails an active USB flash after 60 seconds just because a long-running child process is still copying data without app-level progress updates.
- Stalled or cancelled Windows flash tasks no longer fall back to generic USB/admin failure guidance when the real problem is task state handling.
- Flash prepare blockers now stay classified as BIOS, compatibility, or disk-selection/identity precondition failures instead of surfacing as generic USB write failures.
- Diagnostics now retain the selected disk context for prepare-time flash failures, even if the destructive write never starts.

## 2.5.6 - 2026-03-22

### Windows flash-prep correctness fix
- Made the Windows `diskpart` prep script explicit by re-selecting the created partition before formatting and assigning it, instead of relying on implicit focus.
- Replaced the old “any partition exists?” + label-only lookup path with deterministic partition-state inspection on the selected disk after `diskpart`.
- Flash prep now distinguishes real stage failures on Windows: partition creation, FAT32 format, drive-letter assignment, and OPENCORE label lookup.
- Added a partition-based fallback when Windows creates the right FAT32 partition and drive letter but label lookup lags or comes back empty, so that case no longer masquerades as partition creation failure.

### Release workflow fix
- Fixed the direct `gh release create` publish step by passing the repository explicitly in the publish job, which runs without a checked-out `.git` directory.

## 2.5.4 - 2026-03-22

### Release workflow cleanup
- Replaced the Node 20-only release-publish action with a direct `gh release create` step so the release workflow no longer depends on a deprecated Node 20 action.

## 2.5.3 - 2026-03-22

### GitHub rename follow-up
- Updated release, issue, homepage, and updater lookup URLs to the live `redpersongpt/OpCore-OneClick` repo after the GitHub repo rename landed.
- Kept the existing `appId` and persisted `userData` path unchanged, but stopped relying on GitHub's redirect for updater checks.

## 2.5.2 - 2026-03-22

### SSDT sourcing follow-up
- Fixed the SSDT source-policy regression in the in-progress follow-up patch so the Electron build path matches the source-policy module again.
- Added explicit source coverage for the shipped AMD desktop, Coffee Lake, Alder Lake, and Raptor Lake SSDT sets.
- EFI build now fails clearly if a required SSDT has no supported source policy instead of falling into a type/runtime mismatch.

### Release workflow cleanup
- Updated the release workflow action versions to current Node 24-capable majors to clear the GitHub Actions Node 20 deprecation warnings from the release pipeline.

## 2.5.1 - 2026-03-22

### Product rebrand
- The app is now branded as `OpCore-OneClick` across the packaged app, window title, diagnostics, support logs, updater copy, and CLI usage text.
- Existing updater/release continuity was preserved. The app still checks releases from `redpersongpt/macOS-One-Click` because the GitHub repo slug is unchanged.
- Internal compatibility-sensitive paths were intentionally kept where needed. The existing `appId`, persisted `userData` path, and legacy `macos-oneclick` CLI alias remain in place for continuity.

## 2.5.0 - 2026-03-22

### Linux privilege model rewrite (#18)
- The app no longer tells Linux users to run the entire GUI as root. Disk operations now use pkexec (polkit) for per-command elevation, the same model macOS uses with system prompts.
- Removed `--no-sandbox` from default Linux executable args. The auto no-sandbox workaround is kept only for backwards compatibility when already running as root.
- Updated all privilege-related error messages, suggestions, and remediations to say "install polkit" instead of "run with sudo."

### CLI support (#14)
- Added a headless CLI entry point (`opcore-oneclick`, legacy alias `macos-oneclick`, or `node dist-electron/electron/cli.js`).
- Commands: `scan`, `compatible`, `report`, `matrix`, `version`.
- JSON (`--json`) and human-readable output. Correct exit codes (0=ok, 1=error/blocked, 2=usage).
- `--target` flag for specifying macOS version on `compatible` and `report` commands.
- Read-only — destructive operations (flash/build) require the GUI.

### Architecture cleanup
- Extracted `detectCpuGeneration`, `detectArchitecture`, `mapDetectedToProfile` from main.ts into `electron/hardwareMapper.ts` so both the Electron app and CLI share the same mapping logic.

## 2.4.7 - 2026-03-22

### Windows flash and GPT detection fix (#15, #16, #17)
- Fixed GPT detection on Windows: `Get-Disk` now targets the specific disk number and wraps in try/catch so GPT drives are no longer misreported as "unknown partition table."
- Improved diskpart error handling: silent `.catch(() => {})` on drive-letter assignment replaced with logged error path; retry window widened from 12×500ms to 20×400ms.
- Final flash error now distinguishes "partition exists but no letter" from "no partition created at all."
- Added structured error entries for diskpart prep failure and drive-letter assignment failure with actionable remediation copy.
- SMBIOS recomputed on target OS change so Tahoe builds get the correct model.
- SSDT sourcing reads real AML from OpenCore package instead of empty placeholder files.
- VersionStep: "Use {version}" vs "Continue with {version}" button logic; cursor-pointer on all interactive buttons.
- Resource plan no longer blanks while a new plan loads — keeps previous plan visible.
- Recovery download step shows accurate 700 MB copy instead of implying full OS size.

### Test coverage
- Added 7 new test files covering diskOps safety commands, structured error classification, flash safety gates, kext source policy, release flow SMBIOS, config generator, and VersionStep button states.

## 2.4.6 - 2026-03-22

### Codeless kext validation fix (#13)
- Fixed EFI build failing on codeless kexts like AppleMCEReporterDisabler that have only an Info.plist and no binary in Contents/MacOS. Both the build validator and the install validator now recognize codeless kexts as valid.

## 2.4.5 - 2026-03-22

### UI layout and polish (#10)
- Rewrote the updater panel to a compact single-row layout so download/install/restart actions stay visible without scrolling.
- Removed dead blank space from compatibility matrix cards (hard min-height floor).
- Tightened spacing and shortened copy across version selection, hardware report, and resource plan screens.
- Made the landing page scrollable so the updater is never clipped below the viewport.

### Test coverage (#9, #10, #11)
- Added 83 regression tests covering updater action visibility, sidebar single-active state, resource plan persistence across Build EFI re-entry, and compatibility matrix layout invariants.

## 2.4.4 - 2026-03-22

### Windows disk and flash fixes (#9, #11)
- Fixed Windows disk identity so `PhysicalDriveN` paths are canonical end-to-end instead of mixing `diskN` aliases that broke partition-table and system-disk checks.
- Widened USB detection beyond `BusType=USB` to catch bridge-backed removable media through `InterfaceType`, `PNPDeviceID`, and `MediaType`.
- Separated partition-table errors from system-disk errors so users see the right remediation instead of a generic safety block.
- Capped FAT32 partition size on drives larger than 32 GB so `diskpart` prep does not exceed the FAT32 volume limit.
- Added a diskpart retry path for the common Windows lock/mount-handle failure.
- Restored flash authorization from saved scan artifacts on app restart so a valid session survives relaunch.

### Kext delivery, resource plan, and UI fixes (#10)
- Kext resolution now routes explicitly to bundled, GitHub, direct download, embedded fallback, or hard fail — no more fake offline stubs.
- Added direct-download paths for AMD kexts and other non-API-friendly sources.
- Resource plan persists across Build EFI re-entry when the hardware profile has not changed.
- Sidebar highlights exactly one active step instead of allowing duplicates.
- Updater polling runs only during active check/download/install states.
- Shortened recommendation, compatibility, and report copy.

## 2.3.8 - 2026-03-21

- Fixed USB flash-prep disk identity loss on Windows so valid removable targets keep a stable identity from selection through flash confirmation.
- Fixed a stale disk-info race where an older lookup could overwrite the currently selected USB target.
- Fixed Windows disk info IPC instability by degrading slow removable-media queries safely instead of failing the whole lookup.

## 2.3.6 - 2026-03-21

- Fixed the remaining EFI-build stall after BIOS Continue by auto-starting the build flow instead of landing on a second manual Begin gate.
- Prevented stale BIOS refresh responses from clearing an accepted BIOS session after Continue, so the non-destructive build path stays coherent until EFI generation starts.
- Added an in-app "Update to latest version" button that opens the latest GitHub release page from both the landing screen and the main shell.
- Timed out BIOS-state firmware probing in the main process and emitted EFI-build progress before BIOS validation so hung firmware reads fail clearly instead of leaving the build screen waiting indefinitely.
- Kept destructive safety unchanged: accepted BIOS sessions still do not unlock partitioning or flashing without a real ready BIOS state.

## 2.3.3 - 2026-03-20

- Fixed the BIOS-step recovery bug where the combined recheck/continue flow could fall into a generic unknown-error surface instead of staying in a clear BIOS-specific path.
- Split the BIOS step into distinct Recheck BIOS and Continue actions so recheck reruns firmware detection while continue uses the current known checklist state without silently probing again.
- Added BIOS-specific recovery messaging and session persistence for continuing from the current BIOS state, while keeping the later build/deploy safety gates unchanged.

## 2.3.2 - 2026-03-20

- Fixed a release-blocking EFI build pipeline bug where renderer-side step transitions could read stale state after a successful build and leave the app looking stuck instead of moving forward or failing clearly.
- Added build-flow stall detection, clearer recovery context, and richer issue-report diagnostics for stuck build, kext, and recovery phases without weakening any destructive safety checks.
- Removed the Safe / Exploratory planning-mode split and collapsed the app onto one clearer compatibility guidance path.
- Reworked macOS version selection into a calmer, more professional recommendation layout with a stronger featured starting point and cleaner state presentation.

## 2.3.1 - 2026-03-20

- Hardened packaged startup recovery so renderer/load failures surface a clean recovery path instead of raw diagnostics or blank-screen dead ends.
- Added sanitized support-log export and cleaner failure recovery messaging without changing flash, BIOS, validation, backup, or destructive authorization rules.
- Refined the macOS selection and BIOS preparation screens for calmer hierarchy, clearer recommendations, steadier back navigation, and better checklist readability.

## 2.3.0 - 2026-03-20

- Added guided fix suggestions, community match levels, likely failure points, and decision-trace context for Experimental and Risky Hackintosh paths.
- Added Safe Mode and Exploratory Mode planning surfaces so advanced users can stretch community-proven hardware paths without weakening destructive safety.
- Kept destructive write protection unchanged: flash token safety, live disk identity checks, EFI validation, BIOS readiness, backup policy, and confirmation flow are all intact.
- Preserved the packaged startup-path fix so published Windows and Linux builds do not regress into a black-screen launch failure.

## 2.2.2 - 2026-03-20

- Fixed the packaged startup path so released apps load the renderer bundle from the correct `dist/index.html` location instead of opening to a black screen.
- Fixed the Electron packaging entry so Windows and Linux packages include the correct compiled main-process bootstrap.
- Split build and packaging scripts so release packaging can target Windows and Linux without producing a macOS package.
- Moved public release packaging to native GitHub Actions runners for Windows and Linux and removed the macOS publish job from the release workflow.

## 2.2.1 - 2026-03-20

- Hardened diagnostics and issue reporting so build, validation, recovery, disk, simulation, and runtime failures produce sanitized bug-report drafts instead of leaking raw paths or identifiers.
- Sanitized structured logs and diagnostics output to remove tokens, personal paths, raw serial-like values, and full device identifiers from copied reports.
- Tightened renderer failure handling so runtime exceptions surface a stable error overlay instead of silently disappearing.
- Preserved the existing destructive safety architecture while keeping imported profiles, simulation, backup manifests, and resource plans advisory-only.
- Removed renderer-side environment-key injection and cleaned release metadata for public distribution.
