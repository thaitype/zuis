//! The parts of reading an image's user that need no Docker: the forms of `USER`, the two
//! files, and the tar that the archive API answers.

mod fake_docker;

use zuis_docker::imageuser::{Part, Resolved, UserSpec, parse_user, resolve, tar_file};
use zuis_docker::{ImageUser, image_user};

fn name(n: &str) -> Part {
    Part::Name(n.into())
}

#[test]
fn the_forms_of_user() {
    assert_eq!(parse_user(""), None);
    assert_eq!(
        parse_user("zuis"),
        Some(UserSpec {
            user: name("zuis"),
            group: None
        })
    );
    assert_eq!(
        parse_user("zuis:staff"),
        Some(UserSpec {
            user: name("zuis"),
            group: Some(name("staff"))
        })
    );
    assert_eq!(
        parse_user("1000:staff"),
        Some(UserSpec {
            user: Part::Id(1000),
            group: Some(name("staff"))
        })
    );
    assert_eq!(
        parse_user(" 1000:1001 "),
        Some(UserSpec {
            user: Part::Id(1000),
            group: Some(Part::Id(1001))
        })
    );
}

#[test]
fn only_a_number_is_known_without_a_look_up() {
    assert_eq!(image_user("1000"), ImageUser::Uid(1000));
    assert_eq!(image_user("1000:1000"), ImageUser::Uid(1000));
    for user in ["zuis", "zuis:zuis", "1000:zuis", "zuis:1000"] {
        assert_eq!(image_user(user), ImageUser::Named, "{user}");
    }
    for user in ["", "root", "0", "0:0", "root:root", "0:staff"] {
        assert_eq!(image_user(user), ImageUser::Root, "{user}");
    }
}

const PASSWD: &str = "# comment\nroot:x:0:0:root:/root:/bin/bash\n\nbad line\nzuis:x:1000:1001:z:/home/zuis:/bin/bash\nzuis:x:2000:2000::/:/bin/sh\n";
const GROUP: &str = "root:x:0:\nstaff:x:50:zuis\nzuis:x:1001:\n";

fn spec(user: &str) -> UserSpec {
    parse_user(user).unwrap()
}

#[test]
fn a_name_is_looked_up_and_the_first_line_wins() {
    let ids = |u: &str| resolve(&spec(u), Some(PASSWD), Some(GROUP));
    assert_eq!(
        ids("zuis"),
        Resolved::Ids {
            uid: 1000,
            gid: 1001
        }
    );
    assert_eq!(ids("zuis:staff"), Resolved::Ids { uid: 1000, gid: 50 });
    assert_eq!(ids("zuis:50"), Resolved::Ids { uid: 1000, gid: 50 });
    assert_eq!(ids("1000:staff"), Resolved::Ids { uid: 1000, gid: 50 });
    // A number with no group file entry for it is the group of the same number.
    assert_eq!(
        ids("4242:zuis"),
        Resolved::Ids {
            uid: 4242,
            gid: 1001
        }
    );
}

// @proves container-host.non-root
#[test]
fn what_cannot_be_resolved_is_unknown_and_root_is_root() {
    let ids = |u: &str, p: Option<&str>, g: Option<&str>| resolve(&spec(u), p, g);
    assert_eq!(ids("nobody", Some(PASSWD), Some(GROUP)), Resolved::Unknown);
    assert_eq!(ids("zuis", None, Some(GROUP)), Resolved::Unknown);
    assert_eq!(
        ids("zuis:nogroup", Some(PASSWD), Some(GROUP)),
        Resolved::Unknown
    );
    assert_eq!(ids("zuis:staff", Some(PASSWD), None), Resolved::Unknown);
    assert_eq!(ids("zuis", Some(""), Some("")), Resolved::Unknown);
    assert_eq!(ids("root", Some(PASSWD), Some(GROUP)), Resolved::Root);
    assert_eq!(
        ids("toor", Some("toor:x:0:0::/:/bin/sh\n"), None),
        Resolved::Root
    );
    // A passwd entry with a gid that is not a number is no entry.
    assert_eq!(
        ids("zuis", Some("zuis:x:1000:abc:::\n"), None),
        Resolved::Unknown
    );
}

#[test]
fn the_tar_of_one_file_is_read() {
    let tar = fake_docker::tar_of("/etc/passwd", PASSWD);
    assert_eq!(tar_file(&tar).unwrap(), PASSWD.as_bytes());
    // Longer than a block.
    let big = "x".repeat(1300);
    assert_eq!(
        tar_file(&fake_docker::tar_of("/etc/group", &big)).unwrap(),
        big.as_bytes()
    );
}

#[test]
fn a_tar_that_is_not_a_file_is_nothing() {
    assert_eq!(tar_file(&[]), None);
    assert_eq!(tar_file(&[0u8; 1024]), None);
    assert_eq!(tar_file(b"short"), None);
    let mut link = fake_docker::tar_of("/etc/passwd", "");
    link[156] = b'2';
    assert_eq!(tar_file(&link), None, "a link is not the file");
    let mut cut = fake_docker::tar_of("/etc/passwd", PASSWD);
    cut.truncate(520);
    assert_eq!(tar_file(&cut), None, "a tar cut short");
    let mut huge = fake_docker::tar_of("/etc/passwd", "a");
    huge[124..135].copy_from_slice(b"77777777777");
    assert_eq!(tar_file(&huge), None, "a size beyond the data");
}
