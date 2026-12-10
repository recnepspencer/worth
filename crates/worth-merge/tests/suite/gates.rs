//! The custody gate a revert passes, exhaustively.
use worth_merge::{check_effect_rewind, CustodyVerdict};

#[test]
fn a_revert_is_refused_only_when_the_commit_sent_an_external_effect() {
    for reverting in [false, true] {
        for sent in [false, true] {
            let expected = if reverting && sent {
                CustodyVerdict::ExternalEffectCannotRewind
            } else {
                CustodyVerdict::Admitted
            };
            assert_eq!(check_effect_rewind(reverting, sent), expected);
        }
    }
}
