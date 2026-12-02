//! Import a codeless USBToolBox map for a particular PC. Only the property
//! list is stored in the build options; the build never needs the source folder.

use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::path::Path;

use plist::{Dictionary, Value};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::AppError;

pub const BUNDLE: &str = "UTBMap.kext";
pub const ID: &str = "UTBMap";
pub const BUNDLE_ID: &str = "com.dhinakg.USBToolBox.map";
const DRIVER: &str = "com.dhinakg.USBToolBox.kext";
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "BuildOptions.ts")]
pub struct UsbMapInfo {
    pub plist: String,
    pub controllers: u32,
    pub ports: u32,
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::new("USB_MAP_INVALID", message).recoverable()
}

fn text<'a>(dict: &'a Dictionary, key: &str) -> Option<&'a str> {
    dict.get(key)?
        .as_string()
        .filter(|value| !value.trim().is_empty())
}

fn number(dict: &Dictionary, key: &str) -> Option<u32> {
    let bytes = dict.get(key)?.as_data()?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn controller_match(controller: &Dictionary) -> bool {
    let named = text(controller, "IONameMatch")
        .is_some_and(|name| name.len() <= 4 && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'));
    let path =
        text(controller, "IOPathMatch").is_some_and(|path| path.contains('/') && !path.contains(['*', '?']));
    let pci_id = text(controller, "IOPCIPrimaryMatch")
        .and_then(|id| id.strip_prefix("0x"))
        .is_some_and(|id| id.len() == 8 && id.bytes().all(|c| c.is_ascii_hexdigit()));
    let property = controller.get("IOPropertyMatch").and_then(Value::as_dictionary);
    let address = property.is_some_and(|p| {
        if number(p, "bus-number").is_some_and(|n| n <= 255) {
            return true;
        }
        let Some(bdf) = text(p, "pcidebug") else {
            return false;
        };
        let mut fields = bdf.split(':');
        [255, 31, 7].into_iter().all(|max| {
            fields
                .next()
                .and_then(|s| s.parse::<u16>().ok())
                .is_some_and(|n| n <= max)
        }) && fields.next().is_none()
    });
    named || path || pci_id || address
}

fn check_controller(name: &str, controller: &Dictionary) -> Result<u32, AppError> {
    if text(controller, "IOClass") != Some("USBToolBox")
        || text(controller, "CFBundleIdentifier") != Some(DRIVER)
        || text(controller, "IOProviderClass") != Some("IOPCIDevice")
        || text(controller, "IOMatchCategory") != Some("USBToolBox")
    {
        return Err(invalid(format!(
            "{name} is not a USBToolBox PCI controller. Choose a UTBMap made for this PC."
        )));
    }
    if !controller_match(controller) {
        return Err(invalid(format!("{name} has no controller-specific match.")));
    }
    let settings = controller
        .get("IOProviderMergeProperties")
        .and_then(Value::as_dictionary)
        .ok_or_else(|| invalid(format!("{name} has no USB port map.")))?;
    let ports = settings
        .get("ports")
        .and_then(Value::as_dictionary)
        .ok_or_else(|| invalid(format!("{name} has no ports dictionary.")))?;
    if ports.len() > 15 {
        return Err(invalid(format!(
            "{name} has {} enabled ports; keep at most 15 per controller.",
            ports.len()
        )));
    }
    let limit = number(settings, "port-count")
        .filter(|limit| *limit <= 255)
        .ok_or_else(|| invalid(format!("{name} has an invalid port-count.")))?;
    let mut indices = HashSet::new();
    for (label, value) in ports {
        let port = value
            .as_dictionary()
            .ok_or_else(|| invalid(format!("{name}/{label} is not a port dictionary.")))?;
        let index = number(port, "port")
            .filter(|n| (1..=limit).contains(n))
            .ok_or_else(|| invalid(format!("{name}/{label} is outside the controller's port-count.")))?;
        if !indices.insert(index) {
            return Err(invalid(format!("{name} maps port {index} more than once.")));
        }
        if !port
            .get("UsbConnector")
            .and_then(Value::as_unsigned_integer)
            .is_some_and(|n| n <= 255)
        {
            return Err(invalid(format!("{name}/{label} has no valid UsbConnector.")));
        }
    }
    Ok(ports.len() as u32)
}

pub fn inspect(bytes: &[u8]) -> Result<UsbMapInfo, AppError> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid("The USB map exceeds 1 MiB."));
    }
    let value = Value::from_reader(Cursor::new(bytes))
        .map_err(|_| invalid("Cannot read the USB map as a property list."))?;
    let info = value
        .as_dictionary()
        .ok_or_else(|| invalid("The USB map must contain a dictionary."))?;
    if text(info, "CFBundlePackageType") != Some("KEXT")
        || text(info, "CFBundleIdentifier") != Some(BUNDLE_ID)
        || info
            .keys()
            .any(|k| k.starts_with("CFBundleExecutable") || k.starts_with("IOKitPersonalities_"))
    {
        return Err(invalid("Choose the codeless UTBMap.kext produced for this PC."));
    }
    let personalities = info
        .get("IOKitPersonalities")
        .and_then(Value::as_dictionary)
        .ok_or_else(|| invalid("The USB map has no IOKitPersonalities."))?;
    let mut ports = 0;
    for (name, personality) in personalities {
        let controller = personality
            .as_dictionary()
            .ok_or_else(|| invalid(format!("{name} is not a controller dictionary.")))?;
        ports += check_controller(name, controller)?;
    }
    if ports == 0 {
        return Err(invalid("The map does not enable any USB ports."));
    }
    let mut clean = Dictionary::new();
    for key in [
        "CFBundleIdentifier",
        "CFBundleName",
        "CFBundleVersion",
        "CFBundleShortVersionString",
        "CFBundlePackageType",
        "CFBundleInfoDictionaryVersion",
        "OSBundleRequired",
    ] {
        if let Some(value) = text(info, key) {
            clean.insert(key.to_owned(), Value::String(value.to_owned()));
        }
    }
    if text(&clean, "CFBundleVersion").is_none() {
        return Err(invalid("The USB map has no CFBundleVersion."));
    }
    let version = match info.get("OSBundleLibraries") {
        Some(libraries) => libraries
            .as_dictionary()
            .filter(|libs| libs.len() == 1)
            .and_then(|libs| text(libs, DRIVER))
            .ok_or_else(|| invalid("The map must depend only on USBToolBox.kext."))?,
        None => "1.0.0",
    };
    let mut libraries = Dictionary::new();
    libraries.insert(DRIVER.into(), Value::String(version.into()));
    clean.insert("OSBundleLibraries".into(), Value::Dictionary(libraries));
    clean.insert(
        "IOKitPersonalities".into(),
        Value::Dictionary(personalities.clone()),
    );
    let mut xml = Vec::new();
    Value::Dictionary(clean)
        .to_writer_xml(&mut xml)
        .map_err(|_| invalid("Cannot write the USB map."))?;
    if xml.len() > MAX_BYTES {
        return Err(invalid("The USB map exceeds 1 MiB as XML."));
    }
    Ok(UsbMapInfo {
        plist: String::from_utf8(xml).map_err(|_| invalid("Cannot encode the USB map."))?,
        controllers: personalities.len() as u32,
        ports,
    })
}

pub fn read(folder: &Path) -> Result<UsbMapInfo, AppError> {
    let bundle = if folder
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("kext"))
    {
        folder.to_path_buf()
    } else {
        folder.join(BUNDLE)
    };
    let path = bundle.join("Contents/Info.plist");
    if !path.is_file() {
        return Err(invalid("Select UTBMap.kext or the folder containing it."));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    inspect(&bytes)
}
