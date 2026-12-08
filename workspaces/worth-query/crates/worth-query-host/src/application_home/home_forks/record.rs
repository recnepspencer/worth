//! The canonical frame of one catalog record.
use super::manifest::{
    is_scoped, isolation_of, isolation_tag, principals_of, principals_tag, MAXIMUM_EFFECT_CLASSES,
    MAXIMUM_EFFECT_CLASS_BYTES, MAXIMUM_TEXT_BYTES,
};
use super::{HomeForkDenial as Denial, HomeForkForker, HomeForkId, HomeForkManifest};
use sha2::{Digest, Sha256};
use worth_foundational::facade::{ForkEffectScope, HomeIdentity, HomeIncarnationDomain};
use worth_runtime_world::facade::PinId;

const MAGIC: &[u8; 8] = b"WRTHFORK";
const VERSION: u16 = 1;
const HEADER_BYTES: usize = MAGIC.len() + 2 + 16 + 8;
const CHECKSUM_BYTES: usize = 32;

/// No frame holds more than a declaration's four bounded texts and its
/// bounded effect scope.
pub(super) const MAXIMUM_FRAME_BYTES: u64 = (HEADER_BYTES
    + CHECKSUM_BYTES
    + 4 * (4 + MAXIMUM_TEXT_BYTES)
    + 4
    + MAXIMUM_EFFECT_CLASSES * (4 + MAXIMUM_EFFECT_CLASS_BYTES)
    + 128) as u64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum HomeForkRecord {
    Declared(HomeForkManifest),
    Pinned { fork: HomeForkId, pin: PinId },
    Published { fork: HomeForkId },
    ClockSet { fork: HomeForkId, unix_nanos: u64 },
    DryRunPrepared { fork: HomeForkId, target: [u8; 32] },
    DryRunVoided { fork: HomeForkId },
    Retiring { fork: HomeForkId },
    Retired { fork: HomeForkId },
}

pub(super) fn digest(frame: &[u8]) -> [u8; 32] {
    Sha256::digest(frame).into()
}

pub(super) fn encode(home: HomeIdentity, position: u64, record: &HomeForkRecord) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&home.bytes());
    out.extend_from_slice(&position.to_le_bytes());
    match record {
        HomeForkRecord::Declared(manifest) => {
            out.push(0);
            encode_manifest(manifest, &mut out);
        }
        HomeForkRecord::Pinned { fork, pin } => {
            out.push(1);
            out.extend_from_slice(&fork.0.to_le_bytes());
            out.extend_from_slice(&pin.ordinal().to_le_bytes());
        }
        HomeForkRecord::Published { fork } => tagged(2, *fork, &mut out),
        HomeForkRecord::ClockSet { fork, unix_nanos } => {
            tagged(3, *fork, &mut out);
            out.extend_from_slice(&unix_nanos.to_le_bytes());
        }
        HomeForkRecord::DryRunPrepared { fork, target } => {
            tagged(4, *fork, &mut out);
            out.extend_from_slice(target);
        }
        HomeForkRecord::DryRunVoided { fork } => tagged(5, *fork, &mut out),
        HomeForkRecord::Retiring { fork } => tagged(6, *fork, &mut out),
        HomeForkRecord::Retired { fork } => tagged(7, *fork, &mut out),
    }
    let checksum = Sha256::digest(&out);
    out.extend_from_slice(&checksum);
    out
}

fn tagged(tag: u8, fork: HomeForkId, out: &mut Vec<u8>) {
    out.push(tag);
    out.extend_from_slice(&fork.0.to_le_bytes());
}

pub(super) fn manifest_len(manifest: &HomeForkManifest) -> usize {
    // Four sized texts, domain, isolation/principal tags, the scope a scoped
    // isolation carries and three optional u64s.
    let scope = match is_scoped(manifest.isolation) {
        true => {
            4 + manifest
                .effects
                .classes()
                .map(|class| 4 + class.len())
                .sum::<usize>()
        }
        false => 0,
    };
    scope
        + 4 * 4
        + manifest.name.len()
        + manifest.branch.len()
        + manifest.forker.issuer().len()
        + manifest.forker.subject().len()
        + 32
        + 2
        + 3 * 9
}

pub(super) fn encode_manifest(manifest: &HomeForkManifest, out: &mut Vec<u8>) {
    for text in [
        manifest.name.as_str(),
        manifest.branch.as_str(),
        manifest.forker.issuer(),
        manifest.forker.subject(),
    ] {
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    }
    out.extend_from_slice(&manifest.domain.bytes());
    out.push(isolation_tag(manifest.isolation));
    if is_scoped(manifest.isolation) {
        out.extend_from_slice(&(manifest.effects.classes().len() as u32).to_le_bytes());
        for class in manifest.effects.classes() {
            out.extend_from_slice(&(class.len() as u32).to_le_bytes());
            out.extend_from_slice(class.as_bytes());
        }
    }
    out.push(principals_tag(manifest.principals));
    for value in [
        manifest.parent.map(|parent| parent.0),
        manifest.clock_unix_nanos,
        manifest.lease_ends_unix_nanos,
    ] {
        out.push(u8::from(value.is_some()));
        out.extend_from_slice(&value.unwrap_or(0).to_le_bytes());
    }
}

