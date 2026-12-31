//! Classify the flattened manifest once, preserving declaration order and
//! multiplicity for observations. Only the row set is sorted and deduplicated.
use super::{ProducerDecl, Read};
use crate::decl::{IndexDecl, LinkedInput, ReachDecl, ReductionDecl};
use crate::row::FieldId;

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
    pub fields: std::collections::BTreeSet<FieldId>,
    pub indexes: Vec<&'static IndexDecl>,
    pub relations: Vec<Read>,
    pub reaches: Vec<ReachDecl>,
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
}
