//! The members of a set that a patch changes.
use worth_merge_algebra::reconciler::PatchedTag;
use worth_runtime_world::facade::PatchDirection;

use super::intents::Birth;
use super::patch_edge::{PatchEdge, PatchedMember};
use super::policies::WorthQuerySetDiscipline;
use super::relations::{state_images, MemberChange, SetMember};
use super::WorthQueryBranchMergeDenial as Denial;

/// One add as a patch sees it, and the relation it is or would create.
struct RankedAdd {
    add: usize,
    birth: Birth,
    tag: PatchedTag,
}

impl SetMember {
    /// Apply or compensate what an edge did to this member.
    pub(super) fn patched(
        &self,
        edge: &PatchEdge<'_>,
        discipline: WorthQuerySetDiscipline,
        relation: &str,
    ) -> Result<MemberChange, Denial> {
        if !self.adds.iter().any(|add| add.patched) {
            return Ok(MemberChange::Settled {
                create: Vec::new(),
                delete: Vec::new(),
            });
        }
        let ranked = self.ranked(edge.direction);
        let tags = ranked.iter().map(|ranked| ranked.tag).collect();
        let images = state_images(None, None, None);
        let settled = edge.member(discipline.policy(), images, &tags, relation)?;
        let PatchedMember::Settled { live, again } = settled else {
            return Ok(MemberChange::Conflict {
                bases_disagree: false,
            });
        };
        let is_live = |ranked: &&RankedAdd| live.binary_search(&ranked.tag.tag).is_ok();
        let made = ranked
            .iter()
            .filter(|ranked| is_live(ranked) && !ranked.tag.target)
            .map(|ranked| (ranked.add, ranked.birth));
        let removed = ranked
            .iter()
            .filter(|ranked| ranked.tag.parent && !ranked.tag.commit)
            .map(|ranked| (ranked.add, Birth::Fresh));
        Ok(MemberChange::Settled {
            create: made.chain(removed.take(again)).collect(),
            delete: ranked
                .iter()
                .filter(|ranked| !is_live(ranked) && ranked.tag.target)
                .map(|ranked| ranked.add)
                .collect(),
        })
    }

    /// Ranks ascend. Applying a patch again makes its adds again beside any the
    /// target still has, so those are ranked after all others.
    fn ranked(&self, direction: PatchDirection) -> Vec<RankedAdd> {
        let mut ranked: Vec<_> = self
            .adds
            .iter()
            .enumerate()
            .map(|(add, sides)| {
                let (before, after) = (sides.bases[0].is_some(), sides.source.is_some());
                let (parent, commit) = match direction {
                    PatchDirection::Compensate => (after, before),
                    PatchDirection::Forward | PatchDirection::Reapply => (before, after),
                };
                RankedAdd {
                    add,
                    birth: sides.birth,
                    tag: PatchedTag {
                        tag: add as u64,
                        parent,
                        commit,
                        target: sides.target.is_some(),
                        seen: sides.seen,
                    },
                }
            })
            .collect();
        if direction == PatchDirection::Reapply {
            let mut again = Vec::new();
            for held in &mut ranked {
                let tag = &mut held.tag;
                if tag.commit && !tag.parent && tag.target {
                    tag.commit = false;
                    again.push(held.add);
                }
            }
            for add in again {
                ranked.push(RankedAdd {
                    add,
                    birth: Birth::Fresh,
                    tag: PatchedTag {
                        tag: ranked.len() as u64,
                        parent: false,
                        commit: true,
                        target: false,
                        seen: false,
                    },
                });
            }
        }
        ranked
    }
}
