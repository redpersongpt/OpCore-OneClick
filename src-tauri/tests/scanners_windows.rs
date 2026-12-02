//! Builds the platform-independent parts of the Windows scanner (inventory
//! script and JSON mapping, Win32 buffer decoders) on every host, so they are
//! tested and linted outside Windows too. On Windows the same tests also run
//! as unit tests of the library.
#![allow(dead_code)]

mod contracts {
    pub use app_lib::contracts::*;
}

mod error {
    pub use app_lib::error::*;
}

#[path = "../src/platform"]
mod platform {
    pub mod common {
        pub use app_lib::platform::common::*;
    }

    #[path = "windows"]
    pub mod windows {
        pub mod inventory;
        pub mod raw;
    }
}

#[test]
fn hid_transport_reaches_the_laptop_profile() {
    use app_lib::domain::model::{InputBus, TouchpadVendor};
    use platform::windows::inventory::{assemble, parse, NativeFacts};
    let inventory = parse(r#"{
      "devices": [
        {"PNPDeviceID":"ACPI\\DELL081C\\1","PNPClass":"HIDClass","Service":"hidi2c"},
        {"PNPDeviceID":"HID\\VID_044E&PID_121F&Col01\\1","PNPClass":"HIDClass","HardwareID":["HID_DEVICE_UP:000D_U:0005"]},
        {"PNPDeviceID":"HID\\VID_046D&PID_C52B\\2","PNPClass":"Mouse"},
        {"PNPDeviceID":"HID\\VID_046D&PID_1234\\3","PNPClass":"Mouse"}
      ],
      "properties": [
        {"Id":"HID\\VID_044E&PID_121F&Col01\\1","Key":"DEVPKEY_Device_Parent","Data":"hid\\Composite\\1"},
        {"Id":"HID\\COMPOSITE\\1","Key":"DEVPKEY_Device_Parent","Data":"acpi\\Dell081C\\1"},
        {"Id":"HID\\VID_046D&PID_C52B\\2","Key":"DEVPKEY_Device_Parent","Data":"USB\\VID_046D&PID_C52B\\2"},
        {"Id":"HID\\VID_046D&PID_1234\\3","Key":"DEVPKEY_Device_Parent","Data":"BTHLEDEVICE\\Mouse\\3"}
      ]
    }"#).unwrap();
    let scan = assemble(&inventory, &NativeFacts::default());
    assert_eq!(scan.input.len(), 3);
    assert!(scan.input.iter().any(|device| device.bus == "usb"));
    assert!(scan.input.iter().any(|device| device.bus == "bluetooth"));
    let profile = app_lib::domain::profile::build_profile(&scan);
    assert_eq!(profile.input.touchpad_bus, Some(InputBus::I2c));
    assert_eq!(profile.input.touchpad_vendor, Some(TouchpadVendor::Alps));
    assert_eq!(profile.input.touchpad_hid.as_deref(), Some("DELL081C"));
}

#[test]
fn composite_i2c_device_keeps_keyboard_and_touch_collections() {
    use app_lib::domain::model::InputBus;
    use platform::windows::inventory::{assemble, parse, NativeFacts};

    let inventory = parse(r#"{
      "devices": [
        {"PNPDeviceID":"ACPI\\ELAN1234\\1","PNPClass":"HIDClass","Service":"hidi2c"},
        {"PNPDeviceID":"HID\\ELAN1234&Col01\\1","PNPClass":"Keyboard"},
        {"PNPDeviceID":"HID\\ELAN1234&Col02\\1","PNPClass":"Mouse"},
        {"PNPDeviceID":"HID\\ELAN1234&Col03\\1","PNPClass":"HIDClass","HardwareID":["HID_DEVICE_UP:000D_U:0005"]},
        {"PNPDeviceID":"HID\\ELAN1234&Col04\\1","PNPClass":"HIDClass","HardwareID":["HID_DEVICE_UP:000D_U:0004"]}
      ]
    }"#).unwrap();
    let scan = assemble(&inventory, &NativeFacts::default());
    let profile = app_lib::domain::profile::build_profile(&scan);
    assert_eq!(profile.input.keyboard_bus, InputBus::I2c);
    assert_eq!(profile.input.touchpad_bus, Some(InputBus::I2c));
    assert!(profile.input.has_touchscreen);
    assert_eq!(profile.input.touchscreen_bus, Some(InputBus::I2c));
    assert_eq!(scan.input.len(), 3);
}
