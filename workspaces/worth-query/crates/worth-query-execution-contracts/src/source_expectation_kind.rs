#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQuerySourceExpectationKind {
    Row,
    ResultSet,
}

impl WorthQuerySourceExpectationKind {
    pub const fn code(self) -> u64 {
        match self {
            Self::Row => 1,
            Self::ResultSet => 2,
        }
    }
}
