//! Keyboards, touchpads and other input devices: `/proc/bus/input/devices`
//! for bound devices, serio `firmware_id` for PS/2 ids and ACPI-enumerated
//! I2C clients for HID-over-I2C devices that have no driver yet.

use std::collections::HashMap;

use crate::contracts::{InputDevice, InputKind};
use crate::platform::common::{hid_input_vendor, input_collections, input_vendor};

use super::parse::{
    i2c_client_name, parse_input_devices, serio_firmware_ids, ProcInputDevice, BUS_BLUETOOTH,
    BUS_I2C, BUS_I8042, BUS_RMI, BUS_USB,
};
use super::sysfs::SysRoot;

const PROP_DIRECT: u64 = 1 << 1;
const PROP_BUTTONPAD: u64 = 1 << 2;
const PROP_TOPBUTTONPAD: u64 = 1 << 4;
const EV_REP: u64 = 1 << 20;

pub fn collect(sys: &SysRoot) -> Vec<InputDevice> {
    let text = sys
        .read_bytes("/proc/bus/input/devices")
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let mut groups: Vec<Vec<InputDevice>> = Vec::new();
    let mut clients: HashMap<String, usize> = HashMap::new();
    for device in parse_input_devices(&text.unwrap_or_default()) {
        let bus = match device.bus {
            BUS_I8042 => "ps2",
            BUS_I2C => "i2c",
            BUS_RMI => rmi_transport(sys, &device.sysfs),
            BUS_USB => "usb",
            BUS_BLUETOOTH => "bluetooth",
            _ => continue,
        };
        let kind = classify(&device);
        if kind == InputKind::Other && matches!(bus, "usb" | "bluetooth") {
            continue;
        }
        let client = if bus == "i2c" {
            i2c_client_name(&device.sysfs).or_else(|| i2c_client_name(&device.phys))
        } else {
            None
        };
        let hardware_id = if bus == "ps2" {
            serio_hardware_id(sys, &device.phys)
        } else {
            client.and_then(|name| name.split_once(':')).map(|(hid, _)| hid.to_owned())
        };
        let vendor = input_vendor(hardware_id.as_deref(), &device.name).or_else(|| {
            if !matches!(device.bus, BUS_RMI | BUS_I2C | BUS_USB) {
                return None;
            }
            hid_input_vendor(device.vendor).map(str::to_owned)
        });
        let input = InputDevice { vendor, name: device.name, kind, bus: bus.into(), hardware_id };
        if let Some(name) = client {
            let group = clients.entry(name.to_owned()).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[*group].push(input);
        } else if !groups.iter().flatten().any(|d| d.name == input.name && d.kind == kind
            && d.bus == bus && d.hardware_id == input.hardware_id)
        {
            groups.push(vec![input]);
        }
    }
    let mut out: Vec<_> = groups.into_iter().flat_map(input_collections).collect();

    // HID-over-I2C clients enumerated from ACPI but without an input device.
    for client in sys.list("/sys/bus/i2c/devices") {
        let base = format!("/sys/bus/i2c/devices/{client}");
        let Some(hid) = sys.read(&format!("{base}/firmware_node/hid")) else {
            continue;
        };
        let modalias = sys
            .read(&format!("{base}/modalias"))
            .unwrap_or_default()
            .to_ascii_uppercase();
        let hid_over_i2c = modalias.contains("PNP0C50") || modalias.contains("ACPI0C50");
        let vendor = input_vendor(Some(&hid), "");
        let already_bound = match i2c_client_name(&client) {
            Some(name) => clients.contains_key(name),
            None => out.iter().any(|d| d.bus == "i2c" && d.hardware_id.as_deref() == Some(&hid)),
        };
        if !(hid_over_i2c || vendor.is_some()) || already_bound {
            continue;
        }
        out.push(InputDevice {
            name: client,
            kind: InputKind::Other,
            bus: "i2c".into(),
            hardware_id: Some(hid),
            vendor,
        });
    }
    out
}

/// RMI is a protocol. Its parent driver identifies the physical transport.
fn rmi_transport(sys: &SysRoot, path: &str) -> &'static str {
    let Some(device) = path.strip_prefix("/devices/") else { return "rmi" };
    for parent in std::path::Path::new(device).ancestors() {
        let link = format!("/sys/devices/{}/driver", parent.display());
        match sys.link_name(&link).as_deref() {
            Some("rmi4_smbus") => return "smbus",
            Some("rmi4_i2c" | "i2c_hid_acpi" | "i2c_hid") => return "i2c",
            Some("usbhid") => return "usb",
            Some("rmi4_spi") => return "spi",
            _ => {}
        }
    }
    "rmi"
}

