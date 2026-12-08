#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalSpeculativeWorkKind {
    WriteBehind,
}

impl PhysicalSpeculativeWorkKind {
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::WriteBehind => 0,
        }
    }
}
