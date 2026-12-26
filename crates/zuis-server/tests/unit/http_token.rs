use super::*;

#[test]
fn a_form_is_decoded_and_a_double_name_or_bad_escape_is_not() {
    let fields =
        form("grant_type=client_credentials&client_id=a%20b&client_secret=x%2By+z").unwrap();
    assert_eq!(fields[1].1, "a b");
    assert_eq!(fields[2].1, "x+y z");
    assert!(form("a=1&a=2").is_none());
    assert!(form("a=%zz").is_none());
    assert!(form("a=%4").is_none());
    assert!(form("a=%ff").is_none(), "not UTF-8");
    assert_eq!(form("").unwrap().len(), 0);
}

#[test]
fn basic_credentials_are_form_decoded_after_base64() {
    let mut headers = HeaderMap::new();
    // local:s%3Acret  (a colon in the secret, escaped)
    headers.insert(
        header::AUTHORIZATION,
        "Basic bG9jYWw6cyUzQWNyZXQ=".parse().unwrap(),
    );
    assert_eq!(basic(&headers), Ok(Some(("local".into(), "s:cret".into()))));
    headers.insert(header::AUTHORIZATION, "Basic !!".parse().unwrap());
    assert_eq!(basic(&headers), Err(()));
    headers.insert(header::AUTHORIZATION, "Bearer abc".parse().unwrap());
    assert_eq!(basic(&headers), Ok(None));
}
