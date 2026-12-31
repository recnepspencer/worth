use super::*;

/// How a child depends on the assembly.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "assembly.kind")]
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
        let ids = edit(s, |d| {
            let mut ids = Vec::new();
            for (x, height) in [
                (50., 9), // 0: a named row
                (50., 9), // 1: an owner with one edge
                (50., 9), // 2: an owner without any
                (50., 9), // 3: another, of which one edge is read
                (0., 9),  // 4: inside the probed region
                (50., 1), // 5..8: three matches over two pages
                (50., 2),
                (50., 3),
                (50., 6), // 8, 9: the grandchildren's rows
                (50., 7),
                (50., 9), // 10, 11: read by no one
                (50., 9),
            ] {
                ids.push(d.insert(solid(x, height))?);
            }
            d.relate::<Contact>(ids[1], ids[10])?;
            Ok(ids)
        });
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
        edit(s, |d| self.touch_in(d, kind));
    }

    pub fn touch_in(&self, d: &mut Draft<'_, Assembly, Edit>, kind: Kind) -> Result<(), Error> {
        let ids = &self.ids;
        match kind {
            Kind::Row => d.set(ids[0], Solid::HEIGHT, 8),
            Kind::AbsentRow => d.insert_keyed(b"absent", solid(50., 9)).map(drop),
            Kind::Edges => d.relate::<Contact>(ids[1], ids[11]),
            Kind::EmptyRange => d.relate::<Contact>(ids[10], ids[2]),
            Kind::OneEdge => d.relate::<Contact>(ids[3], ids[10]),
            Kind::Probe => d.set(ids[4], Solid::AREA, solid(50., 9).area),
            Kind::Query => d.set(ids[7], Solid::HEIGHT, 4),
            Kind::Grandchildren => d.set(ids[9], Solid::HEIGHT, 8),
        }
    }
}
