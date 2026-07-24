//! Ethereum address helpers — the canonical string form used across the api
//! surface and the shell⇄game SDK. Comparisons happen on the 20 raw bytes;
//! `0x`+lowercase-hex is the display/wire form (EIP-55 checksumming is a
//! display concern layered on top).

/// Parse a `0x`-prefixed 40-hex-char Ethereum address (case-insensitive).
pub fn parse_eth_address(s: &str) -> Option<[u8; 20]> {
    let hex_part = s.strip_prefix("0x")?;
    if hex_part.len() != 40 {
        return None;
    }
    let bytes = hex::decode(hex_part).ok()?;
    let mut out = [0u8; 20];
    out.copy_from_slice(&bytes);
    Some(out)
}

/// Format an Ethereum address as `0x` + lowercase hex — the canonical string
/// form everywhere in the api surface (EIP-55 checksumming is a display
/// concern; comparisons happen on the bytes).
pub fn format_eth_address(address: &[u8; 20]) -> String {
    format!("0x{}", hex::encode(address))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eth_address_round_trip() {
        let addr = [0xABu8; 20];
        let s = format_eth_address(&addr);
        assert_eq!(s.len(), 42);
        assert_eq!(parse_eth_address(&s), Some(addr));
        // Case-insensitive parse.
        assert_eq!(
            parse_eth_address(&s.to_uppercase().replace("0X", "0x")),
            Some(addr)
        );
    }

    #[test]
    fn eth_address_rejects_malformed() {
        assert_eq!(parse_eth_address(""), None);
        assert_eq!(parse_eth_address("0x"), None);
        assert_eq!(parse_eth_address("abcd"), None);
        assert_eq!(parse_eth_address(&format!("0x{}", "a".repeat(39))), None);
        assert_eq!(parse_eth_address(&format!("0x{}", "a".repeat(41))), None);
        assert_eq!(parse_eth_address(&format!("0x{}", "g".repeat(40))), None);
    }
}
