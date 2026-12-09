//! Purpose-bound fresh re-authentication: a sealed proof that one principal
//! authenticated again, for one intent, over named subjects, and the policy
//! that decides whether it still satisfies a challenge.

mod policy;
mod proof;

pub use policy::{
    AuthChallenge, AuthChallengePolicy, FreshAuthAdmission, FreshAuthDecision, FreshAuthRefusal,
};
pub use proof::{FreshAuthProof, FreshAuthenticator, IntentDigest};
