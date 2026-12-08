//! Observed channel registrations lowered by the same owner as reading topology.
use std::any::TypeId;
use std::collections::{btree_map::Entry, BTreeMap};
use std::sync::OnceLock;

use worth_foundational::Sha256Digest;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::observed::{
    ObservedChannelSpec, ObservedDeclarationDenial, WorthObservedChannel,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_runtime_bridge::facade::{BridgeConditionalDenial, BridgeConditionalRuntimeBuilder};
use worth_signal::facade::{durability::InstalledSignalObservedChannel, TemporalDuration};

use super::WorthQueryReadingTable;

#[derive(Default)]
pub(super) struct ObservedChannelDeclarations(BTreeMap<&'static str, ObservedChannelEntry>);

struct ObservedChannelEntry {
    channel: TypeId,
    spec: ObservedChannelSpec,
    scope: &'static str,
    key_field: &'static str,
    ability: &'static str,
    installed: OnceLock<InstalledSignalObservedChannel>,
}

#[derive(Debug)]
pub enum ObservedRegistrationDenial {
    InvalidDeclaration(ObservedDeclarationDenial),
    ForeignScope,
    DuplicateWireId,
}

impl WorthQueryReadingTable {
    pub fn register_observed<S: ApplicationSchema, C: WorthObservedChannel<S>>(
        &mut self,
    ) -> Result<(), ObservedRegistrationDenial> {
        let spec = ObservedChannelSpec::of::<S, C>()
            .map_err(ObservedRegistrationDenial::InvalidDeclaration)?;
        let ability = C::publish_ability();
        let field = C::key_field();
        if ability.scope() != field.entity() {
            return Err(ObservedRegistrationDenial::ForeignScope);
        }
        let Entry::Vacant(slot) = self.observed.0.entry(spec.wire_id()) else {
            return Err(ObservedRegistrationDenial::DuplicateWireId);
        };
        slot.insert(ObservedChannelEntry {
            channel: TypeId::of::<C>(),
            spec,
            scope: field.entity(),
            key_field: field.field(),
            ability: ability.name(),
            installed: OnceLock::new(),
        });
        Ok(())
    }

    pub fn observed_channel<S: ApplicationSchema, C: WorthObservedChannel<S>>(
        &self,
    ) -> Option<&InstalledSignalObservedChannel> {
        let entry = self.observed.0.get(C::WIRE_ID)?;
        let ability = C::publish_ability();
        let field = C::key_field();
        if entry.channel != TypeId::of::<C>()
            || entry.scope != ability.scope()
            || entry.ability != ability.name()
            || entry.scope != field.entity()
            || entry.key_field != field.field()
        {
            return None;
        }
        entry.installed.get()
    }
}

impl ObservedChannelDeclarations {
    pub(super) fn install(
        &self,
        builder: &mut BridgeConditionalRuntimeBuilder,
    ) -> Result<(), BridgeConditionalDenial> {
        for entry in self.0.values() {
            let stale_after =
                TemporalDuration::temporal_duration(entry.spec.stale_after_millis().get())
                    .expect("the observed declaration already admitted its TTL");
            entry.installed.get_or_init(|| {
                builder.install_observed_channel(entry.spec.max_entries(), stale_after)
            });
        }
        Ok(())
    }

    pub(super) fn add_to_digest(&self, digest: &mut Sha256Digest) {
        for entry in self.0.values() {
            digest.update(b"observed channel");
            for name in [
                entry.spec.wire_id(),
                entry.scope,
                entry.key_field,
                entry.ability,
            ] {
                digest.update(&(name.len() as u64).to_be_bytes());
                digest.update(name.as_bytes());
            }
            digest.update(&(entry.spec.max_entries().get() as u64).to_be_bytes());
            digest.update(&entry.spec.stale_after_millis().get().to_be_bytes());
        }
    }
}
