//! Classify the flattened manifest once, preserving declaration order and
//! multiplicity for observations. Only the row set is sorted and deduplicated.
use super::{ProducerDecl, Read};
use crate::{LinkedInput, ReductionDecl};

/// An owned projection of a producer declaration. Changing a projection
/// cannot change the declaration or admit a producer.
// v2-guard: plain-data
#[derive(Default)]
pub struct ClassifiedInputs {
    pub manifest: Vec<Read>,
    pub rows: Vec<&'static str>,
    pub upstream: Vec<&'static str>,
    pub earlier: Vec<&'static str>,
    pub linked: Vec<LinkedInput>,
    pub asked: Vec<&'static str>,
    pub folds: Vec<&'static str>,
    pub reductions: Vec<ReductionDecl>,
    pub departures: bool,
    pub fields: std::collections::BTreeSet<crate::FieldId>,
    pub indexes: Vec<&'static crate::IndexDecl>,
    pub relations: Vec<Read>,
    pub reaches: Vec<crate::ReachDecl>,
}

impl ProducerDecl {
    pub fn inputs(&self) -> ClassifiedInputs {
        let mut inputs = ClassifiedInputs::default();
        if let Some(subject) = self.subject {
            inputs.rows.push(subject.name());
        }
        self.visit_inputs(|read, _| {
            inputs.manifest.push(read);
            read.add_rows(&mut inputs.rows);
            match read {
                Read::Uses(p, _) => inputs.upstream.push(p.name()),
                Read::UsesEarlier(p, _) => inputs.earlier.push(p.name()),
                Read::Linked(link) => inputs.linked.push(*link),
                Read::Asks(p) => inputs.asked.push(p.name()),
                Read::Folds(name) => inputs.folds.push(name),
                Read::Reduces(d) => inputs.reductions.push(*d),
                Read::Departing(_) => inputs.departures = true,
                Read::Field(f) | Read::Earlier(f) => {
                    inputs.fields.insert(f);
                }
                Read::Probes(i) | Read::ProbesEarlier(i) => inputs.indexes.push(i),
                Read::Outgoing(_)
                | Read::Incoming(_)
                | Read::Predecessor(_)
                | Read::Disputes(_) => inputs.relations.push(read),
                Read::Reaches(r) => inputs.reaches.push(*r),
                Read::Rank(..) | Read::Evaluates(_) | Read::Names(_) | Read::Includes(_) => {}
            }
        });
        inputs.rows.sort_unstable();
        inputs.rows.dedup();
        inputs
    }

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
}
