//! Payload custody is judged on the receiving history. A released part can
//! travel without the commit that retired its owner on the sending branch.
use crate::rows::{aspect_key, named, RowSpace};
use crate::{Error, ReadView, Snapshot, StandingVerdict, Tx};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_authz::Audience;
use worth_exec::Work;
use worth_id::{EntityId, SchemaAspectId, TableId};

/// Evidence disclosed by the answer walk on the settled destination.
// v2-guard: plain-data
pub struct FamilyOwner {
    pub standing: StandingVerdict,
    pub supplied: bool,
    pub directory_empty: bool,
}

type Inspect =
    dyn Fn(ReadView, EntityId, &Work) -> Result<Option<FamilyOwner>, Error> + Send + Sync;

/// The part tables' owner and payload aspects and the installed answer walk.
pub struct FamilyCustody {
    parts: BTreeMap<TableId, (SchemaAspectId, SchemaAspectId)>,
    inspect: Box<Inspect>,
}

impl FamilyCustody {
    pub fn new(
        parts: BTreeMap<TableId, (SchemaAspectId, SchemaAspectId)>,
        inspect: impl Fn(ReadView, EntityId, &Work) -> Result<Option<FamilyOwner>, Error>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            parts,
            inspect: Box::new(inspect),
        }
    }

    /// Only authored part edits can clear a payload. Fence their exact
    /// destination parent before settlement, then check the settled rows.
    pub fn guard(self: &Arc<Self>, tx: &mut Tx) -> Result<(), Error> {
        if tx
            .rows
            .changes()?
            .iter()
            .any(|c| self.parts.contains_key(&c.key.entity().table()))
        {
            let custody = self.clone();
            tx.fence_parent();
            tx.answer_checks.push(Arc::new(move |tx, snapshot, work| {
                custody.check(tx, snapshot, tx.authority.account_principal(), work)
            }));
        }
        Ok(())
    }

    pub fn check(
        &self,
        tx: &Tx,
        snapshot: &Snapshot,
        actor: Option<Audience>,
        work: &Work,
    ) -> Result<(), Error> {
        let mut owners = BTreeSet::new();
        let rows = &snapshot.rows;
        for change in tx.rows.changes()?.iter() {
            let part = change.key.entity();
            let Some(&(owner, payload)) = self.parts.get(&part.table()) else {
                continue;
            };
            if !change.key.bundled()
                || (change.key.aspect() != payload && change.key.aspect() != owner)
            {
                continue;
            }
            if let Some(at) = rows.placement(part)?
                && rows
                    .get(&aspect_key(at, part, payload))?
                    .is_some_and(|atom| !atom.cell().is_empty())
            {
                continue;
            }
            let answer = owner_of(rows, part, owner)?.or(owner_of(tx.rows.base(), part, owner)?);
            if let Some(answer) = answer
                && rows.placement(answer)?.is_some()
            {
                owners.insert(answer);
            }
        }
        if owners.is_empty() {
            return Ok(());
        }
        let actor = actor.ok_or(Error::ReleaseUnavailable)?;
        let view = tx.family_view(snapshot, actor)?;
        for owner in owners {
            let found = (self.inspect)(view.with_deadlines(None), owner, work)?
                .ok_or(Error::AskedThenChanged)?;
            if !crate::kernel::release_family(found.standing, found.supplied, found.directory_empty)
            {
                return Err(Error::AskedThenChanged);
            }
        }
        Ok(())
    }
}

fn owner_of(
    rows: &RowSpace,
    part: EntityId,
    aspect: SchemaAspectId,
) -> Result<Option<EntityId>, Error> {
    let Some(at) = rows.placement(part)? else {
        return Ok(None);
    };
    let owner = rows
        .get(&aspect_key(at, part, aspect))?
        .and_then(|atom| named(atom.cell()));
    owner
        .map(Some)
        .ok_or(Error::Corrupt("family part without owner"))
}
