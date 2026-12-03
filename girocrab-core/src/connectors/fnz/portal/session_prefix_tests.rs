//! Session-prefix tests in their own file: `session_prefix_of` only exists
//! with the fix (#2307), so this file cannot compile on the base. Keeping it
//! separate lets fix-proof take back exactly this file there, while the tests
//! in `tests.rs` still prove the fix red → green.

use super::*;

fn page_url(path: &str) -> url::Url {
    url::Url::parse(&format!("https://portal.fnz.de{path}")).unwrap()
}

#[test]
fn session_prefix_requires_parenthesized_segment() {
    // The session prefix the live portal emits: the whole first segment,
    // repeated as `X-EOX-Session` and used in the redemption route (#2307).
    assert_eq!(
        session_prefix_of(&page_url("/(e1)/eo/EOY/EL/1/login?eox=w")).unwrap(),
        "(e1)"
    );
    // A first segment without parentheses must fail the check instead of
    // silently sending an empty `X-EOX-Session` header and a session-less
    // redemption route (#2307, review).
    assert!(session_prefix_of(&page_url("/q9(SessionID)/EOY/EL/1/")).is_err());
    assert!(session_prefix_of(&page_url("/")).is_err());
}
