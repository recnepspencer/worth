//! An installation inventory whose digest does not enter program revisions.
use std::{
    any::Any,
    collections::{BTreeMap, HashMap},
    sync::{Arc, OnceLock},
};
use worth_foundational::Sha256Digest;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationSchemaBindingIdentity,
    ApplicationSchemaMember,
};
use worth_query_installation::facade::{
    WorthQueryInstalledApplicationOperation, WorthQueryInstalledApplicationOperationAuthorization,
    WorthQueryInstalledApplicationSchema,
};
use worth_runtime_bridge::facade::{BridgeConditionalDenial, BridgeConditionalRuntimeBuilder};
use worth_signal::facade::durability::{InstalledSignalReading, SignalReadingTopology};

use super::super::denial::GOVERNED_MEMO_HINT;
use super::super::invariant_projection::read_basis::reading_epochs::ReadingTouchEpochs;
use super::reading::WorthQueryReadingMeta;
use super::reading_memo::{InstalledReadingMemo, WorthQueryReadingDisclosure};
use crate::equality_type_id::EqualityTypeId;

mod observed;
use observed::ObservedChannelDeclarations;
pub use observed::ObservedRegistrationDenial;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ReadingKey {
    contribution: String,
    identity: &'static str,
    version: u32,
}

struct Entry {
    definition: [u8; 32],
    reading: Arc<dyn Any + Send + Sync>,
    memo: Option<InstalledReadingMemo>,
    signal: Option<(SignalReadingTopology, OnceLock<InstalledSignalReading>)>,
}

/// One installed reading and the answers its home keeps for it.
pub(super) struct InstalledReading<'table, R> {
    pub(super) reading: &'table R,
    pub(super) memo: Option<&'table InstalledReadingMemo>,
    pub(super) signal: Option<&'table InstalledSignalReading>,
}

/// Each entry binds an authored reading to an installed read-only operation.
pub struct WorthQueryReadingTable {
    binding: ApplicationSchemaBindingIdentity,
    pub(super) epochs: Arc<ReadingTouchEpochs>,
    entries: BTreeMap<ReadingKey, Entry>,
    /// Point lookup only; canonical order is the declared key's.
    by_type: HashMap<EqualityTypeId, ReadingKey>,
    observed: ObservedChannelDeclarations,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryReadingRegistrationDenial {
    ForeignInstallation,
    ForeignContribution,
    InvalidIdentity,
    EffectfulOperation,
    DuplicateReading,
    /// A reading governed by per-principal authority keeps answers without
    /// saying whose they are. Add `disclosure_scope_key = principal` inside
    /// `memoize(...)` on `#[derive(WorthQueryReading)]`.
    UndisclosedGovernedMemo,
}

impl std::fmt::Display for WorthQueryReadingRegistrationDenial {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::ForeignInstallation => "reading belongs to a different installation",
            Self::ForeignContribution => "reading operation belongs to a different contribution",
            Self::InvalidIdentity => "invalid reading identity",
            Self::EffectfulOperation => "reading operation declares effects",
            Self::DuplicateReading => "reading type or declared identity is already installed",
            Self::UndisclosedGovernedMemo => GOVERNED_MEMO_HINT,
        })
    }
}

impl WorthQueryReadingTable {
    pub fn new<S: ApplicationSchema>(schema: &WorthQueryInstalledApplicationSchema<S>) -> Self {
        Self {
            binding: schema.binding_identity(),
            epochs: Arc::default(),
            entries: BTreeMap::new(),
            by_type: HashMap::new(),
            observed: ObservedChannelDeclarations::default(),
        }
    }

    pub fn register<S: ApplicationSchema, R: WorthQueryReadingMeta<S>, Input>(
        &mut self,
        schema: &WorthQueryInstalledApplicationSchema<S>,
        contribution: &str,
        operation: &WorthQueryInstalledApplicationOperation<S, R::Operation, Input>,
        reading: R,
        signal: Option<SignalReadingTopology>,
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
        let admits_by_principal_alone = matches!(
            contract.authorization(),
            WorthQueryInstalledApplicationOperationAuthorization::Principal
        );
        let shared_memo =
            R::MEMO.is_some_and(|memo| memo.disclosure() == WorthQueryReadingDisclosure::Admitted);
        if shared_memo && !admits_by_principal_alone {
            return Err(Denial::UndisclosedGovernedMemo);
        }
        use std::collections::btree_map::Entry as Slot;
        let key = ReadingKey {
            contribution: contribution.to_owned(),
            identity: R::IDENTITY,
            version: R::VERSION,
        };
        let reading_type = EqualityTypeId::of::<R>();
        if self.by_type.contains_key(&reading_type) {
            return Err(Denial::DuplicateReading);
        }
        match self.entries.entry(key) {
            Slot::Occupied(_) => Err(Denial::DuplicateReading),
            Slot::Vacant(slot) => {
                self.by_type.insert(reading_type, slot.key().clone());
                slot.insert(Entry {
                    definition: operation.definition_identity_bytes(),
                    reading: Arc::new(reading),
                    memo: R::MEMO.map(InstalledReadingMemo::new),
                    signal: signal.map(|topology| (topology, OnceLock::new())),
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

    /// The installed reading of exactly this type.
    ///
    /// Complexity: O(log installed readings).
    pub(super) fn installed<S: ApplicationSchema, R: WorthQueryReadingMeta<S>>(
        &self,
    ) -> Option<InstalledReading<'_, R>> {
        let entry = self
            .entries
            .get(self.by_type.get(&EqualityTypeId::of::<R>())?)?;
        Some(InstalledReading {
            reading: entry.reading.downcast_ref()?,
            memo: entry.memo.as_ref(),
            signal: entry
                .signal
                .as_ref()
                .and_then(|(_, installed)| installed.get()),
        })
    }

    /// Lower the declared reading graphs in the same order in every Home.
    pub fn install_signal_readings(
        &self,
        builder: &mut BridgeConditionalRuntimeBuilder,
    ) -> Result<(), BridgeConditionalDenial> {
        for (topology, installed) in self
            .entries
            .values()
            .filter_map(|entry| entry.signal.as_ref())
        {
            let binding = builder.install_signal_reading(*topology)?;
            let nodes = installed.get_or_init(|| binding);
            debug_assert_eq!(nodes.dependencies(), topology.dependencies());
        }
        self.observed.install(builder)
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
            if let Some((topology, _)) = &entry.signal {
                digest.update(b"Signal topology");
                digest.update(&(topology.dependencies().len() as u64).to_be_bytes());
                for inputs in topology.dependencies() {
                    digest.update(&(inputs.len() as u64).to_be_bytes());
                    for input in *inputs {
                        digest.update(&(*input as u64).to_be_bytes());
                    }
                }
            }
        }
        self.observed.add_to_digest(&mut digest);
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
