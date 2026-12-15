use super::{
    ledger::{ended, Ledger},
    records::{key, Family, Identity},
};
use crate::Error;
use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
};
use worth_query_host::{Home, PrincipalId, PrincipalStatus, Timestamp};

/// The most families remembered at once; past it, expired and ended ones
/// are forgotten, and a family read while it is still full is not kept.
const REMEMBERED: usize = 4096;

/// Whether a session family still admits its tokens, answered from memory
/// once read from the identity home.
///
/// Clones share one view. The [`IdentityHome`](crate::IdentityHome) that
/// made it updates it as it ends families, and a family it has not seen is
/// read from the home, so it is never ahead of what the home stored. Its
/// subject's standing is asked of the home's directory every time.
#[derive(Clone)]
pub struct RevocationView(Arc<View>);

struct View {
    home: Home<Identity>,
    service: PrincipalId,
    known: RwLock<Known>,
}

#[derive(Default)]
struct Known {
    /// Moves on every end, so a read that began before one is not kept.
    version: u64,
    families: BTreeMap<[u8; 16], Standing>,
}

#[derive(Clone)]
struct Standing {
    subject: Box<[u8]>,
    until: Timestamp,
    ended: bool,
}

impl Standing {
    fn admits(&self, now: Timestamp) -> bool {
        !self.ended && now < self.until
    }
}

impl RevocationView {
    pub(crate) fn new(home: Home<Identity>, service: PrincipalId) -> Self {
        Self(Arc::new(View {
            home,
            service,
            known: RwLock::default(),
        }))
    }

    /// Whether family `family_id` admits tokens at `now`: not ended, its
    /// refresh lifetime not over, its subject active. A family the view
    /// cannot read does not.
    pub fn is_active(&self, family_id: &[u8; 16], now: Timestamp) -> bool {
        self.admits(*family_id, now).unwrap_or(false)
    }

    pub(crate) fn admits(&self, family_id: [u8; 16], now: Timestamp) -> Result<bool, Error> {
        let Some(standing) = self.standing(family_id, now)? else {
            return Ok(false);
        };
        if !standing.admits(now) {
            return Ok(false);
        }
        let (_, status) = self.0.home.governance().find_principal(&standing.subject)?;
        Ok(status == PrincipalStatus::Active)
    }

    fn standing(&self, family_id: [u8; 16], now: Timestamp) -> Result<Option<Standing>, Error> {
        let version = {
            let known = self.read();
            if let Some(standing) = known.families.get(&family_id) {
                return Ok(Some(standing.clone()));
            }
            known.version
        };
        let mut session = self.0.home.session(self.0.service)?;
        let Some(family) = session.read::<Family>(&key(&family_id)?)? else {
            return Ok(None);
        };
        let standing = Standing {
            subject: family.subject.as_bytes().into(),
            until: family.refresh_expires_at,
            ended: ended(&mut session, &family)?,
        };
        let mut known = self.write();
        if known.version == version {
            if known.families.len() >= REMEMBERED {
                known.families.retain(|_, kept| kept.admits(now));
            }
            if known.families.len() < REMEMBERED {
                known.families.insert(family_id, standing.clone());
            }
        }
        Ok(Some(standing))
    }

    /// Family `family_id` ended in the home.
    pub(crate) fn ended(&self, family_id: [u8; 16]) {
        let mut known = self.write();
        known.version += 1;
        if let Some(standing) = known.families.get_mut(&family_id) {
            standing.ended = true;
        }
    }

    /// Every family of `subject` ended in the home.
    pub(crate) fn signed_out(&self, subject: &[u8]) {
        let mut known = self.write();
        known.version += 1;
        known.families.retain(|_, kept| *kept.subject != *subject);
    }

    fn read(&self) -> RwLockReadGuard<'_, Known> {
        self.0.known.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Known> {
        self.0.known.write().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for RevocationView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevocationView")
            .field("remembered", &self.read().families.len())
            .finish_non_exhaustive()
    }
}
