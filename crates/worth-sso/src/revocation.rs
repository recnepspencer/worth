use std::{
    collections::BTreeSet,
    sync::{Arc, PoisonError, RwLock},
};

/// The logins that ended before their tokens expired.
///
/// Clones share one view, answered from memory. It lasts as long as the
/// process, so its owner replays ended sessions into it when it starts.
#[derive(Clone, Debug, Default)]
pub struct RevocationView(Arc<RwLock<BTreeSet<[u8; 16]>>>);

impl RevocationView {
    /// Ends one login: its tokens are refused from the next request on, and
    /// its open streams close. Other logins of the principal are untouched.
    pub fn revoke_session(&self, session_id: [u8; 16]) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session_id);
    }

    pub fn is_revoked(&self, session_id: &[u8; 16]) -> bool {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(session_id)
    }
}
