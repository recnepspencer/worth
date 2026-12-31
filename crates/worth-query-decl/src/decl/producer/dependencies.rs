use super::{FieldId, MemoFootprint, ProducerDecl, Read, Reproducibility, TypeId};

impl ProducerDecl {
    /// Whether the output declared is `T` itself, not a type of its
    /// encoding.
    pub(crate) fn hands_over<T: 'static>(&self) -> bool {
        self.output_type == TypeId::of::<T>()
    }

    pub(super) fn visit_inputs(&self, mut visit: impl FnMut(Read, bool)) {
        if let Some((rank, owner)) = self.rank {
            visit(Read::Rank(rank, owner), false);
        }
        Read::visit(self.reads, false, &mut visit);
    }

    pub(crate) fn sources(&self) -> Vec<(Read, bool)> {
        let mut sources = Vec::new();
        self.visit_inputs(|r, included| sources.push((r, included)));
        sources
    }

    /// Whether the declared inputs name this row, without allocating a manifest.
    pub const fn reads_row(&self, row: &str) -> bool {
        if let Some(subject) = self.subject
            && crate::names::same_name(subject.name(), row)
        {
            return true;
        }
        if let Some((rank, owner)) = self.rank
            && Read::contains_row(&[Read::Rank(rank, owner)], row)
        {
            return true;
        }
        Read::contains_row(self.reads, row)
    }

    /// Shared by the derive's compile-time check and program assembly.
    #[doc(hidden)]
    pub const fn undeclared_memo_field(&self) -> Option<FieldId> {
        let Some(memo) = self.memo else {
            return None;
        };
        let mut fields = memo.fields();
        while let [field, rest @ ..] = fields {
            if !Read::contains_field(self.reads, *field) {
                return Some(*field);
            }
            fields = rest;
        }
        None
    }

    pub const fn memo_footprint(&self) -> Option<MemoFootprint> {
        self.memo
    }

    pub const fn is_required(&self) -> bool {
        self.subject.is_some()
    }

    pub const fn reproducibility_posture(&self) -> Reproducibility {
        self.reproducibility
    }

    /// Whether every call must run the producer rather than reuse a cached
    /// output.
    pub const fn requires_fresh_occurrence(&self) -> bool {
        self.fresh_occurrence
    }
}
