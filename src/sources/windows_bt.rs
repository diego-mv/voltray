//! Any Bluetooth device whose battery Windows itself knows, classic or low energy.

use crate::domain::{Kind, Link, Reading};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPROPTYPE, DEVPROP_TYPE_BYTE};
use windows::Win32::Foundation::DEVPROPKEY;
use windows::core::{GUID, PCWSTR};

const fn key(fmtid: u128, pid: u32) -> DEVPROPKEY {
    DEVPROPKEY { fmtid: GUID::from_u128(fmtid), pid }
}
const BATTERY: DEVPROPKEY = key(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5, 2);
const CONNECTED: DEVPROPKEY = key(0x83DA6326_97A6_4088_9453_A1923F573B29, 15);
const CLASS_OF_DEVICE: DEVPROPKEY = key(0xA35996AB_11CF_4935_8B61_A6761081ECDF, 10);
const FRIENDLY_NAME: DEVPROPKEY = key(0xA45C254E_DF1C_4EFD_8020_67D146A850E0, 14);

pub fn poll() -> Vec<Reading> {
    // Low energy first: it reports 1% steps where hands-free headsets report 10%.
    ["BTHLE", "BTHLEDEVICE", "BTHENUM"].into_iter().flat_map(poll_enumerator).collect()
}

fn poll_enumerator(enumerator: &str) -> Vec<Reading> {
    let nodes = list(enumerator);
    // Names, class and connection state live on the root node, not on the service
    // node that carries the battery level.
    let mut roots = nodes.clone();
    if enumerator == "BTHLEDEVICE" {
        roots.extend(list("BTHLE"));
    }
    nodes
        .iter()
        .filter_map(|id| {
            let level = property(id, &BATTERY).filter(|(t, _)| *t == DEVPROP_TYPE_BYTE)?.1[0];
            let address = address(id)?;
            let root = roots.iter().find(|r| r.contains(&format!("DEV_{address}")))?;
            // Windows keeps the last level of a disconnected device forever.
            let connected = property(root, &CONNECTED).is_some_and(|(_, v)| v.first().is_some_and(|b| *b != 0));
            if !connected || level > 100 {
                return None;
            }
            let name = string(property(root, &FRIENDLY_NAME)?.1);
            let class = property(root, &CLASS_OF_DEVICE)
                .and_then(|(_, v)| Some(u32::from_le_bytes(v.get(..4)?.try_into().ok()?)));
            let kind = classify(class, &name);
            Some(Reading { id: format!("bt:{address}"), name, kind, level, charging: false, parts: vec![], link: Link::Bluetooth })
        })
        .collect()
}

/// Finds the 12-digit Bluetooth address inside a device instance id.
fn address(id: &str) -> Option<String> {
    id.split(['\\', '&', '_']).find(|s| s.len() == 12 && s.bytes().all(|b| b.is_ascii_hexdigit())).map(str::to_string)
}

fn classify(class: Option<u32>, name: &str) -> Kind {
    if let Some(c) = class.filter(|c| *c != 0) {
        let minor = c >> 2 & 0x3f;
        match c >> 8 & 0x1f {
            2 => return Kind::Phone,
            4 => return Kind::Headphones,
            5 if matches!(minor & 0x0f, 1 | 2) => return Kind::Gamepad,
            5 if minor & 0x20 != 0 => return Kind::Mouse,
            5 if minor & 0x10 != 0 => return Kind::Keyboard,
            _ => {}
        }
    }
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["phone", "galaxy s", "pixel"]) {
        Kind::Phone
    } else if has(&["buds", "airpods"]) {
        Kind::Earbuds
    } else if has(&["wh-", "headset", "headphone"]) {
        Kind::Headphones
    } else if has(&["controller", "gamepad", "xbox"]) {
        Kind::Gamepad
    } else if has(&["keyboard", "keys"]) {
        Kind::Keyboard
    } else if has(&["mouse", "mx "]) {
        Kind::Mouse
    } else {
        Kind::Other
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn string(bytes: Vec<u8>) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units).trim_end_matches('\0').to_string()
}

fn list(enumerator: &str) -> Vec<String> {
    let filter = wide(enumerator);
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0;
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, PCWSTR(filter.as_ptr()), flags) != CR_SUCCESS {
            return vec![];
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(PCWSTR(filter.as_ptr()), &mut buf, flags) != CR_SUCCESS {
            return vec![];
        }
        buf.split(|c| *c == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf16_lossy(s).to_uppercase()).collect()
    }
}

fn property(id: &str, key: &DEVPROPKEY) -> Option<(DEVPROPTYPE, Vec<u8>)> {
    let id = wide(id);
    let mut node = 0;
    let mut kind = DEVPROPTYPE::default();
    let mut buf = vec![0u8; 512];
    let mut len = buf.len() as u32;
    unsafe {
        if CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS
            || CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(buf.as_mut_ptr()), &mut len, 0) != CR_SUCCESS
        {
            return None;
        }
    }
    buf.truncate(len as usize);
    (!buf.is_empty()).then_some((kind, buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_address_in_every_instance_id_shape() {
        let expected = Some("AABBCCDDEEFF".to_string());
        assert_eq!(address(r"BTHLE\DEV_AABBCCDDEEFF\7&1234ABCD&0&AABBCCDDEEFF"), expected);
        assert_eq!(address(r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_VID&0001\7&1&0&AABBCCDDEEFF_C00000000"), expected);
        assert_eq!(address(r"BTHENUM\OTHER\1"), None);
    }

    #[test]
    fn classifies_by_class_of_device_then_name() {
        assert_eq!(classify(Some(0x240404), "WH-ULT900N"), Kind::Headphones);
        assert_eq!(classify(Some(0x002508), "Wireless Controller"), Kind::Gamepad);
        assert_eq!(classify(Some(0x002580), "M720"), Kind::Mouse);
        assert_eq!(classify(None, "iPhone de Diego"), Kind::Phone);
        assert_eq!(classify(None, "Unknown"), Kind::Other);
    }
}
