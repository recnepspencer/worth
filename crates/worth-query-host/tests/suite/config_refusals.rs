//! A home refuses to open on a configuration that would leave a declared
//! protection silently refusing or open, never at its first use: a step-up
//! action no issuer is bound to, or a reveal policy that trusts none.

use worth_query_host::{CursorKey, Error, Home, HomeConfig, RamDisk, RamMedia};

use super::fixture::{clock, config, Cad, HOME};

fn refusal(config: HomeConfig) -> Option<Error> {
    Home::<Cad>::open(RamMedia::new(&RamDisk::new()), config).err()
}

#[test]
fn a_step_up_action_left_unbound_refuses_the_open() {
    let unbound = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    assert!(matches!(
        refusal(unbound),
        Some(Error::Unsupported {
            item: "cad.invoice",
            ..
        })
    ));
    assert!(refusal(config()).is_none());
}

#[test]
fn a_reveal_policy_trusting_no_issuer_refuses_the_open() {
    let policy = worth_query_host::AuthChallengePolicy::new(60_000_000);
    assert!(matches!(
        refusal(config().fresh_auth(policy)),
        Some(Error::Unsupported {
            item: "fresh_auth",
            ..
        })
    ));
}
