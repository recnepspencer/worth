//! Fresh handles. A transaction reserves one run per disclosure partition
//! it actually creates in. The run is shared by rehearsals of that operation,
//! while each draft numbers its own rows. Neither unrelated transactions
//! nor the contents of the parent enter an entity handle.
use super::Tx;
use crate::kernel::{advance_birth, birth_partition, birth_run, TransactionStamp};
use crate::rows::{
    cell, key_entities, LoggedWrite, RowChange, RowKey, RowSpace, StoredCell, SystemCluster,
    NO_ITEM,
};
use crate::Error;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_value::Value;

type Runs = BTreeMap<RowKey, u64>;

#[derive(Default)]
pub(super) struct Issued(Mutex<Runs>);

/// One admitted operation. Clone this nonce for another preparation of
/// the same operation. The private sequence distinguishes log operations,
/// while the reservations are scoped to the rows the operation creates.
#[derive(Clone)]
pub struct TxNonce {
    pub(super) sequence: u64,
    branch_key: [u8; 32],
    key: Option<worth_store::BirthKey>,
    runs: Arc<Mutex<Runs>>,
}

impl TxNonce {
    /// The Home resolves an immutable branch label on the opening root.
    /// The built-in main line has the reserved all-zero name key.
    pub fn new(sequence: u64, branch_key: [u8; 32], key: Option<worth_store::BirthKey>) -> Self {
        Self {
            sequence,
            branch_key,
            key,
            runs: Arc::default(),
        }
    }

    fn reserve(&self, key: RowKey, rows: &RowSpace, issued: &Issued) -> Result<u64, Error> {
        let mut reserved = self.runs.lock().map_err(|_| Error::Poisoned)?;
        if let Some(&number) = reserved.get(&key) {
            return Ok(number);
        }
        let stored = rows.get(&key)?;
        let durable = stored.map_or(Ok(0), |row| high_water(row.cell()))?;
        let mut issued = issued.0.lock().map_err(|_| Error::Poisoned)?;
        let last = issued.entry(key).or_default();
        let number = birth_run(durable, *last).ok_or(Error::Corrupt("birth runs exhausted"))?;
        *last = number;
        reserved.insert(key, number);
        Ok(number)
    }

    pub(super) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.runs, &other.runs)
    }
}

#[derive(Clone, Default)]
pub(super) struct Births {
    runs: BTreeMap<RowKey, Run>,
    writers: BTreeMap<(EntityId, SchemaAspectId, TableId), u64>,
}

#[derive(Clone)]
struct Run {
    number: u64,
    next: u64,
    seed: Derivation,
}

fn high_water(row: &StoredCell) -> Result<u64, Error> {
    match row.fields()? {
        [Value::UInt(n)] if *n > 0 => Ok(*n),
        _ => Err(Error::Corrupt("birth high water")),
    }
}

impl Births {
    pub(super) fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    pub(super) fn record(&self, writes: &mut Vec<LoggedWrite>) {
        writes.extend(self.runs.iter().map(|(&key, run)| {
            LoggedWrite::authored(key, Some(cell(vec![Value::UInt(run.number)])))
        }));
    }
}

/// The same join at publication and replay. A reservation is not a read
/// dependency: two otherwise disjoint creators can both commit.
pub(super) fn advance(changes: &mut Vec<RowChange>) -> Result<(), Error> {
    for change in &mut *changes {
        if change.key.cluster() != SystemCluster::Births.id() {
            continue;
        }
        let after = high_water(
            change
                .after
                .as_ref()
                .ok_or(Error::Corrupt("missing birth run"))?,
        )?;
        if let Some(before) = &change.before
            && !advance_birth(high_water(before.cell())?, after)
        {
            change.after = None;
        }
    }
    changes.retain(|c| c.key.cluster() != SystemCluster::Births.id() || c.after.is_some());
    Ok(())
}

impl Tx {
    pub(super) fn transaction_stamp(&self) -> TransactionStamp {
        TransactionStamp {
            head: self.reference.head.to_bytes(),
            clock: self.reference.clock,
            nonce: self.nonce(),
        }
    }

