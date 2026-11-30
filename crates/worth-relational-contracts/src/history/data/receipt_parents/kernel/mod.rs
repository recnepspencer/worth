#![allow(unexpected_cfgs)]

//! The checked parent list of one Relational commit receipt.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them: every `ReceiptParents` value
//! names at most two distinct commits, and [`ReceiptParents::from_ordered`] and
//! [`ReceiptParents::followed_by`] admit exactly the lists that do.

#[macro_use]
mod macros;

#[cfg(not(verus_keep_ghost))]
use crate::history::data::coordinates::CommitId;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

// The verifier compiles this module alone, so it names the one-field
// coordinate it compares. The bodies below are shared with `cargo`.
#[cfg(verus_keep_ghost)]
verus! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct CommitId(pub u64);

    /// The wire and constructor contract: `0..=2` distinct commits.
    pub open spec fn valid_parents(ids: Seq<CommitId>) -> bool {
        ids.len() <= 2 && forall|i: int, j: int| #![auto]
            0 <= i < j < ids.len() ==> ids[i] != ids[j]
    }
}

verus_items! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum ParentShape {
        Root,
        Linear([CommitId; 1]),
        Merge([CommitId; 2]),
    }

    /// Ordered parents of a commit: none, one, or two distinct commits.
    ///
    /// The mainline parent comes first. A merge source, when present, is a
    /// different commit. No value of this type violates either rule.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ReceiptParents {
        shape: ParentShape,
    }

    /// Why a parent list is not a receipt's parents.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ReceiptParentsError {
        /// The list names this commit twice.
        DuplicateParent { parent: CommitId },
        /// The list names more than two commits.
        TooManyParents,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl ReceiptParents {
        pub closed spec fn view(&self) -> Seq<CommitId> {
            match self.shape {
                ParentShape::Root => Seq::empty(),
                ParentShape::Linear(ids) => ids@,
                ParentShape::Merge(ids) => ids@,
            }
        }

        #[verifier::type_invariant]
        spec fn is_valid(&self) -> bool {
            valid_parents(self.view())
        }

        /// Every value reachable through this module satisfies the contract.
        pub proof fn lemma_every_value_is_valid(tracked &self)
            ensures valid_parents(self.view()),
        {
            use_type_invariant(self);
        }
    }

    /// Once a decoder's prefix is refused, no longer list is admissible, so
    /// refusing at the first bad element loses no valid list.
    pub proof fn lemma_invalid_prefix_stays_invalid(ids: Seq<CommitId>, next: CommitId)
        requires !valid_parents(ids),
        ensures !valid_parents(ids.push(next)),
    {
        if ids.len() <= 2 {
            let longer = ids.push(next);
            let (i, j) = choose|i: int, j: int| #![auto]
                0 <= i < j < ids.len() && ids[i] == ids[j];
            assert(longer[i] == longer[j]);
        }
    }

    /// The wire list determines the value: decoding what was encoded is the
    /// identity on every reachable value.
    fn wire_round_trip(parents: &ReceiptParents) -> (decoded: ReceiptParents)
        ensures decoded.view() =~= parents.view(), decoded.same_shape(parents),
    {
        let decoded = ReceiptParents::from_ordered(parents.as_slice());
        match decoded {
            Ok(decoded) => {
                proof! {
                    match (decoded.shape, parents.shape) {
                        (ParentShape::Linear(l), ParentShape::Linear(r)) => { assert(l@ =~= r@); }
                        (ParentShape::Merge(l), ParentShape::Merge(r)) => { assert(l@ =~= r@); }
                        _ => {}
                    }
                }
                decoded
            }
            Err(_) => unreached(),
        }
    }

    impl ReceiptParents {
        pub closed spec fn same_shape(&self, other: &Self) -> bool {
            match (self.shape, other.shape) {
                (ParentShape::Root, ParentShape::Root) => true,
                (ParentShape::Linear(l), ParentShape::Linear(r)) => l@ == r@,
                (ParentShape::Merge(l), ParentShape::Merge(r)) => l@ == r@,
                _ => false,
            }
        }
    }
}

receipt_parents_fn! {
    /// A root commit's parents.
    pub fn empty() -> (parents: Self);
    ensures { parents.view() == Seq::<CommitId>::empty(), }
    body {
        Self { shape: ParentShape::Root }
    }
}

receipt_parents_fn! {
    /// An ordinary commit's one parent.
    pub fn single(parent: CommitId) -> (parents: Self);
    ensures { parents.view() =~= seq![parent], }
    body {
        Self { shape: ParentShape::Linear([parent]) }
    }
}

