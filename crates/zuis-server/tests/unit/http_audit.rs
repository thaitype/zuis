use super::*;

#[test]
fn the_target_is_the_bot_or_the_profile() {
    assert_eq!(target("/v1/bots/ann/messages").as_deref(), Some("ann"));
    assert_eq!(target("/v1/bots/ann").as_deref(), Some("ann"));
    assert_eq!(target("/v1/profiles/p").as_deref(), Some("p"));
    assert_eq!(target("/v1/bots"), None);
    assert_eq!(target("/v1/teams"), None);
    assert_eq!(target("/v1/auth/token"), None);
    assert_eq!(target("/v1/auth/clients"), None);
    assert_eq!(target("/v1/auth/clients/ci/rotate").as_deref(), Some("ci"));
}
