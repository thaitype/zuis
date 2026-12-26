use zuis_server::auth::crypto::*;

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
