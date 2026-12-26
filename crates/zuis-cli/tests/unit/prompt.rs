use super::*;

#[test]
fn t42_a_password_file_gives_its_first_line_only() {
    assert_eq!(first_line("one\ntwo\n"), "one");
    assert_eq!(first_line("one\r\n"), "one");
    assert_eq!(first_line(""), "");
    assert_eq!(first_line("  spaces kept \n"), "  spaces kept ");
}
