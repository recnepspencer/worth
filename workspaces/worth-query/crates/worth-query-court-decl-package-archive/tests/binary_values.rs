//! Reference-free wire values used by both archived field owners.
use worth_query_decl::facade::WorthBinaryValue;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "archive.tests.position", version = 2, validate = position_is_valid)]
pub(super) struct Position(pub(super) u16);

fn position_is_valid(position: &Position) -> Result<(), &'static str> {
    if position.0 == 0 {
        Err("position must be positive")
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth_binary(namespace = "archive.tests.measurement", version = 3)]
pub(super) struct Measurement {
    pub(super) position: Position,
    pub(super) valid: bool,
}
