//! A selected Home checkpoint's compacted fork fold.
use std::sync::Arc;

use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::PinId;

use super::{Denial, HomeForkEntry, HomeForkId, HomeForkLedger, HomeForkPhase};
use crate::application_home::home_forks::record::{
    decode_manifest, encode_manifest, manifest_len, Input,
};
use worth_store_application::{encode_home_frame, EncodedHomeFrame};

const MAGIC: &[u8; 8] = b"WFORKS01";
const HEADER: usize = MAGIC.len() + 8 + 32 + 8;
const ENTRY_FIXED: usize = 8 + 1 + 9 + 9 + 33;

impl HomeForkLedger {
    /// The journal cut and its exact active fork state, in identity order.
    pub(in crate::application_home::home_forks) fn checkpoint(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<EncodedHomeFrame, Denial> {
        let size = self.entries.values().try_fold(HEADER, |size, entry| {
            size.checked_add(ENTRY_FIXED + manifest_len(&entry.manifest))
                .ok_or(Denial::Malformed)
        })?;
        encode_home_frame(size, execution, |bytes| self.emit(bytes)).map_err(Denial::Execution)
    }

    fn emit(&self, bytes: &mut Vec<u8>) {
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.position.to_le_bytes());
        bytes.extend_from_slice(&self.digest);
        bytes.extend_from_slice(&(self.entries.len() as u64).to_le_bytes());
        for entry in self.entries.values() {
            bytes.extend_from_slice(&entry.id.0.to_le_bytes());
            bytes.push(match entry.phase {
                HomeForkPhase::Declared => 0,
                HomeForkPhase::Published => 1,
                HomeForkPhase::Retiring => 2,
                HomeForkPhase::Retired => 3,
            });
            for value in [entry.pin.map(|pin| pin.ordinal()), entry.clock_unix_nanos] {
                bytes.push(u8::from(value.is_some()));
                bytes.extend_from_slice(&value.unwrap_or(0).to_le_bytes());
            }
            bytes.push(u8::from(entry.dry_run_target.is_some()));
            bytes.extend_from_slice(&entry.dry_run_target.unwrap_or([0; 32]));
            encode_manifest(&entry.manifest, bytes);
        }
    }

    pub(in crate::application_home::home_forks) fn from_checkpoint(
        execution: &ExecutionRequest<'_, '_>,
        bytes: &[u8],
    ) -> Result<Self, Denial> {
        let mut input = Input(bytes);
        if input.take(MAGIC.len())? != MAGIC {
            return Err(Denial::Malformed);
        }
        let mut ledger = Self {
            position: input.u64()?,
            digest: input.array()?,
            ..Default::default()
        };
        let count = input.u64()?;
        if count > (input.0.len() / ENTRY_FIXED) as u64
            || count > ledger.position
            || (ledger.position == 0 && ledger.digest != [0; 32])
        {
            return Err(Denial::Malformed);
        }
        for _ in 0..count {
            execution.consult().map_err(Denial::Execution)?;
            let entry = read_entry(&mut input, execution)?;
            ledger.restore_entry(entry)?;
        }
        if !input.0.is_empty() {
            return Err(Denial::Malformed);
        }
        Ok(ledger)
    }

    fn restore_entry(&mut self, entry: HomeForkEntry) -> Result<(), Denial> {
        let id = entry.id;
        if id.0 == 0
            || id.0 > self.position
            || self
                .entries
                .last_key_value()
                .is_some_and(|(prior, _)| prior >= &id)
            || (entry.phase == HomeForkPhase::Published && entry.pin.is_none())
            || entry.clock_unix_nanos < entry.manifest.clock_unix_nanos
            || entry.clock_unix_nanos.is_some() != entry.manifest.clock_unix_nanos.is_some()
        {
            return Err(Denial::Malformed);
        }
        entry.manifest.validate()?;
        if let Some(parent) = entry.manifest.parent {
            self.attach_child(parent)?;
        }
        if entry.phase != HomeForkPhase::Retired
            && self
                .live_names
                .insert(entry.manifest.name.clone(), id)
                .is_some()
        {
            return Err(Denial::Malformed);
        }
        if matches!(
            entry.phase,
            HomeForkPhase::Declared | HomeForkPhase::Retiring
        ) {
            self.unsettled.insert(id);
        }
        self.entries.insert(id, entry);
        Ok(())
    }
}

fn read_entry(
    input: &mut Input<'_>,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<HomeForkEntry, Denial> {
    let id = HomeForkId(input.u64()?);
    let phase = match input.byte()? {
        0 => HomeForkPhase::Declared,
        1 => HomeForkPhase::Published,
        2 => HomeForkPhase::Retiring,
        3 => HomeForkPhase::Retired,
        _ => return Err(Denial::Malformed),
    };
    let pin = input.optional()?.map(PinId::from_retention_owner);
    let clock_unix_nanos = input.optional()?;
    let tag = input.byte()?;
    let target = input.array()?;
    let dry_run_target = match tag {
        0 if target == [0; 32] => None,
        1 => Some(target),
        _ => return Err(Denial::Malformed),
    };
    let manifest = decode_manifest(input)?;
    let memory = super::reserve_entry(execution, &manifest)?;
    Ok(HomeForkEntry {
        id,
        phase,
        pin,
        clock_unix_nanos,
        dry_run_target,
        manifest: Arc::new(manifest),
        _memory: memory,
    })
}
