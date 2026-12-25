//! The few primitives that auth needs: random bytes, HMAC-SHA256, base64url,
//! hex, and an equality check that does not stop at the first difference.

use sha2::{Digest, Sha256};

/// `len` bytes from the system's random source.
pub fn random(len: usize) -> Result<Vec<u8>, std::io::Error> {
    let mut bytes = vec![0u8; len];
    let mut filled = 0;
    while filled < len {
        let n =
            rustix::rand::getrandom(&mut bytes[filled..], rustix::rand::GetRandomFlags::empty())
                .map_err(std::io::Error::from)?;
        filled += n;
    }
    Ok(bytes)
}

/// A random secret or id: `len` random bytes as base64url.
pub fn random_text(len: usize) -> Result<String, std::io::Error> {
    random(len).map(|bytes| base64url(&bytes))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64url without padding.
pub fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(char::from(URL[(n >> (18 - 6 * i) & 63) as usize]));
        }
    }
    out
}

/// Decodes base64 of either alphabet, with or without padding. `None` for
/// anything else, including a length that no input has.
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut have) = (0u32, 0);
    for c in text.bytes() {
        let value = URL
            .iter()
            .position(|&a| a == c)
            .or_else(|| STANDARD.iter().position(|&a| a == c))?;
        bits = bits << 6 | value as u32;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have & 0xff) as u8);
        }
    }
    // The bits that are left over are padding, and must be zero.
    (bits & ((1 << have) - 1) == 0).then_some(out)
}

/// HMAC-SHA256 (RFC 2104).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.map(|b| b ^ byte);
    let mut inner = Sha256::new();
    inner.update(pad(0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(pad(0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// Equal, in time that depends on the length only.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_rfc_4231() {
        // Test cases 1, 2 and 6 (a key longer than the block).
        let case = |key: &[u8], data: &[u8]| hex(&hmac_sha256(key, data));
        assert_eq!(
            case(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            case(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            case(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            ),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn base64_round_trips_and_refuses_what_is_not_base64() {
        for len in 0..40usize {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 250) as u8).collect();
            let text = base64url(&bytes);
            assert!(!text.contains(['=', '+', '/']), "{text}");
            assert_eq!(unbase64(&text).as_deref(), Some(&bytes[..]), "{len}");
        }
        assert_eq!(base64url(b"Ma"), "TWE");
        assert_eq!(unbase64("TWE=").as_deref(), Some(&b"Ma"[..]));
        assert_eq!(unbase64("a+b/").as_deref(), unbase64("a-b_").as_deref());
        for bad in ["a", "ab*d", "TWF ", "TWG"] {
            assert_eq!(unbase64(bad), None, "{bad}");
        }
    }

    #[test]
    fn same_tells_every_difference() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"ab"));
        assert!(same(b"", b""));
    }

    #[test]
    fn random_is_not_constant() {
        assert_ne!(random(32).unwrap(), random(32).unwrap());
        assert_eq!(random_text(32).unwrap().len(), 43);
    }
}