    fn run(&mut self, table: TableId, scope: ScopeKey, owner: EntityId) -> Result<&mut Run, Error> {
        let actor = self
            .authority
            .account_principal()
            .map(|a| u128::from_le_bytes(a.principal().to_le_bytes()));
        let (branch, principal, scope) = birth_partition(
            self.branch.get(),
            self.transaction_stamp(),
            self.rehearsing.operation().branch_key,
            actor,
            scope.get(),
        );
        // Keep all 256 digest bits in the durable address. A system
        // operation is distinct even from a principal with zero bytes.
        let digest = Derivation::new(Domain::Slot)
            .fixed(b"birth-partition")
            .fixed(&branch)
            .fixed(&[u8::from(principal.is_some())])
            .fixed(&principal.unwrap_or_default().to_le_bytes())
            .u64(scope)
            .fixed(&table.get().to_le_bytes())
            .fixed(&owner.to_le_bytes())
            .finish();
        let (high, low) = key_entities(digest);
        let key = RowKey::system(SystemCluster::Births, high, crate::rows::PRESENCE).with_item(low);
        let vacant = match self.created.runs.entry(key) {
            std::collections::btree_map::Entry::Occupied(entry) => return Ok(entry.into_mut()),
            std::collections::btree_map::Entry::Vacant(entry) => entry,
        };
        let number = self.rehearsing.operation().reserve(
            key,
            &self.base.home_rows,
            &self.held.1.registry().births,
        )?;
        let (secret, partition, run) =
            crate::kernel::birth_seed(self.rehearsing.operation().key.as_ref(), digest, number)
                .ok_or(Error::Corrupt("missing birth key"))?;
        let seed = Derivation::new(Domain::Slot)
            .fixed(b"partition-birth")
            .fixed(&secret.run_seed(partition, run));
        Ok(vacant.insert(Run {
            number,
            next: 0,
            seed,
        }))
    }

    pub(super) fn mint(
        &mut self,
        table: TableId,
        scope: ScopeKey,
        owner: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        let run = self.run(table, scope, owner.unwrap_or(NO_ITEM))?;
        let ordinal = run.next;
        run.next = ordinal
            .checked_add(1)
            .ok_or(Error::Corrupt("birth ordinal"))?;
        let seed = run.seed.clone().u64(ordinal >> 48);
        // Two invertible updates permute 48 bits without birthday
        // collisions within a run. Translation modulo 2^63 keeps keyed
        // handles disjoint and gives every run a full-width random start.
        const MASK: u64 = (1 << 24) - 1;
        let low = ordinal & MASK;
        let high = ((ordinal >> 24) ^ seed.clone().u64(0).u64(low).word()) & MASK;
        let low = low ^ (seed.clone().u64(1).u64(high).word() & MASK);
        let slot = (seed.slot() + (high << 24 | low)) & (u64::MAX >> 1);
        Ok(EntityId::new(
            table,
            slot,
            u32::from(self.schema.key_origin_table(table)),
        ))
    }

    /// The writer can become a callback subject before the other ranks
    /// reveal their output counts. Number each writer independently.
    pub(super) fn mint_ranked(
        &mut self,
        table: TableId,
        scope: ScopeKey,
        owner: EntityId,
        writer: RowKey,
    ) -> Result<EntityId, Error> {
        let seed = self.run(table, scope, owner)?.seed.clone();
        let next = self
            .created
            .writers
            .entry((writer.entity(), writer.aspect(), table))
            .or_default();
        let slot = seed
            .fixed(b"ranked-subject")
            .fixed(&writer.entity().to_le_bytes())
            .fixed(&writer.aspect().get().to_le_bytes())
            .u64(*next)
            .slot();
        *next = next
            .checked_add(1)
            .ok_or(Error::Corrupt("ranked birth ordinal"))?;
        Ok(EntityId::new(table, slot, 0))
    }
}
