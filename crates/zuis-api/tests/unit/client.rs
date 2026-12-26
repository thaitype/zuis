use super::form_encode;

#[test]
fn t22_a_name_and_secret_are_form_encoded_before_basic_auth() {
    assert_eq!(form_encode("ci-1.a_b*"), "ci-1.a_b*");
    assert_eq!(form_encode("a b"), "a+b");
    assert_eq!(form_encode("a:b%c+d/é"), "a%3Ab%25c%2Bd%2F%C3%A9");
}