receipt_parents_fn! {
    /// A merge of `source` into `mainline`. Merging a commit with itself is
    /// refused.
    pub fn merge(mainline: CommitId, source: CommitId) -> (merged: Result<Self, ReceiptParentsError>);
    ensures {
        match merged {
            Ok(parents) => mainline != source && parents.view() =~= seq![mainline, source],
            Err(refused) => mainline == source
                && refused == (ReceiptParentsError::DuplicateParent { parent: mainline }),
        },
    }
    body {
        if mainline.0 == source.0 {
            return Err(ReceiptParentsError::DuplicateParent { parent: mainline });
        }
        verified! { assert([mainline, source]@ =~= seq![mainline, source]); }
        Ok(Self { shape: ParentShape::Merge([mainline, source]) })
    }
}

receipt_parents_fn! {
    /// Project a World merge's two parents onto Relational history.
    ///
    /// Each argument is the commit that World parent selects. World may
    /// advance another component while keeping the same Relational basis, so
    /// two distinct World parents can select one commit; Relational then
    /// records that commit once. World's own parent record keeps both.
    pub fn from_world_parents(mainline: CommitId, source: CommitId) -> (parents: Self);
    ensures {
        parents.view() =~= if mainline == source {
            seq![mainline]
        } else {
            seq![mainline, source]
        },
    }
    body {
        match Self::merge(mainline, source) {
            Ok(merged) => merged,
            Err(_) => Self::single(mainline),
        }
    }
}

receipt_parents_fn! {
    /// Append the next parent, as a decoder reads a list in order.
    pub fn followed_by(self, next: CommitId) -> (grown: Result<Self, ReceiptParentsError>);
    ensures {
        match grown {
            Ok(parents) => parents.view() =~= self.view().push(next)
                && valid_parents(self.view().push(next)),
            Err(_) => !valid_parents(self.view().push(next)),
        },
    }
    body {
        verified! { use_type_invariant(&self); }
        match self.shape {
            ParentShape::Root => Ok(Self::single(next)),
            ParentShape::Linear([mainline]) => {
                let merged = Self::merge(mainline, next);
                verified! {
                    let grown = self.view().push(next);
                    assert(grown =~= seq![mainline, next]);
                    assert(mainline == next ==> grown[0] == grown[1]);
                }
                merged
            }
            ParentShape::Merge(_) => Err(ReceiptParentsError::TooManyParents),
        }
    }
}

receipt_parents_fn! {
    /// Admit exactly the ordered lists of at most two distinct commits.
    pub fn from_ordered(ids: &[CommitId]) -> (admitted: Result<Self, ReceiptParentsError>);
    ensures {
        match admitted {
            Ok(parents) => parents.view() =~= ids@ && valid_parents(ids@),
            Err(_) => !valid_parents(ids@),
        },
    }
    body {
        match ids.len() {
            0 => Ok(Self::empty()),
            1 => Ok(Self::single(ids[0])),
            2 => Self::merge(ids[0], ids[1]),
            _ => Err(ReceiptParentsError::TooManyParents),
        }
    }
}

receipt_parents_fn! {
    /// The parents in order, mainline first. This list is also the wire form.
    pub fn as_slice(&self) -> (ids: &[CommitId]);
    ensures { ids@ =~= self.view() && valid_parents(ids@), }
    body {
        verified! { use_type_invariant(self); }
        match &self.shape {
            ParentShape::Root => &[],
            ParentShape::Linear(ids) => ids.as_slice(),
            ParentShape::Merge(ids) => ids.as_slice(),
        }
    }
}

receipt_parents_fn! {
    pub fn len(&self) -> (count: usize);
    ensures { count == self.view().len() && count <= 2, }
    body {
        self.as_slice().len()
    }
}

receipt_parents_fn! {
    /// Whether this is a root commit's parent list.
    pub fn is_empty(&self) -> (empty: bool);
    ensures { empty == (self.view().len() == 0), }
    body {
        self.len() == 0
    }
}

receipt_parents_fn! {
    /// The parent this commit continues, if it is not a root.
    pub fn mainline(&self) -> (parent: Option<CommitId>);
    ensures {
        match parent {
            Some(id) => self.view().len() > 0 && self.view()[0] == id,
            None => self.view().len() == 0,
        },
    }
    body {
        match self.shape {
            ParentShape::Root => None,
            ParentShape::Linear([mainline]) => Some(mainline),
            ParentShape::Merge([mainline, _]) => Some(mainline),
        }
    }
}

receipt_parents_fn! {
    /// The commit merged into the mainline, if this is a merge.
    pub fn merge_source(&self) -> (parent: Option<CommitId>);
    ensures {
        match parent {
            Some(id) => self.view().len() == 2 && self.view()[1] == id && self.view()[0] != id,
            None => self.view().len() < 2,
        },
    }
    body {
        verified! { use_type_invariant(self); }
        match self.shape {
            ParentShape::Root | ParentShape::Linear(_) => None,
            ParentShape::Merge([_, source]) => Some(source),
        }
    }
}