fn classify(device: &ProcInputDevice) -> InputKind {
    let name = device.name.to_ascii_lowercase();
    let has = |needle: &str| name.contains(needle);
    if has("touchpad")
        || has("trackpad")
        || has("touch pad")
        || has("glidepoint")
        || device.props & (PROP_BUTTONPAD | PROP_TOPBUTTONPAD) != 0
    {
        InputKind::Touchpad
    } else if has("touchscreen") || has("touch screen") || device.props & PROP_DIRECT != 0 {
        InputKind::Touchscreen
    } else if device.finger_contact {
        InputKind::Touchpad
    } else if has("mouse")
        || has("trackpoint")
        || device.handlers.iter().any(|h| h.starts_with("mouse"))
    {
        InputKind::Mouse
    } else if device.handlers.iter().any(|h| h == "kbd") && device.ev & EV_REP != 0 {
        InputKind::Keyboard
    } else {
        InputKind::Other
    }
}


/// "isa0060/serio1/input0" → first PnP id of `/sys/bus/serio/devices/serio1/firmware_id`.
/// Pass-through ports ("synaptics-pt/serio0/input0", a TrackPoint behind
/// the touchpad) number their ports locally and carry no PnP id.
fn serio_hardware_id(sys: &SysRoot, phys: &str) -> Option<String> {
    let serio = phys.strip_prefix("isa0060/")?.split('/').next()?;
    if !serio.starts_with("serio") {
        return None;
    }
    let ids =
        serio_firmware_ids(&sys.read(&format!("/sys/bus/serio/devices/{serio}/firmware_id"))?);
    ids.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::super::sysfs::fixture::Tree;
    use super::*;

    const DEVICES: &str = r#"I: Bus=0011 Vendor=0001 Product=0001 Version=ab41
N: Name="AT Translated Set 2 keyboard"
P: Phys=isa0060/serio0/input0
S: Sysfs=/devices/platform/i8042/serio0/input/input0
H: Handlers=sysrq kbd event0 leds
B: PROP=0
B: EV=120013

I: Bus=0011 Vendor=0002 Product=0007 Version=01b1
N: Name="SynPS/2 Synaptics TouchPad"
P: Phys=isa0060/serio1/input0
S: Sysfs=/devices/platform/i8042/serio1/input/input5
H: Handlers=mouse0 event5
B: PROP=5
B: EV=b

I: Bus=0018 Vendor=04f3 Product=3195 Version=0100
N: Name="ELAN0662:00 04F3:3195 Mouse"
P: Phys=i2c-ELAN0662:00
S: Sysfs=/devices/pci0000:00/0000:00:15.0/i2c_designware.0/i2c-0/i2c-ELAN0662:00/0018:04F3:3195.0001/input/input8
H: Handlers=mouse2 event8
B: PROP=0
B: EV=17

I: Bus=0011 Vendor=0002 Product=000a Version=0000
N: Name="TPPS/2 IBM TrackPoint"
P: Phys=synaptics-pt/serio0/input0
S: Sysfs=/devices/platform/i8042/serio1/serio2/input/input6
H: Handlers=mouse3 event6
B: PROP=21
B: EV=7

I: Bus=0018 Vendor=04f3 Product=3195 Version=0100
N: Name="ELAN0662:00 04F3:3195 Touchpad"
P: Phys=i2c-ELAN0662:00
S: Sysfs=/devices/pci0000:00/0000:00:15.0/i2c_designware.0/i2c-0/i2c-ELAN0662:00/0018:04F3:3195.0001/input/input9
H: Handlers=mouse1 event9
B: PROP=5
B: EV=1b

I: Bus=0003 Vendor=046d Product=c52b Version=0111
N: Name="Logitech USB Receiver Consumer Control"
P: Phys=usb-0000:00:14.0-2/input2
H: Handlers=kbd event11
B: PROP=0
B: EV=13

I: Bus=0003 Vendor=046d Product=c52b Version=0111
N: Name="Logitech USB Receiver Mouse"
P: Phys=usb-0000:00:14.0-2/input2
H: Handlers=mouse2 event12
B: PROP=0
B: EV=17

I: Bus=0019 Vendor=0000 Product=0001 Version=0000
N: Name="Power Button"
P: Phys=LNXPWRBN/button/input0
H: Handlers=kbd event3
B: PROP=0
B: EV=3
"#;

    #[test]
    fn composite_collections_keep_distinct_controls_and_acpi_instances() {
        let t = Tree::new("input-composite-clients");
        let mut records = String::new();
        for (instance, name, handlers, events) in [
            ("00", "Mouse", "mouse0", "17"),
            ("00", "Keyboard", "kbd", "100013"),
            ("00", "Touchpad", "mouse1", "1b"),
            ("00", "Touchscreen", "event3", "1b"),
            ("0a", "Mouse", "mouse2", "17"),
        ] {
            records.push_str(&format!(
                "I: Bus=0018 Vendor=04f3 Product=0001 Version=0100\nN: Name=\"{name}\"\n\
                 S: Sysfs=/devices/platform/AMDI0010:00/i2c-0/i2c-ELAN1234:{instance}/input/input1\n\
                 H: Handlers={handlers}\nB: EV={events}\n\n"
            ));
        }
        t.file("/proc/bus/input/devices", &records);
        let devices = collect(&SysRoot::new(&t.root));
        assert_eq!(devices.len(), 4);
        for kind in [InputKind::Keyboard, InputKind::Touchpad, InputKind::Touchscreen, InputKind::Mouse] {
            assert!(devices.iter().any(|d| d.kind == kind && d.hardware_id.as_deref() == Some("ELAN1234")));
        }
    }

    #[test]
    fn secondary_collection_identifies_the_touchpad_vendor() {
        let t = Tree::new("composite-touchpad");
        t.file("/proc/bus/input/devices", concat!(
            "I: Bus=0018 Vendor=0000 Product=0000 Version=0100\n",
            "N: Name=\"Mouse\"\nS: Sysfs=/devices/i2c-DELL081C:00/input/input1\n\n",
            "I: Bus=0018 Vendor=044e Product=121f Version=0100\n",
            "N: Name=\"Touchpad\"\nS: Sysfs=/devices/i2c-DELL081C:00/input/input2\n",
        ));
        let found = collect(&SysRoot::new(&t.root));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, InputKind::Touchpad);
        assert_eq!(found[0].vendor.as_deref(), Some("alps"));
    }

    #[test]
    fn classifies_laptop_input() {
        let t = Tree::new("input");
        t.file("/proc/bus/input/devices", DEVICES)
            .file(
                "/sys/bus/serio/devices/serio0/firmware_id",
                "PNP: PNP0303\n",
            )
            .file(
                "/sys/bus/serio/devices/serio1/firmware_id",
                "PNP: SYN3286 PNP0f13\n",
            )
            .file(
                "/sys/bus/i2c/devices/i2c-ELAN0662:00/firmware_node/hid",
                "ELAN0662",
            )
            .file(
                "/sys/bus/i2c/devices/i2c-ELAN0662:00/modalias",
                "acpi:ELAN0662:PNP0C50:",
            )
            .file(
                "/sys/bus/i2c/devices/i2c-SYNA7DB5:00/firmware_node/hid",
                "SYNA7DB5",
            )
            .file(
                "/sys/bus/i2c/devices/i2c-SYNA7DB5:00/modalias",
                "acpi:SYNA7DB5:PNP0C50:",
            )
            .file(
                "/sys/bus/i2c/devices/i2c-10EC5682:00/firmware_node/hid",
                "10EC5682",
            );
        let devices = collect(&SysRoot::new(&t.root));
        assert_eq!(devices[2].name, "ELAN0662:00 04F3:3195 Touchpad");
        let summary: Vec<(InputKind, &str, Option<&str>, Option<&str>)> = devices
            .iter()
            .map(|d| {
                (
                    d.kind,
                    d.bus.as_str(),
                    d.hardware_id.as_deref(),
                    d.vendor.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (InputKind::Keyboard, "ps2", Some("PNP0303"), None),
                (
                    InputKind::Touchpad,
                    "ps2",
                    Some("SYN3286"),
                    Some("synaptics")
                ),
                (InputKind::Touchpad, "i2c", Some("ELAN0662"), Some("elan")),
                (InputKind::Mouse, "ps2", None, None),
                (InputKind::Mouse, "usb", None, None),
                (InputKind::Other, "i2c", Some("SYNA7DB5"), Some("synaptics")),
            ]
        );
    }

    #[test]
    fn rmi_devices_follow_the_transport_driver() {
        for (driver, bus) in [("rmi4_smbus", "smbus"), ("rmi4_i2c", "i2c"), ("usbhid", "usb"), ("rmi4_spi", "spi"), ("rmi4", "rmi")] {
            let t = Tree::new("input-rmi");
            t.link("/sys/devices/controller/client/driver", &format!("/sys/bus/i2c/drivers/{driver}"));
            t.file("/proc/bus/input/devices", "I: Bus=001d Vendor=06cb Product=0001 Version=0000\nN: Name=\"Generic touchpad\"\nS: Sysfs=/devices/controller/client/rmi4-00/input/input6\n");
            let devices = collect(&SysRoot::new(&t.root));
            assert_eq!(devices[0].bus, bus, "{driver}");
            assert_eq!(devices[0].vendor.as_deref(), Some("synaptics"));
        }
    }

    #[test]
    fn unnamed_contact_devices_use_kernel_capabilities() {
        let width = usize::BITS as usize;
        let mut key = vec![0usize; 0x14a / width + 1];
        for code in [0x145, 0x14a] {
            key[code / width] |= 1 << (code % width);
        }
        let key = key.iter().rev().map(|word| format!("{word:x}")).collect::<Vec<_>>().join(" ");
        for (props, keys, kind) in [(0, key.as_str(), InputKind::Touchpad), (2, &key, InputKind::Touchscreen), (16, "0", InputKind::Touchpad)] {
            let text = format!("I: Bus=0018 Vendor=06cb Product=0001 Version=0000\nB: KEY={keys}\nB: PROP={props:x}\nH: Handlers=mouse0 event0");
            assert_eq!(classify(&parse_input_devices(&text)[0]), kind);
        }
    }

    #[test]
    fn missing_procfs_gives_empty_list() {
        let t = Tree::new("input-empty");
        assert!(collect(&SysRoot::new(&t.root)).is_empty());
    }
}
