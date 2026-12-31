use std::sync::Arc;
use worth_query_decl::lowering::Read;
use worth_query_decl::{lowering::FieldId, lowering::IndexDecl, lowering::LinkedInput};

type Name = &'static str;
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub(in crate::produce) enum ReadOp {
    Field(FieldId),
    Earlier(FieldId),
    Evaluates(FieldId),
    Outgoing(Name),
    Incoming(Name),
    Output(Name),
    Probe(Name),
    Names(Name),
    Linked(Name, Option<Name>, Option<Name>, FieldId),
    EarlierOutput(Name),
    EarlierProbe(Name),
    Departing(FieldId),
    Predecessor(Name),
    Disputes(Name),
    Reaches(Name),
    Rank,
    Work,
    Departures(Name),
    Presence(Name),
    EarlierPresence(Name),
    Reduced(Name),
    Members,
}
use ReadOp as Op;
impl ReadOp {
    pub(super) fn earlier(self) -> bool {
        matches!(
            self,
            Self::EarlierPresence(_)
                | Self::Earlier(_)
                | Self::EarlierProbe(_)
                | Self::EarlierOutput(_)
        )
    }
    pub(super) fn link(l: &LinkedInput) -> Self {
        Self::Linked(
            l.relation().name(),
            l.back().map(|r| r.name()),
            l.keyed_child().map(|c| c.name()),
            l.field(),
        )
    }
}
pub(in crate::produce) struct Manifest(pub(super) Arc<[Op]>);
impl Manifest {
    /// A group or component subject also grants its own membership.
    pub(in crate::produce) fn lower(reads: &[Read], grouped: bool) -> Self {
        let mut ops = vec![Op::Work];
        if grouped {
            ops.push(Op::Members);
        }
        for &input in reads {
            let op = match input {
                Read::Field(f) => {
                    ops.push(Op::Presence(f.row()));
                    Op::Field(f)
                }
                Read::Earlier(f) => {
                    ops.push(Op::EarlierPresence(f.row()));
                    Op::Earlier(f)
                }
                Read::Evaluates(f) => Op::Evaluates(f),
                Read::Outgoing(r) => Op::Outgoing(r.name()),
                Read::Incoming(r) => Op::Incoming(r.name()),
                Read::Uses(p, _) => Op::Output(p.name()),
                Read::UsesEarlier(p, _) => Op::EarlierOutput(p.name()),
                Read::Probes(i) => Op::Probe(i.name()),
                Read::ProbesEarlier(i) => Op::EarlierProbe(i.name()),
                Read::Names(s) => Op::Names(s.name()),
                Read::Linked(l) => Op::link(l),
                Read::Departing(f) => {
                    ops.push(Op::Departures(f.row()));
                    Op::Departing(f)
                }
                Read::Predecessor(r) => Op::Predecessor(r.name()),
                Read::Disputes(r) => Op::Disputes(r.name()),
                Read::Reaches(r) => Op::Reaches(r.name()),
                Read::Rank(..) => Op::Rank,
                Read::Reduces(d) => Op::Reduced(d.name),
                // Assembly refuses a demand on a settled producer.
                Read::Asks(_) | Read::Folds(_) | Read::Includes(_) => continue,
            };
            ops.push(op);
        }
        Self::sorted(ops)
    }
    pub(in crate::produce) fn witness(
        fields: &[FieldId],
        links: &[LinkedInput],
        probes: &[IndexDecl],
    ) -> Self {
        let mut ops = vec![Op::Work];
        ops.extend(fields.iter().copied().map(Op::Field));
        ops.extend(links.iter().map(Op::link));
        ops.extend(probes.iter().map(|i| Op::Probe(i.name())));
        Self::sorted(ops)
    }
    fn sorted(mut ops: Vec<Op>) -> Self {
        ops.sort_unstable();
        ops.dedup();
        Self(ops.into())
    }
    pub(super) fn contains(&self, op: Op) -> bool {
        self.0.binary_search(&op).is_ok()
    }
}
