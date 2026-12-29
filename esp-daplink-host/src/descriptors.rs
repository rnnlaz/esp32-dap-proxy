pub const USBIP_PATH: &str = "/sys/v_cmsisdap";
pub const USBIP_BUSID: &str = "1-1";

pub const VID: u16 = 0x1209;
pub const PID: u16 = 0x0001;
pub const BCD_DEVICE: u16 = 0x0200;

pub const VENDOR: &str = "esp-daplink";
pub const PRODUCT: &str = "ESP-DAPLink CMSIS-DAP v2";
pub const SERIAL: &str = "ESP32-DAPLINK-0001";
pub const INTERFACE: &str = "CMSIS-DAP v2";

pub const DEVICE_DESCRIPTOR: &[u8] = &[
    18,
    0x01,
    0x00,
    0x02,
    0x00,
    0x00,
    0x00,
    64,
    (VID & 0xff) as u8,
    (VID >> 8) as u8,
    (PID & 0xff) as u8,
    (PID >> 8) as u8,
    (BCD_DEVICE & 0xff) as u8,
    (BCD_DEVICE >> 8) as u8,
    1,
    2,
    3,
    1,
];

// Config (9) + CMSIS-DAP v2 vendor interface (9) + EP1 OUT bulk (7) + EP1 IN bulk (7) = 32 bytes.
pub const CONFIG_DESCRIPTOR: &[u8] = &[
    9, 0x02, 32, 0x00, 1, 1, 0, 0x80, 250, 9, 0x04, 0, 0, 2, 0xff, 0x00, 0x00, 4, 7, 0x05, 0x01,
    0x02, 0x00, 0x02, 0, 7, 0x05, 0x81, 0x02, 0x00, 0x02, 0,
];

pub const LANGID_DESCRIPTOR: &[u8] = &[4, 0x03, 0x09, 0x04];

pub fn string_descriptor(index: u8) -> Option<Vec<u8>> {
    let s = match index {
        0 => return Some(LANGID_DESCRIPTOR.to_vec()),
        1 => VENDOR,
        2 => PRODUCT,
        3 => SERIAL,
        4 => INTERFACE,
        _ => return None,
    };
    let units: Vec<u16> = s.encode_utf16().collect();
    let total_len = 2usize.checked_add(units.len() * 2)?;
    let total_len = u8::try_from(total_len).ok()?;
    let mut out = Vec::with_capacity(total_len as usize);
    out.push(total_len);
    out.push(0x03);
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::CONFIG_DESCRIPTOR;
    use super::DEVICE_DESCRIPTOR;
    use super::LANGID_DESCRIPTOR;
    use super::VENDOR;
    use super::string_descriptor;

    #[test]
    fn descriptor_lengths_match_headers() {
        assert_eq!(DEVICE_DESCRIPTOR[0] as usize, DEVICE_DESCRIPTOR.len());
        let total_len = u16::from_le_bytes([CONFIG_DESCRIPTOR[2], CONFIG_DESCRIPTOR[3]]);
        assert_eq!(total_len as usize, CONFIG_DESCRIPTOR.len());
    }

    #[test]
    fn string_descriptor_encoding() {
        assert_eq!(string_descriptor(0).as_deref(), Some(LANGID_DESCRIPTOR));
        let vendor = string_descriptor(1).unwrap();
        assert_eq!(vendor[0] as usize, vendor.len());
        assert_eq!(vendor[1], 0x03);
        assert_eq!(vendor.len(), 2 + VENDOR.len() * 2);
        assert!(string_descriptor(5).is_none());
    }
}
