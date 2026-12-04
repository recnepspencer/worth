/// Query meaning of one co-committed aftermath relation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryAftermathCausalRole {
    RecordedReverse,
    RecordedReapply,
}

impl WorthQueryAftermathCausalRole {
    pub const fn code(self) -> u64 {
        match self {
            Self::RecordedReverse => 3,
            Self::RecordedReapply => 4,
        }
    }
}
