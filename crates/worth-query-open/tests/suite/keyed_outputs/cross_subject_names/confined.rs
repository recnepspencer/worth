use super::*;
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::lowering::PersistentNameId;
use worth_query_host::{Confined, RawBytes};
use worth_query_ops::OpsReadExt;

/// The rows a stored name leads to.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "storage.lead")]
#[repr(u8)]
pub enum Lead {
    /// All its live descendants.
    Descendants(PersistentNameId) = 1,
    /// The one holder of this side.
    Side(PersistentNameId, u64) = 2,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "storage.locate", question = Lead, output = RawBytes, reads(Parcel::SHELF), memo = none)]
pub struct Locate;

/// The ids of `rows`, in order.
pub(super) fn packed_ids(mut rows: Vec<EntityId>) -> RawBytes {
    rows.sort();
    let bytes: Vec<u8> = rows.into_iter().flat_map(EntityId::to_le_bytes).collect();
    RawBytes::try_new(bytes).unwrap()
}

pub(super) fn locate(r: &Confined<'_, Storage, Locate>, lead: &Lead) -> Result<RawBytes, Error> {
    let found = match lead {
        Lead::Descendants(name) => {
            r.resolve_stored_name(name.to_bytes(), NameSelection::AllDescendants)?
        }
        Lead::Side(name, index) => {
            let side = Side { index: *index };
            r.resolve_stored_side::<ParcelNames, _>(name.to_bytes(), Role::Side, &side)?
        }
    };
    Ok(packed_ids(match found {
        ResolvedName::Exact(id) => vec![id],
        ResolvedName::Plural(ids) => ids,
        ResolvedName::Retired { .. } => Vec::new(),
        ResolvedName::Ambiguous { .. } => panic!("neither selection is ambiguous"),
    }))
}

#[test]
fn persisted_resolution_follows_split_reunion_and_retirement_without_reading_row_fields() {
    let disk = RamDisk::new();
    let w = setup(&disk, &["whole=first", "", ""]);
    let held = w.name(0, "whole");
    let check = |expected: &[EntityId], executions| {
        let pin = w.s.pin().unwrap();
        let lead = || {
            w.home
                .save::<Locate>(&pin, Lead::Descendants(held.id()))
                .unwrap()
        };
        let found = runs::<_, Locate, _>(&w.home, &pin, lead);
        assert_eq!(found, (packed_ids(expected.to_vec()), executions));
    };
    let whole = w.parcel(0, "whole").id();
    check(&[whole], 1);
    check(&[whole], 0);
    w.plan(&[(2, "other=second")]).unwrap();
    check(&[whole], 0);
    w.plan(&[(0, "left<whole#1"), (1, "right<whole#2")])
        .unwrap();
    let left = w.parcel(0, "left").id();
    let right = w.parcel(1, "right").id();
    let mut halves = [left, right];
    halves.sort();
    check(&halves, 1);
    let side = w.s.pin().unwrap().once::<Locate>(Lead::Side(held.id(), 1));
    assert_eq!(side.unwrap(), packed_ids(vec![left]));
    w.plan(&[(0, "joined<left+right"), (1, "")]).unwrap();
    check(&[w.parcel(0, "joined").id()], 1);
    w.plan(&[(0, "")]).unwrap();
    check(&[], 1);
    check(&[], 0);
}
