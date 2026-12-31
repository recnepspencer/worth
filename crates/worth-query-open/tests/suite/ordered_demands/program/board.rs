use super::*;

/// How a child depends on the assembly.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "assembly.kind")]
#[repr(u8)]
pub enum Kind {
    Row = 1,
    AbsentRow = 2,
    Edges = 3,
    EmptyRange = 4,
    OneEdge = 5,
    Probe = 6,
    Query = 7,
    Grandchildren = 8,
}

pub const KINDS: [Kind; 8] = [
    Kind::Row,
    Kind::AbsentRow,
    Kind::Edges,
    Kind::EmptyRange,
    Kind::OneEdge,
    Kind::Probe,
    Kind::Query,
    Kind::Grandchildren,
];

/// The rows each kind of child reads, and how often each child ran.
pub struct Board {
    pub ids: Vec<Id>,
    runs: Runs,
}

impl Board {
    pub fn new(s: &Session<Assembly>, runs: Runs) -> Self {
        let ids = apply(s, vec![AssemblyOp::SeedBoard]);
        Self { ids, runs }
    }

    /// The run counts since the last call.
    pub fn runs(&self) -> [u64; 10] {
        self.runs.take()
    }

    pub fn child(&self, kind: Kind) -> Gauge {
        let at: &[usize] = match kind {
            Kind::Row => &[0],
            Kind::Edges => &[1],
            Kind::EmptyRange => &[2],
            Kind::OneEdge => &[3],
            Kind::Grandchildren => &[8, 9],
            Kind::AbsentRow | Kind::Probe | Kind::Query => &[],
        };
        Gauge::Child(kind, at.iter().map(|&at| self.ids[at]).collect())
    }

    /// Every child, asked one by one or as one batch.
    pub fn fan(&self, batch: bool) -> Fan {
        Fan {
            of: KINDS.map(|kind| self.child(kind)).to_vec(),
            batch,
        }
    }

    /// Changes exactly what a child of `kind` rests on.
    pub fn touch(&self, s: &Session<Assembly>, kind: Kind) {
        apply(s, vec![self.touch_op(kind)]);
    }

    pub fn touch_op(&self, kind: Kind) -> AssemblyOp {
        let ids = &self.ids;
        match kind {
            Kind::Row => AssemblyOp::SetSolidHeight {
                id: ids[0],
                height: 8,
            },
            Kind::AbsentRow => AssemblyOp::InsertSolidKeyed {
                key: text("absent"),
                x: f(50.),
                height: 9,
            },
            Kind::Edges => AssemblyOp::RelateContact {
                from: ids[1],
                to: ids[11],
            },
            Kind::EmptyRange => AssemblyOp::RelateContact {
                from: ids[10],
                to: ids[2],
            },
            Kind::OneEdge => AssemblyOp::RelateContact {
                from: ids[3],
                to: ids[10],
            },
            Kind::Probe => AssemblyOp::SetSolidArea {
                id: ids[4],
                x: f(50.),
            },
            Kind::Query => AssemblyOp::SetSolidHeight {
                id: ids[7],
                height: 4,
            },
            Kind::Grandchildren => AssemblyOp::SetSolidHeight {
                id: ids[9],
                height: 8,
            },
        }
    }
}
