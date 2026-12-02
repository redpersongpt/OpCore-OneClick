//! Graphics drivers installed in macOS after booting Recovery on the firmware framebuffer.

use super::super::model::{GpuFamily, GpuVendor, MacOsVersion, ProfileGpu};
use super::parse_hex16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
pub enum ExternalDriver {
    NvidiaMetal,
    Radeonized,
    WhateverXe,
}

impl ExternalDriver {
    pub fn requirements(self, target: MacOsVersion) -> &'static str {
        match self {
            Self::NvidiaMetal => "The NVIDIA Metal driver requires macOS 15.5 or newer on Sequoia, or macOS 26. The installer uses the firmware framebuffer. Connect the monitor to this card, enable Above 4G Decoding and use UEFI with CSM off. Hardware validation varies by card and display wiring.",
            Self::Radeonized => "The Rembrandt driver targets Sequoia and Tahoe. Its reference laptop ran Tahoe 26.7 with the internal display connected to the iGPU in firmware Eco mode. Recovery uses the firmware framebuffer. The driver needs the machine’s own VFCT video BIOS. External USB-C display output is unverified on this configuration.",
            Self::WhateverXe => match target {
                MacOsVersion::BigSur => "WhateverXe requires Big Sur 11.7.11.",
                MacOsVersion::Monterey => "WhateverXe requires Monterey 12.7.6.",
                MacOsVersion::Ventura => "WhateverXe requires Ventura 13.7.8.",
                MacOsVersion::Sonoma => "WhateverXe requires Sonoma 14.8.9.",
                MacOsVersion::Sequoia => "WhateverXe requires Sequoia 15.8.x.",
                MacOsVersion::Tahoe => "WhateverXe requires Tahoe 26.7 or newer.",
                _ => "This release has no matching WhateverXe graphics package.",
            },
        }
    }

    pub fn install_step(self) -> (&'static str, &'static str) {
        match self {
            Self::NvidiaMetal => ("Install the NVIDIA Metal driver in macOS",
                "Keep the installer EFI as a recovery copy. After reaching the desktop, follow the NullMoth NVIDIA Metal driver instructions for your exact card and macOS build. Its kernel extensions and Metal bundle belong on the macOS volume. Check Metal support in System Information after restarting."),
            Self::Radeonized => ("Finish Radeon 660M or 680M graphics setup",
                "Keep the installer USB as a fallback. On the installed system, use the matching RBAMDFramebuffer from the exported Radeonized package and follow its auxiliary kernel collection and security requirements. Then enable the prepared RembrandtGPU entry after Lilu in the internal EFI. Check panel brightness and Metal after restarting."),
            Self::WhateverXe => ("Finish Intel Xe graphics setup",
                "The installer boots on the firmware framebuffer. Keep that EFI as a recovery copy. Set up the matching WhateverXe extension and WhateverXe Graphics package for the installed macOS build. Check the panel, external display ports, brightness and Metal after restarting."),
        }
    }
}

