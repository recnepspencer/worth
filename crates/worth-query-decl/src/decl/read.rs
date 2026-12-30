//! Typed inputs lowered from a producer or named read set.
use crate::{
    FieldId, IndexDecl, LinkedInput, NamingSchemeDecl, ReachDecl, ReductionDecl, RelationDecl,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Read {
    Field(FieldId),
    Evaluates(FieldId),
    Outgoing(&'static RelationDecl),
    Incoming(&'static RelationDecl),
    Uses(&'static str, &'static str),
    Probes(&'static IndexDecl),
    Names(&'static NamingSchemeDecl),
    Linked(&'static LinkedInput),
    Earlier(FieldId),
    UsesEarlier(&'static str, &'static str),
    ProbesEarlier(&'static IndexDecl),
    Departing(FieldId),
    Predecessor(&'static RelationDecl),
    Disputes(&'static RelationDecl),
    Reaches(&'static ReachDecl),
    Includes(&'static [Read]),
    Rank(FieldId, FieldId),
    Reduces(&'static ReductionDecl),
}

impl Read {
    pub(crate) fn visit(inputs: &[Self], included: bool, visit: &mut impl FnMut(Self, bool)) {
        for &input in inputs {
            if let Self::Includes(set) = input {
                Self::visit(set, true, visit);
            } else {
                visit(input, included);
            }
        }
    }

    pub(crate) const fn contains_field(mut reads: &[Self], field: FieldId) -> bool {
        while let [read, tail @ ..] = reads {
            if let Self::Field(f) = read
                && crate::names::same_name(f.row(), field.row())
                && f.index() == field.index()
            {
                return true;
            }
            if let Self::Includes(inputs) = read
                && Self::contains_field(inputs, field)
            {
                return true;
            }
            reads = tail;
        }
        false
    }

    pub(crate) fn add_rows(self, rows: &mut Vec<&'static str>) {
        match self {
            Self::Field(f) | Self::Earlier(f) | Self::Evaluates(f) => rows.push(f.row()),
            Self::Outgoing(r) | Self::Incoming(r) | Self::Predecessor(r) | Self::Disputes(r) => {
                rows.extend([r.name(), r.from(), r.to()])
            }
            Self::Uses(_, row) | Self::UsesEarlier(_, row) => rows.push(row),
            Self::Probes(i) | Self::ProbesEarlier(i) => rows.push(i.on()),
            Self::Names(s) => rows.push(s.entity()),
            Self::Reaches(r) => rows.push(r.over().name()),
            Self::Rank(rank, owner) => rows.extend([rank.row(), owner.row()]),
            Self::Linked(l) => rows.push(l.relation().from()),
            // A fold supplies its summary, never the rows beneath it.
            Self::Includes(_) | Self::Departing(_) | Self::Reduces(_) => (),
        }
    }
}
