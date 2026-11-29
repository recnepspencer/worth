//! An installation inventory whose digest does not enter program revisions.
use std::{any::Any, collections::BTreeMap, sync::Arc};
use worth_foundational::{facade::CanonicalDigestId, Sha256Digest};
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationSchemaBindingIdentity,
    ApplicationSchemaMember,
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationOperation, WorthQueryInstalledApplicationSchema,
};

use super::reading::WorthQueryReadingMeta;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ReadingKey {
    contribution: String,
    identity: &'static str,
    version: u32,
}

struct Entry {
    definition: [u8; 32],
    reading: Arc<dyn Any + Send + Sync>,
}

/// Each entry binds an authored reading to an installed read-only operation.
pub struct WorthQueryReadingTable {
    binding: ApplicationSchemaBindingIdentity,
    entries: BTreeMap<ReadingKey, Entry>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryReadingRegistrationDenial {
    ForeignInstallation,
    ForeignContribution,
    InvalidIdentity,
    EffectfulOperation,
    DuplicateReading,
}

impl std::fmt::Display for WorthQueryReadingRegistrationDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::ForeignInstallation => "reading belongs to a different installation",
            Self::ForeignContribution => "reading operation belongs to a different contribution",
            Self::InvalidIdentity => "invalid reading identity",
            Self::EffectfulOperation => "reading operation declares effects",
            Self::DuplicateReading => "reading identity and version are already installed",
        })
    }
}

impl WorthQueryReadingTable {
    pub fn new<S: ApplicationSchema>(schema: &WorthQueryInstalledApplicationSchema<S>) -> Self {
        Self {
            binding: schema.binding_identity(),
            entries: BTreeMap::new(),
        }
    }

    pub fn register<S: ApplicationSchema, R: WorthQueryReadingMeta<S>, Input>(
        &mut self,
        schema: &WorthQueryInstalledApplicationSchema<S>,
        contribution: &str,
        operation: &WorthQueryInstalledApplicationOperation<S, R::Operation, Input>,
        reading: R,
    ) -> Result<(), WorthQueryReadingRegistrationDenial> {
        use WorthQueryReadingRegistrationDenial as Denial;
        if schema.binding_identity() != self.binding
            || operation.binding_identity() != &self.binding
        {
            return Err(Denial::ForeignInstallation);
        }
        let owner = schema
            .contributions()
            .get(contribution)
            .ok_or(Denial::ForeignContribution)?;
        if !owner.members().any(|member| {
            matches!(member,
                ApplicationSchemaMember::Operation { operation: identifier, .. }
                    if identifier == operation.operation()
            )
        }) {
            return Err(Denial::ForeignContribution);
        }
        if R::IDENTITY.is_empty()
            || R::VERSION == 0
            || operation.operation() != R::Operation::IDENTIFIER
        {
            return Err(Denial::InvalidIdentity);
        }
        let contract = operation.contracts();
        if !contract.touches().scopes().is_empty()
            || !contract.publication_touches().scopes().is_empty()
            || contract.emissions().is_declared()
            || contract.external_effect().is_declared()
            || contract.aftermath().is_some()
        {
            return Err(Denial::EffectfulOperation);
        }
        use std::collections::btree_map::Entry as Slot;
        let key = ReadingKey {
            contribution: contribution.to_owned(),
            identity: R::IDENTITY,
            version: R::VERSION,
        };
        match self.entries.entry(key) {
            Slot::Occupied(_) => Err(Denial::DuplicateReading),
            Slot::Vacant(slot) => {
                slot.insert(Entry {
                    definition: operation.definition_identity_bytes(),
                    reading: Arc::new(reading),
                });
                Ok(())
            }
        }
    }

    pub fn get<S: ApplicationSchema, R: WorthQueryReadingMeta<S>>(
        &self,
        contribution: &str,
    ) -> Option<&R> {
        let key = ReadingKey {
            contribution: contribution.to_owned(),
            identity: R::IDENTITY,
            version: R::VERSION,
        };
        self.entries.get(&key)?.reading.downcast_ref()
    }

    /// Digest of the installed reading inventory, in canonical key order.
    pub fn installation_digest(&self) -> CanonicalDigestId {
        let mut digest = Sha256Digest::default();
        digest.update(b"worth-query:installed-readings:v1");
        for (key, entry) in &self.entries {
            for name in [key.contribution.as_str(), key.identity] {
                digest.update(&(name.len() as u64).to_be_bytes());
                digest.update(name.as_bytes());
            }
            digest.update(&key.version.to_be_bytes());
            digest.update(&entry.definition);
        }
        CanonicalDigestId::new(digest.finish())
    }
}

/// Revision-neutral installed contract evidence for an ordinary read.
pub(crate) fn installed_contract_digest(
    binding: &ApplicationSchemaBindingIdentity,
    readings: Option<&WorthQueryReadingTable>,
) -> CanonicalDigestId {
    let mut digest = Sha256Digest::default();
    digest.update(b"worth-query:installed-read-contract:v1");
    digest.update(binding.package_identity().bytes());
    digest.update(binding.schema_identity().bytes());
    if let Some(readings) = readings {
        digest.update(readings.installation_digest().bytes());
    }
    CanonicalDigestId::new(digest.finish())
}
