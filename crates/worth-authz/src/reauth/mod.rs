//! Purpose-bound fresh re-authentication: a sealed proof, minted only by an
//! issuer whose authenticator verified it, that one principal authenticated
//! again for one intent over named subjects, and the policy that decides
//! whether a proof from the issuer it trusts still satisfies a challenge.

mod issuer;
mod policy;
mod proof;

pub use issuer::{AuthenticatedEvent, FreshAuthIssuer, FreshAuthRequest, FreshAuthenticator};
pub use policy::{
    AuthChallenge, AuthChallengePolicy, FreshAuthAdmission, FreshAuthDecision, FreshAuthRefusal,
};
pub use proof::{FreshAuthProof, IntentDigest};
