//! Bind the structural plan to the canonical branch delta, including
//! outputs, edge halves, naming lineage, placements and blob references.

use crate::rows::LoggedWrite;
use crate::Error;
use worth_id::{Derivation, Domain, EntityId};
use worth_merge::MergePlanDigest;
use worth_value::encode_column;

#[derive(Clone, Debug)]
pub(crate) struct GraphPlan {
    pub(crate) structural: MergePlanDigest,
    pub(crate) expected: Option<MergePlanDigest>,
    mint: Option<(EntityId, u64)>,
}

impl GraphPlan {
    pub(crate) fn new(structural: MergePlanDigest, expected: Option<MergePlanDigest>) -> Box<Self> {
        Box::new(Self {
            structural,
            expected,
            mint: None,
        })
    }

    pub(crate) fn begin_subject(&mut self, subject: EntityId) {
        self.mint = Some((subject, 0));
    }

    // Use the target's movement and a subject-local ordinal. Neither a
    // hidden source edit nor another family's work can alter a visible id.
    pub(super) fn slot(&mut self, seed: Derivation, movement: u64) -> u64 {
        let seed = seed.framed(b"graph").u64(movement);
        match &mut self.mint {
            Some((subject, next)) => {
                let slot = seed.fixed(&subject.to_le_bytes()).u64(*next).slot();
                *next += 1;
                slot
            }
            None => seed.fixed(self.structural.as_bytes()).slot(),
        }
    }
}

pub(crate) fn settled_digest(
    plan: MergePlanDigest,
    writes: &[LoggedWrite],
) -> Result<MergePlanDigest, Error> {
    let mut digest = Derivation::new(Domain::MergePlan)
        .framed(b"settled-graph")
        .fixed(plan.as_bytes());
    for write in writes {
        digest = digest.framed(encode_column(write)?.as_bytes());
    }
    Ok(MergePlanDigest::from_bytes(digest.finish()))
}

impl super::Tx {
    pub(crate) fn reviewed_digest(&self, plan: MergePlanDigest) -> Result<MergePlanDigest, Error> {
        settled_digest(plan, &super::authorized::logged(&self.rows.changes()?))
    }
}
