//! Minimal EDID parser: vendor, product and serial number.

/// Relevant information from a 128-byte EDID block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdidInfo {
    pub vendor: String,
    pub product: String,
    pub serial: Option<String>,
}

/// Parses the first 128 bytes of a standard EDID.
pub fn parse(edid: &[u8]) -> Option<EdidInfo> {
    if edid.len() < 128 {
        return None;
    }
    if edid[0..8] != [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00] {
        return None;
    }

    let vendor = parse_vendor(&edid[8..10]);
    let mut product = String::new();
    // Binary serial number of the base block (bytes 12-15).
    let numeric_serial = u32::from_le_bytes([edid[12], edid[13], edid[14], edid[15]]);
    let mut serial = None;

    for block in [54usize, 72, 90, 108] {
        let descriptor = &edid[block..block + 18];
        if descriptor[0] != 0x00 || descriptor[1] != 0x00 {
            continue;
        }
        match descriptor[3] {
            0xfc => {
                product = parse_ascii(&descriptor[5..18]);
            }
            0xff => {
                // The 0xFF descriptor is an ASCII serial number string.
                let text = parse_ascii(&descriptor[5..18]);
                if !text.is_empty() {
                    serial = Some(text);
                }
            }
            _ => {}
        }
    }

    if serial.is_none() && numeric_serial != 0 {
        serial = Some(numeric_serial.to_string());
    }

    if product.is_empty() && serial.is_none() && vendor.is_empty() {
        return None;
    }

    Some(EdidInfo {
        vendor,
        product,
        serial,
    })
}

fn parse_vendor(bytes: &[u8]) -> String {
    if bytes.len() < 2 {
        return String::new();
    }
    let id = u16::from_be_bytes([bytes[0], bytes[1]]);
    let c1 = ((id >> 10) & 0x1f) as u8;
    let c2 = ((id >> 5) & 0x1f) as u8;
    let c3 = (id & 0x1f) as u8;
    let decode = |c: u8| {
        if (1..=26).contains(&c) {
            (b'A' + c - 1) as char
        } else {
            '?'
        }
    };
    format!("{}{}{}", decode(c1), decode(c2), decode(c3))
}

fn parse_ascii(bytes: &[u8]) -> String {
    let text: String = bytes
        .iter()
        .map(|b| *b as char)
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect();
    text.trim().trim_end_matches('\n').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_edid(product: &str) -> Vec<u8> {
        let mut edid = vec![0u8; 128];
        edid[0..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        // Vendor "COR": C=3, O=15, R=18 -> 0x186F
        let vendor: u16 = (3 << 10) | (15 << 5) | 18;
        edid[8..10].copy_from_slice(&vendor.to_be_bytes());
        // Binary serial number of the base block.
        edid[12..16].copy_from_slice(&42u32.to_le_bytes());

        // Product descriptor at offset 54.
        edid[54 + 3] = 0xfc;
        for (i, ch) in product.bytes().take(13).enumerate() {
            edid[54 + 5 + i] = ch;
        }
        for i in product.len().min(13)..13 {
            edid[54 + 5 + i] = b'\n';
        }

        // ASCII serial descriptor at offset 72.
        edid[72 + 3] = 0xff;
        for (i, ch) in b"SN12345".iter().enumerate() {
            edid[72 + 5 + i] = *ch;
        }
        edid[72 + 12] = b'\n';
        edid
    }

    #[test]
    fn parses_product_and_serial_string() {
        let edid = sample_edid("iCUE LINK 5''");
        let info = parse(&edid).unwrap();
        assert_eq!(info.vendor, "COR");
        assert_eq!(info.product, "iCUE LINK 5''");
        assert_eq!(info.serial.as_deref(), Some("SN12345"));
    }

    #[test]
    fn serial_falls_back_to_numeric_block() {
        let mut edid = sample_edid("iCUE LINK 5''");
        edid[72 + 3] = 0x00; // cancel the ASCII serial descriptor
        let info = parse(&edid).unwrap();
        assert_eq!(info.serial.as_deref(), Some("42"));
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse(&[0u8; 64]).is_none());
    }
}
