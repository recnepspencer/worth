/// Governs updates independently of the column's value codec.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ColumnPosture {
    #[default]
    Writable,
    ReadOnly,
    Key,
}

impl ColumnPosture {
    pub const fn writable(self) -> bool {
        matches!(self, Self::Writable)
    }
}