/// PCI display devices in the NVIDIA 620.70.06 table used by driver release 3.1.
/// Compute-only devices and Volta are outside this list.
const NVIDIA_DISPLAY_IDS: &[u16] = &[
    0x1E02, 0x1E04, 0x1E07, 0x1E30, 0x1E36, 0x1E78, 0x1E81, 0x1E82, 0x1E84, 0x1E87,
    0x1E89, 0x1E90, 0x1E91, 0x1E93, 0x1EB0, 0x1EB1, 0x1EB5, 0x1EB6, 0x1EC2, 0x1EC7,
    0x1ED0, 0x1ED1, 0x1ED3, 0x1EF5, 0x1F02, 0x1F03, 0x1F06, 0x1F07, 0x1F08, 0x1F0A,
    0x1F10, 0x1F11, 0x1F12, 0x1F14, 0x1F15, 0x1F36, 0x1F42, 0x1F47, 0x1F50, 0x1F51,
    0x1F54, 0x1F55, 0x1F76, 0x1F82, 0x1F83, 0x1F91, 0x1F95, 0x1F96, 0x1F97, 0x1F98,
    0x1F99, 0x1F9C, 0x1F9D, 0x1F9F, 0x1FA0, 0x1FB0, 0x1FB1, 0x1FB2, 0x1FB6, 0x1FB7,
    0x1FB8, 0x1FB9, 0x1FBA, 0x1FBB, 0x1FBC, 0x1FDD, 0x1FF0, 0x1FF2, 0x1FF9, 0x2182,
    0x2184, 0x2187, 0x2188, 0x2191, 0x2192, 0x21C4, 0x21D1, 0x2203, 0x2204, 0x2206,
    0x2207, 0x2208, 0x220A, 0x2216, 0x2230, 0x2231, 0x2232, 0x2233, 0x2235, 0x2414,
    0x2420, 0x2438, 0x2460, 0x2482, 0x2484, 0x2486, 0x2487, 0x2488, 0x2489, 0x249C,
    0x249D, 0x24A0, 0x24B0, 0x24B1, 0x24B6, 0x24B7, 0x24B8, 0x24B9, 0x24BA, 0x24BB,
    0x24C7, 0x24C9, 0x24DC, 0x24DD, 0x24E0, 0x24FA, 0x2503, 0x2504, 0x2507, 0x2508,
    0x2520, 0x2521, 0x2523, 0x2531, 0x2544, 0x2560, 0x2563, 0x2571, 0x2582, 0x2584,
    0x25A0, 0x25A2, 0x25A5, 0x25A6, 0x25A7, 0x25A9, 0x25AA, 0x25AB, 0x25AC, 0x25AD,
    0x25B0, 0x25B2, 0x25B8, 0x25B9, 0x25BA, 0x25BB, 0x25BC, 0x25BD, 0x25E0, 0x25E2,
    0x25E5, 0x25EC, 0x25ED, 0x25F9, 0x25FA, 0x25FB, 0x2684, 0x2685, 0x2689, 0x26B1,
    0x26B2, 0x26B3, 0x26B5, 0x2702, 0x2704, 0x2705, 0x2709, 0x2717, 0x2730, 0x2757,
    0x2770, 0x2782, 0x2783, 0x2786, 0x2788, 0x27A0, 0x27B0, 0x27B1, 0x27B2, 0x27BA,
    0x27BB, 0x27E0, 0x27FB, 0x2803, 0x2805, 0x2808, 0x2820, 0x2822, 0x2838, 0x2860,
    0x2882, 0x28A0, 0x28A1, 0x28A3, 0x28B0, 0x28B8, 0x28B9, 0x28BA, 0x28BB, 0x28E0,
    0x28E1, 0x28E3, 0x28F8, 0x2B85, 0x2B87, 0x2B8C, 0x2BB1, 0x2BB3, 0x2BB4, 0x2BB5,
    0x2BB9, 0x2BBD, 0x2C02, 0x2C05, 0x2C09, 0x2C18, 0x2C19, 0x2C31, 0x2C33, 0x2C34,
    0x2C38, 0x2C39, 0x2C3A, 0x2C58, 0x2C59, 0x2C77, 0x2C79, 0x2D04, 0x2D05, 0x2D18,
    0x2D19, 0x2D30, 0x2D39, 0x2D58, 0x2D59, 0x2D79, 0x2D83, 0x2D98, 0x2DB8, 0x2DB9,
    0x2DD8, 0x2DF9, 0x2E03, 0x2E06, 0x2E12, 0x2E13, 0x2F04, 0x2F06, 0x2F18, 0x2F38,
    0x2F58,
];

/// Physical PCI IDs with a display backend in WhateverXe 0.8.7.
fn xe_display_id(id: u16) -> bool {
    matches!(id,
        0x9A40 | 0x9A49 | 0x9A59 | 0x9A60 | 0x9A68 | 0x9A70 | 0x9A78 | 0x9AC0 | 0x9AC9 | 0x9AD9 | 0x9AF8
        | 0x46D0..=0x46D4 | 0x4626 | 0x4628 | 0x462A | 0x46A0..=0x46A3 | 0x46A6 | 0x46A8 | 0x46AA
        | 0x46B0..=0x46B3 | 0x46C0..=0x46C3 | 0xA720 | 0xA7A0 | 0xA7A8 | 0xA7AA | 0xA7AB | 0xA721
        | 0xA7A1 | 0xA7A9 | 0xA7AC | 0xA7AD | 0x4680 | 0x4682 | 0x4688 | 0x468A | 0x468B | 0x4690
        | 0x4692 | 0x4693 | 0xA780..=0xA783 | 0xA788..=0xA78B)
}

pub fn external_driver(gpu: &ProfileGpu, target: MacOsVersion) -> Option<ExternalDriver> {
    let vendor = parse_hex16(gpu.vendor_id.as_deref()?)?;
    let device = parse_hex16(gpu.device_id.as_deref()?)?;
    match (vendor, gpu.vendor, gpu.family) {
        (0x10DE, GpuVendor::Nvidia, GpuFamily::NvidiaModern)
            if !gpu.is_igpu && target >= MacOsVersion::Sequoia && NVIDIA_DISPLAY_IDS.binary_search(&device).is_ok() =>
            Some(ExternalDriver::NvidiaMetal),
        (0x1002, GpuVendor::Amd, GpuFamily::AmdApuRdna)
            if gpu.is_igpu && device == 0x1681 && matches!(target, MacOsVersion::Sequoia | MacOsVersion::Tahoe) =>
            Some(ExternalDriver::Radeonized),
        (0x8086, GpuVendor::Intel, GpuFamily::IntelXe | GpuFamily::IntelLowPower)
            if gpu.is_igpu && target >= MacOsVersion::BigSur && xe_display_id(device) => Some(ExternalDriver::WhateverXe),
        _ => None,
    }
}
