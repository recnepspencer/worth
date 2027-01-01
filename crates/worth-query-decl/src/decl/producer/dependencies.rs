use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct SharedDecl {
    pub input: TypeFingerprint,
    pub output: TypeFingerprint,
    pub version: u16,
    implementation: TypeId,
}

impl SharedDecl {
    pub const fn of<Q: WorthShared>() -> Self {
        assert!(
            Q::VERSION != 0,
            "a shared evaluation needs a positive version"
        );
        Self {
            input: Q::FINGERPRINT,
            output: Q::Output::FINGERPRINT,
            version: Q::VERSION,
            implementation: TypeId::of::<Q>(),
        }
    }
}

impl ProducerDecl {
    /// Classify observations by row name and whether their supplier needs
    /// a derived value. Names use the row writer directly. An earlier
    /// producer output has a separate edge from its subject's fields.
    pub fn earlier_reads(&self, emitted: impl Fn(&str) -> bool) -> impl Fn(&str, bool) -> bool {
        #[derive(Default)]
        struct RankInputs {
            field: bool,
            probe: bool,
            output: bool,
            current: bool,
            own: bool,
            emitted: bool,
        }
        let mut tables = std::collections::BTreeMap::<_, RankInputs>::new();
        self.visit_inputs(|input, _| match input {
            Read::Earlier(f) => tables.entry(f.row()).or_default().field = true,
            Read::ProbesEarlier(i) => tables.entry(i.on()).or_default().probe = true,
            Read::Field(f) | Read::Evaluates(f) => {
                tables.entry(f.row()).or_default().current = true
            }
            Read::Probes(i) => tables.entry(i.on()).or_default().current = true,
            Read::UsesEarlier(_, row) => tables.entry(row).or_default().output = true,
            Read::Uses(_, row) => tables.entry(row).or_default().current = true,
            // A name follows its row: a prefix beside earlier reads alone,
            // and the settled population otherwise.
            Read::Names(_)
            | Read::Outgoing(_)
            | Read::Incoming(_)
            | Read::Predecessor(_)
            | Read::Disputes(_)
            | Read::Linked(_)
            | Read::Reaches(_)
            | Read::Rank(..)
            | Read::Departing(_)
            | Read::Reduces(_)
            | Read::Asks(_)
            | Read::Folds(_)
            | Read::Includes(_) => {}
        });
        if self.rank.is_some() {
            for name in self.emitted() {
                tables.entry(name).or_default().own = true;
            }
        }
        for (name, reads) in &mut tables {
            reads.emitted = emitted(name);
        }
        move |row, derived_input| {
            tables.get(row).is_some_and(|reads| {
                crate::kernel::earlier_only(
                    reads.field,
                    reads.probe,
                    reads.output,
                    reads.current,
                    reads.own,
                    crate::kernel::ranked_supplier(reads.emitted, derived_input),
                )
            })
        }
    }

    /// Explicitly serialize this stage across ranks in its partition.
    pub const fn global_barrier(self, reason: &'static str) -> Self {
        assert!(
            self.rank.is_some() && self.footprint.is_none() && self.global.is_none(),
            "declare one ranked footprint"
        );
        assert!(
            !reason.trim_ascii().is_empty(),
            "global footprint requires a non-empty reason"
        );
        Self {
            global: Some(reason),
            ..self
        }
    }

    pub const fn global_reason(&self) -> Option<&'static str> {
        self.global
    }

    /// Project this root's stage from a strictly earlier required output.
    pub const fn footprint_from<S: WorthProducer>(self) -> Self {
        assert!(
            self.rank.is_some() && self.global.is_none() && self.footprint.is_none(),
            "declare one ranked footprint"
        );
        Self {
            footprint: Some(crate::decl::ProducerRef::of::<S>()),
            ..self
        }
    }

    pub fn footprint_source(&self) -> Option<&'static str> {
        self.footprint.map(crate::decl::ProducerRef::name)
    }

    pub fn observes_departures(&self) -> bool {
        self.manifest()
            .iter()
            .any(|r| matches!(r, Read::Departing(_)))
    }
    pub fn earlier_outputs(&self) -> Vec<&'static str> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::UsesEarlier(p, _) = r {
                    Some(p.name())
                } else {
                    None
                }
            })
            .collect()
    }
    pub fn upstream(&self) -> Vec<&'static str> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Uses(p, _) = r {
                    Some(p.name())
                } else {
                    None
                }
            })
            .collect()
    }

    /// The authored rank field and owner reference.
    pub const fn rank(&self) -> Option<(FieldId, FieldId)> {
        self.rank
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    pub const fn output(&self) -> TypeFingerprint {
        self.output
    }

    pub const fn is_derived_struct_output(&self) -> bool {
        self.derived_struct_output
    }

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

    pub fn manifest(&self) -> Vec<Read> {
        let mut inputs = Vec::new();
        self.visit_inputs(|r, _| inputs.push(r));
        inputs
    }

    /// Whether [`Self::read_set`] names `row`, decided at compile time.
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

    pub fn read_set(&self) -> Vec<&'static str> {
        let mut rows = Vec::new();
        if let Some(subject) = self.subject {
            rows.push(subject.name());
        }
        self.visit_inputs(|input, _| input.add_rows(&mut rows));
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    pub fn linked_inputs(&self) -> Vec<crate::decl::LinkedInput> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Linked(l) = r {
                    Some(*l)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The questions this recipe may ask of others, by name.
    pub fn asked_inputs(&self) -> Vec<&'static str> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Asks(name) = r {
                    Some(name.name())
                } else {
                    None
                }
            })
            .collect()
    }

    /// The relation folds this recipe may read as whole summaries, by name.
    pub fn fold_inputs(&self) -> Vec<&'static str> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Folds(name) = r {
                    Some(name)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The ordered folds this producer may read as whole summaries.
    pub fn reduction_inputs(&self) -> Vec<crate::decl::ReductionDecl> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Reduces(d) = r {
                    Some(*d)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Shared by the derive's compile-time check and program assembly.
    #[doc(hidden)]
    pub const fn undeclared_memo_field(&self) -> Option<FieldId> {
        if self.is_asked() {
            return None;
        }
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
}
