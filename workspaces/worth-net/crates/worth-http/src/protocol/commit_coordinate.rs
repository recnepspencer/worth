use std::fmt::Write;

use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableWorldOwnerIdentity, HomeIdentity, WorldOwnerSlotIdentity,
};

const PREFIX: &str = "worth-commit-v1.";

pub(super) fn decode(value: &str) -> Option<DurableCompositeCommitIdentity> {
    let (home, coordinate) = value.strip_prefix(PREFIX)?.split_once('.')?;
    let (slot, ordinal) = coordinate.split_once('.')?;
    let mut bytes = [0; 16];
    if home.len() != bytes.len() * 2
        || !home
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&home[index * 2..][..2], 16).ok()?;
    }
    let owner = DurableWorldOwnerIdentity::from_recorded(
        HomeIdentity::from_observed_bytes(bytes).ok()?,
        WorldOwnerSlotIdentity::from_recorded(decimal(slot)?),
    );
    Some(DurableCompositeCommitIdentity::from_recorded(
        owner,
        decimal(ordinal)?,
    ))
}

pub(super) fn encode(commit: DurableCompositeCommitIdentity) -> String {
    let owner = commit.owner();
    let mut coordinate = String::from(PREFIX);
    for byte in owner.home().bytes() {
        write!(coordinate, "{byte:02x}").expect("String writes are infallible");
    }
    write!(coordinate, ".{}.{}", owner.slot().get(), commit.ordinal())
        .expect("String writes are infallible");
    coordinate
}

fn decimal(value: &str) -> Option<u64> {
    if value.is_empty()
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    value.parse().ok()
}
