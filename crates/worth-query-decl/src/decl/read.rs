//! Typed inputs lowered from a producer or named read set.
use crate::{
    decl::IndexDecl, decl::LinkedInput, decl::ReachDecl, decl::ReductionDecl, decl::RelationDecl,
    naming::NamingSchemeDecl, row::FieldId,
};

/// Resolve the name only when lowering the manifest. Ranked outputs can
/// refer to one another, so reading their declarations during const
/// evaluation would create a cycle.
#[derive(Clone, Copy)]
pub struct ProducerRef(fn() -> &'static str);

impl ProducerRef {
    pub const fn of<W: crate::decl::WorthProducer>() -> Self {
        Self(|| W::PRODUCER.name())
    }

    pub fn name(self) -> &'static str {
        (self.0)()
    }
}

impl std::fmt::Debug for ProducerRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.name().fmt(f)
    }
}

impl PartialEq for ProducerRef {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}
impl Eq for ProducerRef {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Read {
    Field(FieldId),
    Evaluates(FieldId),
    Outgoing(&'static RelationDecl),
    Incoming(&'static RelationDecl),
    Uses(ProducerRef, &'static str),
    /// An installed question another recipe may ask.
    Asks(ProducerRef),
    /// A relation fold read as its whole summary.
    Folds(&'static str),
    Probes(&'static IndexDecl),
    Names(&'static NamingSchemeDecl),
    Linked(&'static LinkedInput),
    Earlier(FieldId),
    UsesEarlier(ProducerRef, &'static str),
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

    /// The rows this input observes. An included set names its own.
    const fn rows(self) -> [Option<&'static str>; 3] {
        match self {
            Self::Field(f) | Self::Earlier(f) | Self::Evaluates(f) => [Some(f.row()), None, None],
            Self::Outgoing(r) | Self::Incoming(r) | Self::Predecessor(r) | Self::Disputes(r) => {
                [Some(r.name()), Some(r.from()), Some(r.to())]
            }
            Self::Uses(_, row) | Self::UsesEarlier(_, row) => [Some(row), None, None],
            Self::Probes(i) | Self::ProbesEarlier(i) => [Some(i.on()), None, None],
            Self::Names(s) => [Some(s.entity()), None, None],
            Self::Reaches(r) => [Some(r.over().name()), None, None],
            Self::Rank(rank, owner) => [Some(rank.row()), Some(owner.row()), None],
            Self::Linked(l) => [Some(l.relation().from()), None, None],
            // A summary or a child's answer supplies itself, never the rows beneath it.
            Self::Includes(_)
            | Self::Departing(_)
            | Self::Reduces(_)
            | Self::Asks(_)
            | Self::Folds(_) => [None; 3],
        }
    }

    pub(crate) fn add_rows(self, rows: &mut Vec<&'static str>) {
        rows.extend(self.rows().into_iter().flatten());
    }

    pub(crate) const fn contains_row(mut reads: &[Self], row: &str) -> bool {
        while let [read, tail @ ..] = reads {
            if let Self::Includes(inputs) = read
                && Self::contains_row(inputs, row)
            {
                return true;
            }
            let rows = read.rows();
            let mut rows = rows.as_slice();
            while let [name, rest @ ..] = rows {
                if let Some(name) = name
                    && crate::names::same_name(name, row)
                {
                    return true;
                }
                rows = rest;
            }
            reads = tail;
        }
        false
    }
}
