pub fn decode_registry_abgr(value: u32) -> String {
    let red = value & 0xff;
    let green = (value >> 8) & 0xff;
    let blue = (value >> 16) & 0xff;
    format!("#{red:02x}{green:02x}{blue:02x}")
}

#[cfg(windows)]
pub fn read_system_accent() -> Option<String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\DWM")
        .ok()?;
    let packed: u32 = key.get_value("AccentColor").ok()?;
    Some(decode_registry_abgr(packed))
}

#[cfg(not(windows))]
pub fn read_system_accent() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::decode_registry_abgr;

    #[test]
    fn registry_color_is_decoded_as_abgr_not_argb() {
        assert_eq!(decode_registry_abgr(0xff332211), "#112233");
        assert_eq!(decode_registry_abgr(0x004080c0), "#c08040");
    }
}
