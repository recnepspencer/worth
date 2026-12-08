#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalBinaryFormatError {
    UnsupportedPageSize(u32),
}
