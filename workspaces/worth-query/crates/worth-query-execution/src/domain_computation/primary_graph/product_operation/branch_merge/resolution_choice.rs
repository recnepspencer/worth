//! Typed review choices and their canonical, portable journal representation.

use worth_foundational::facade::AspectValue;

use super::resolution::{WorthQueryNamingResolutionPosture, WorthQueryResolvedSide};

/// A choice of edge, or a replacement for one contested payload field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryRelationResolution {
    KeepTarget,
    KeepSource,
    KeepBothWithPayload(AspectValue),
}

/// A choice between the deleted record and the surviving modification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryLifecycleResolution {
    AcceptDelete,
    KeepModifiedAndRestore,
    KeepModifiedAndRestoreAncestors,
}

/// Each choice binds its family as well as its value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryResolutionChoice {
    Value(WorthQueryResolvedSide),
    Relation(WorthQueryRelationResolution),
    Lifecycle(WorthQueryLifecycleResolution),
    Naming(WorthQueryNamingResolutionPosture),
}

/// Canonical bytes shared by custody and packet encoding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryRecordedResolution(Box<[u8]>);

impl WorthQueryRecordedResolution {
    pub fn encode(choice: &WorthQueryResolutionChoice) -> Option<Self> {
        use WorthQueryLifecycleResolution as Lifecycle;
        use WorthQueryRelationResolution as Relation;
        use WorthQueryResolutionChoice as Choice;

        let bytes = match choice {
            Choice::Value(side) => vec![0, side.code()],
            Choice::Relation(relation) => match relation {
                Relation::KeepTarget => vec![1, 0],
                Relation::KeepSource => vec![1, 1],
                Relation::KeepBothWithPayload(value) => {
                    if !portable(value) {
                        return None;
                    }
                    let mut encoded = vec![1, 2];
                    let payload = serde_json::to_vec(value).ok()?;
                    if serde_json::from_slice::<AspectValue>(&payload)
                        .ok()
                        .as_ref()
                        != Some(value)
                    {
                        return None;
                    }
                    encoded.extend(payload);
                    encoded
                }
            },
            Choice::Lifecycle(lifecycle) => vec![
                2,
                match lifecycle {
                    Lifecycle::AcceptDelete => 0,
                    Lifecycle::KeepModifiedAndRestore => 1,
                    Lifecycle::KeepModifiedAndRestoreAncestors => 2,
                },
            ],
            Choice::Naming(posture) => vec![3, posture.side().code()],
        };
        Some(Self(bytes.into_boxed_slice()))
    }

    pub fn read(bytes: &[u8]) -> Option<Self> {
        let choice = decode(bytes)?;
        let canonical = Self::encode(&choice)?;
        (canonical.bytes() == bytes).then_some(canonical)
    }

    pub fn choice(&self) -> Option<WorthQueryResolutionChoice> {
        decode(self.bytes())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

fn decode(bytes: &[u8]) -> Option<WorthQueryResolutionChoice> {
    use WorthQueryLifecycleResolution as Lifecycle;
    use WorthQueryRelationResolution as Relation;
    use WorthQueryResolutionChoice as Choice;
    Some(match bytes {
        [0, side] => Choice::Value(WorthQueryResolvedSide::of_code(*side)?),
        [1, 0] => Choice::Relation(Relation::KeepTarget),
        [1, 1] => Choice::Relation(Relation::KeepSource),
        [1, 2, payload @ ..] => Choice::Relation(Relation::KeepBothWithPayload(
            serde_json::from_slice(payload).ok()?,
        )),
        [2, 0] => Choice::Lifecycle(Lifecycle::AcceptDelete),
        [2, 1] => Choice::Lifecycle(Lifecycle::KeepModifiedAndRestore),
        [2, 2] => Choice::Lifecycle(Lifecycle::KeepModifiedAndRestoreAncestors),
        [3, side] => Choice::Naming(WorthQueryNamingResolutionPosture::from_side(
            WorthQueryResolvedSide::of_code(*side)?,
        )),
        _ => return None,
    })
}

/// Existing branch values may carry local references. A newly authored
/// replacement must be portable across Homes that transport the packet.
fn portable(value: &AspectValue) -> bool {
    use worth_foundational::facade::InternedString;
    !matches!(
        value,
        AspectValue::EntityRef(_)
            | AspectValue::ContentRef(_)
            | AspectValue::String(InternedString::Stored(_) | InternedString::Symbol(_))
    )
}
