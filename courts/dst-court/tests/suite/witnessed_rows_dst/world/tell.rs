//! What a reader is told of one line, in names that mean the same in every
//! home.
use std::collections::BTreeMap;
use worth_query_ops::OpsReadExt;

use worth_query_decl::{Disclosed, EntityId, IndexProbe, SettledRef, SpatialBox};
use worth_query_host::PinnedSnapshot;
use worth_query_ops::Gap;

use super::World;
use crate::suite::witnessed_rows_dst::program::{Areas, Close, FindClose, Placed, Works};

/// Two placed members by their trails, and what the reader is told of them.
type Pairs = BTreeMap<(u64, u64), (i64, String)>;
/// Gaps by producer and the labels of their key.
type Gaps = Vec<(&'static str, Vec<String>, String)>;

/// How a snapshot's prices are told. An expected answer ignores those the
/// reader it stands for would be refused.
#[derive(Clone, Copy)]
pub enum Prices {
    Shown,
    Withheld,
    Ignored,
}

/// Everything a reader is told of one line, with no home's own identities.
#[derive(Debug, PartialEq)]
pub struct Told {
    roots: Vec<(BTreeMap<u64, i64>, Gaps)>,
    ends: BTreeMap<(usize, u64), (Pairs, Gaps)>,
}

impl Told {
    pub fn pairs(&self) -> usize {
        self.ends.values().map(|(pairs, _)| pairs.len()).sum()
    }

    pub fn gaps(&self) -> usize {
        self.ends.values().map(|(_, gaps)| gaps.len()).sum()
    }
}

impl World {
    pub fn tell(&self, pin: &PinnedSnapshot<Works>, reads: Prices) -> Told {
        let mut told = Told {
            roots: Vec::new(),
            ends: BTreeMap::new(),
        };
        let everywhere = SpatialBox::new([-1e6; 3], [1e6; 3]).expect("a box");
        let mut trails = BTreeMap::new();
        for (at, root) in self.ids.roots.iter().enumerate() {
            let probe = IndexProbe::overlapping_in(*root, everywhere).expect("a probe");
            let page = pin.settled::<Areas>(&probe).expect("a page");
            let (rows, gaps) = page.into_parts();
            let mut placed = BTreeMap::new();
            for (id, row) in &rows {
                let Placed { trail, pose, .. } = row.decode().expect("an open row");
                trails.insert(id.id(), (at, trail, *id));
                assert_eq!(placed.insert(trail, pose), None, "one row for a trail");
            }
            told.roots.push((placed, self.named(gaps, &trails)));
        }
        for &(root, trail, end) in trails.values() {
            let page = pin
                .pairs::<FindClose>(worth_query_ops::PairQuery::Left(end))
                .expect("a page");
            let (rows, gaps) = page.into_parts();
            let mut pairs = BTreeMap::new();
            for (_id, row) in &rows {
                let end = |id: EntityId| trails[&id].1;
                let (left, right) = (row.value(Close::LEFT), row.value(Close::RIGHT));
                let shown = "an open field";
                let left = left.expect(shown).present().expect(shown);
                let right = right.expect(shown).present().expect(shown);
                let ends = (end(left.id()), end(right.id()));
                let ends = (ends.0.min(ends.1), ends.0.max(ends.1));
                let weight = row.value(Close::WEIGHT).expect(shown);
                let weight = weight.present().expect(shown);
                let price = row.value(Close::PRICE).expect("a disclosed field");
                let price = match reads {
                    Prices::Shown => format!("{price:?}"),
                    Prices::Withheld => {
                        assert!(matches!(price, Disclosed::Withheld));
                        "withheld".into()
                    }
                    Prices::Ignored => "withheld".into(),
                };
                assert_eq!(pairs.insert(ends, (weight, price)), None);
            }
            let gaps = self.named(gaps, &trails);
            told.ends.insert((root, trail), (pairs, gaps));
        }
        told
    }

    /// Gaps by the labels of the rows their keys are made of.
    fn named(
        &self,
        gaps: Vec<Gap>,
        trails: &BTreeMap<EntityId, (usize, u64, SettledRef<Placed>)>,
    ) -> Gaps {
        let mut names = BTreeMap::new();
        for (at, root) in self.ids.roots.iter().enumerate() {
            names.insert(root.id().to_le_bytes(), format!("root {at}"));
        }
        for (at, member) in &self.ids.members {
            names.insert(member.id().to_le_bytes(), format!("member {at}"));
        }
        for (id, (root, trail, _)) in trails {
            names.insert(id.to_le_bytes(), format!("placed {root} {trail}"));
        }
        let named = gaps.into_iter().map(|gap| {
            let mut key: Vec<_> = (gap.key.chunks(EntityId::WIRE_BYTES))
                .map(|id| {
                    let named = names.iter().find(|(known, _)| known.as_slice() == id);
                    named.expect("a gap names rows the reader sees").1.clone()
                })
                .collect();
            if gap.producer == "works.find_close" {
                // Which end is the left one follows identities.
                key.sort();
            }
            (gap.producer, key, format!("{:?}", gap.reason))
        });
        let mut named: Vec<_> = named.collect();
        named.sort();
        named
    }
}
