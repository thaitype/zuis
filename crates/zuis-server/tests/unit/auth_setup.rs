use super::*;

#[test]
fn t41_a_code_is_eight_crockford_characters() {
    let mut setup = Setup::default();
    let code = setup.issue(Instant::now()).expect("code");
    assert_eq!(code.len(), LENGTH);
    assert!(code.bytes().all(|b| ALPHABET.contains(&b)), "{code}");
    assert!(!code.contains(['I', 'L', 'O', 'U']));
}
