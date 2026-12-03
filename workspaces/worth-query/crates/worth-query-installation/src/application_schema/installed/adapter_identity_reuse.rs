//! Per-installed-schema reuse of deterministic authentication adapter identities.
//!
//! `adapter_identity(binding_identity, configuration, audience, method)` is a
//! pure function of the schema's fixed `ApplicationSchemaBindingIdentity` and
//! the three validated string inputs. Caching up to 32 entries per installed
//! schema avoids rebuilding the 7-entry canonical basis and SHA-256 digest on
//! repeated local authentications; rebound schemas start empty.
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use worth_foundational::facade::CanonicalDigestId;
use worth_query_declaration::facade::application_schema::ApplicationSchema;

use crate::application_schema::WorthQueryInstalledApplicationSchema;
use crate::canonical_work::WorthQueryCanonicalWorkEvidence;

const MAX_CACHED_ADAPTER_IDENTITIES: usize = 32;

#[derive(Default)]
pub(crate) struct InstalledAdapterIdentityReuse {
    entries: Mutex<BTreeMap<(String, String, String), (CanonicalDigestId, WorthQueryCanonicalWorkEvidence)>>,
}

impl InstalledAdapterIdentityReuse {
    fn get(
        &self,
        configuration: &str,
        audience: &str,
        method: &str,
    ) -> Option<(CanonicalDigestId, WorthQueryCanonicalWorkEvidence)> {
        let map = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        map.iter()
            .find(|((c, a, m), _)| c == configuration && a == audience && m == method)
            .map(|(_, value)| *value)
    }

    fn insert(
        &self,
        configuration: &str,
        audience: &str,
        method: &str,
        value: (CanonicalDigestId, WorthQueryCanonicalWorkEvidence),
    ) {
        let mut map = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if map.len() >= MAX_CACHED_ADAPTER_IDENTITIES {
            return;
        }
        map.entry((
            configuration.to_owned(),
            audience.to_owned(),
            method.to_owned(),
        ))
        .or_insert(value);
    }
}

impl<Schema: ApplicationSchema> WorthQueryInstalledApplicationSchema<Schema> {
    #[doc(hidden)]
    pub fn cached_authentication_adapter_identity<E>(
        &self,
        configuration: &str,
        audience: &str,
        method: &str,
        compute: impl FnOnce() -> Result<(CanonicalDigestId, WorthQueryCanonicalWorkEvidence), E>,
    ) -> Result<(CanonicalDigestId, WorthQueryCanonicalWorkEvidence), E> {
        if let Some(hit) = self
            .adapter_identities
            .get(configuration, audience, method)
        {
            return Ok(hit);
        }
        let computed = compute()?;
        self.adapter_identities
            .insert(configuration, audience, method, computed);
        Ok(computed)
    }
}
