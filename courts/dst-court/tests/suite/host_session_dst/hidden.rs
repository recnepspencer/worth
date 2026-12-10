//! Hidden writes: what the second twin alone runs, none of which alice may
//! observe. Bob books ledger lines (a table alice holds no grant on) and
//! deletes them again (a placement leaving the directory),
//! edits the sensitive cost of docs alice may see but not its cost,
//! gains and loses grants of his own, joins and leaves his own group, and
//! runs keyed runs of his own.

use dst_court::Rng;
use worth_query_host::{Ability, Error, Grant, GrantTarget, Rights, RunKey};

use super::plan::Plan;
use super::program::{Doc, Ledger};
use super::world::{World, FOLDERS};

#[derive(Clone, Copy, Debug)]
pub enum Hidden {
    Book { amount: i64 },
    Unbook { amount: i64 },
    Cost { doc: usize, cost: i64 },
    Grant { folder: usize },
    Revoke { folder: usize },
    Join,
    Leave,
    GroupGrant { folder: usize },
    Keyed { at: u64 },
}

impl Hidden {
    pub fn draw(rng: &mut Rng, plan: &Plan) -> Self {
        let folder = rng.index(FOLDERS);
        match rng.below(9) {
            0 => Self::Book {
                amount: rng.range(1, 100) as i64,
            },
            8 => Self::Unbook {
                amount: rng.range(1, 100) as i64,
            },
            1 if !plan.docs.is_empty() => Self::Cost {
                doc: rng.index(plan.docs.len()),
                cost: rng.range(1, 1_000) as i64,
            },
            2 => Self::Grant { folder },
            3 => Self::Revoke { folder },
            4 => Self::Join,
            5 => Self::Leave,
            6 => Self::GroupGrant { folder },
            _ => Self::Keyed { at: plan.ops },
        }
    }

    /// Runs the hidden write in `world` as bob; a refusal is only traced,
    /// as alice observes neither it nor its absence.
    pub fn apply(self, world: &World, plan: &Plan) -> Result<(), Error> {
        let (bob, ids) = (&world.auditor, world.ids);
        let governance = world.home.governance();
        let read = Rights::of(&[Ability::Read]);
        let label = |what: &str, folder: usize| {
            governance.grant_id(format!("bob {what} {folder}").as_bytes())
        };
        match self {
            Self::Book { amount } => (bob.batch())
                .and_then(|b| b.run(|w| w.insert(Ledger { amount })))
                .map(|_| ()),
            Self::Unbook { amount } => {
                let (line, _) = bob.batch()?.run(|w| w.insert(Ledger { amount }))?;
                (bob.batch()?.run(|w| w.delete(line))).map(|_| ())
            }
            Self::Cost { doc, cost } => (bob.batch())
                .and_then(|b| b.run(|w| w.set(plan.doc(doc, 1), Doc::COST, cost)))
                .map(|_| ()),
            Self::Grant { folder } => {
                let target = GrantTarget::Entity(ids.folders[folder].id());
                governance.grant(&Grant::allow(label("reads", folder), ids.bob, read, target))
            }
            Self::Revoke { folder } => governance.revoke(
                GrantTarget::Entity(ids.folders[folder].id()),
                label("reads", folder),
            ),
            Self::Join => governance.add_member(ids.bob, ids.bobs),
            Self::Leave => governance.remove_member(ids.bob, ids.bobs),
            Self::GroupGrant { folder } => {
                let target = GrantTarget::Entity(ids.folders[folder].id());
                governance.grant(&Grant::allow(
                    label("group", folder),
                    ids.bobs,
                    read,
                    target,
                ))
            }
            Self::Keyed { at } => {
                let mut raw = [0xB0; 32];
                raw[..8].copy_from_slice(&at.to_be_bytes());
                (bob.run_with_key(RunKey::unbounded(raw), raw, |w| {
                    w.insert(Ledger { amount: 1 }).map(|_| ())
                }))
                .map(|_| ())
            }
        }
    }
}
