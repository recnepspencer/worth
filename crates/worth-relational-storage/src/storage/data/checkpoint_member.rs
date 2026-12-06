//! The bytes or original member location carried by a checkpoint capture.
use crate::durability::medium::RelationalDurableMemberLocator;

/// One content-addressed member selected by a checkpoint capture. A carried
/// member already belongs to the selected durable checkpoint. A placed member
/// was handed to the destination while the capture ran and is durable there,
/// outside any selected value; publication adopts it. Publication must
/// preserve every member's membership along with the new manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationalCheckpointMember {
    New {
        locator: RelationalDurableMemberLocator,
        bytes: worth_execution::ExecutionImmutableBytes,
    },
    Carried {
        locator: RelationalDurableMemberLocator,
    },
    Placed {
        locator: RelationalDurableMemberLocator,
    },
}

impl RelationalCheckpointMember {
    pub fn locator(&self) -> RelationalDurableMemberLocator {
        match self {
            Self::New { locator, .. } | Self::Carried { locator } | Self::Placed { locator } => {
                *locator
            }
        }
    }
}
