use super::*;

#[test]
fn a_directory_of_another_user_is_refused() {
    // `/` is the only directory every test machine has that root owns; the
    // test is a no-op when it runs as root.
    if rustix::process::geteuid().is_root() {
        return;
    }
    let mut said = Vec::new();
    let e = private_dir(Path::new("/"), &mut said).unwrap_err();
    assert!(e.0.contains("another user"), "{e}");
    assert!(said.is_empty());
}