/// Decode the frame recorded at `position`, refusing every other home's.
pub(super) fn decode(
    home: HomeIdentity,
    position: u64,
    frame: &[u8],
) -> Result<HomeForkRecord, Denial> {
    let body = frame
        .len()
        .checked_sub(CHECKSUM_BYTES)
        .ok_or(Denial::Malformed)?;
    let (body, checksum) = frame.split_at(body);
    if Sha256::digest(body).as_slice() != checksum {
        return Err(Denial::Malformed);
    }
    let mut input = Input(body);
    if input.take(MAGIC.len())? != MAGIC
        || input.array::<2>()? != VERSION.to_le_bytes()
        || input.array::<16>()? != home.bytes()
        || input.u64()? != position
    {
        return Err(Denial::Malformed);
    }
    let record = decode_record(&mut input)?;
    match input.0.is_empty() {
        true => Ok(record),
        false => Err(Denial::Malformed),
    }
}

fn decode_record(input: &mut Input<'_>) -> Result<HomeForkRecord, Denial> {
    let tag = input.byte()?;
    if tag == 0 {
        return decode_manifest(input).map(HomeForkRecord::Declared);
    }
    let fork = HomeForkId(input.u64()?);
    Ok(match tag {
        1 => HomeForkRecord::Pinned {
            fork,
            pin: PinId::from_retention_owner(input.u64()?),
        },
        2 => HomeForkRecord::Published { fork },
        3 => HomeForkRecord::ClockSet {
            fork,
            unix_nanos: input.u64()?,
        },
        4 => HomeForkRecord::DryRunPrepared {
            fork,
            target: input.array()?,
        },
        5 => HomeForkRecord::DryRunVoided { fork },
        6 => HomeForkRecord::Retiring { fork },
        7 => HomeForkRecord::Retired { fork },
        _ => return Err(Denial::Malformed),
    })
}

pub(super) fn decode_manifest(input: &mut Input<'_>) -> Result<HomeForkManifest, Denial> {
    let [name, branch, issuer, subject] =
        [input.text()?, input.text()?, input.text()?, input.text()?];
    let domain = HomeIncarnationDomain::from_entropy(input.array()?).ok_or(Denial::Malformed)?;
    let isolation = isolation_of(input.byte()?).ok_or(Denial::Malformed)?;
    let effects = match is_scoped(isolation) {
        true => decode_scope(input)?,
        false => ForkEffectScope::empty(),
    };
    let principals = principals_of(input.byte()?).ok_or(Denial::Malformed)?;
    let parent = input.optional()?.map(HomeForkId);
    let clock_unix_nanos = input.optional()?;
    let lease_ends_unix_nanos = input.optional()?;
    Ok(HomeForkManifest {
        name,
        domain,
        isolation,
        effects,
        principals,
        branch,
        parent,
        forker: HomeForkForker::new(issuer, subject),
        clock_unix_nanos,
        lease_ends_unix_nanos,
    })
}

/// A scope recorded in canonical order: each class once, ascending.
fn decode_scope(input: &mut Input<'_>) -> Result<ForkEffectScope, Denial> {
    let count = u32::from_le_bytes(input.array()?) as usize;
    if count > MAXIMUM_EFFECT_CLASSES {
        return Err(Denial::Malformed);
    }
    let mut classes: Vec<String> = Vec::with_capacity(count);
    for _ in 0..count {
        let class = input.bounded_text(MAXIMUM_EFFECT_CLASS_BYTES)?;
        if class.is_empty() || classes.last().is_some_and(|prior| *prior >= class) {
            return Err(Denial::Malformed);
        }
        classes.push(class);
    }
    Ok(classes.into_iter().collect())
}

pub(super) struct Input<'a>(pub(super) &'a [u8]);

#[cfg(test)]
#[path = "record_scope_tests.rs"]
mod scope_tests;

impl<'a> Input<'a> {
    pub(super) fn take(&mut self, count: usize) -> Result<&'a [u8], Denial> {
        if count > self.0.len() {
            return Err(Denial::Malformed);
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    pub(super) fn array<const N: usize>(&mut self) -> Result<[u8; N], Denial> {
        self.take(N)?.try_into().map_err(|_| Denial::Malformed)
    }

    pub(super) fn byte(&mut self) -> Result<u8, Denial> {
        self.array::<1>().map(|[byte]| byte)
    }

    pub(super) fn u64(&mut self) -> Result<u64, Denial> {
        self.array().map(u64::from_le_bytes)
    }

    pub(super) fn optional(&mut self) -> Result<Option<u64>, Denial> {
        match (self.byte()?, self.u64()?) {
            (0, 0) => Ok(None),
            (1, value) => Ok(Some(value)),
            _ => Err(Denial::Malformed),
        }
    }

    fn text(&mut self) -> Result<String, Denial> {
        self.bounded_text(MAXIMUM_TEXT_BYTES)
    }

    fn bounded_text(&mut self, maximum: usize) -> Result<String, Denial> {
        let length = u32::from_le_bytes(self.array()?) as usize;
        if length > maximum {
            return Err(Denial::Malformed);
        }
        std::str::from_utf8(self.take(length)?)
            .map(str::to_owned)
            .map_err(|_| Denial::Malformed)
    }
}
