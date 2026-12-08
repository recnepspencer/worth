//! Registration selection at the native prerequisite boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InvariantStage {
    Native,
    NativeAfterBoundary {
        packet_offset: usize,
    },
    CustomAfterBoundary {
        packet_offset: usize,
    },
    Custom {
        packet_offset: usize,
    },
    /// Low-level planning courts inspect the complete registration inventory.
    #[cfg(test)]
    All,
}

impl InvariantStage {
    pub(super) fn registration_points(
        self,
        point: crate::contracts::validation::data::execution::InvariantExecutionPoint,
    ) -> [Option<crate::contracts::validation::data::execution::InvariantExecutionPoint>; 2] {
        use crate::contracts::validation::data::execution::InvariantExecutionPoint as Point;
        match self {
            Self::NativeAfterBoundary { .. } => [
                Some(Point::MutationSensitive),
                Some(Point::SnapshotPublication),
            ],
            Self::CustomAfterBoundary { .. } => [
                Some(Point::MutationSensitive),
                Some(Point::SnapshotPublication),
            ],
            _ => [Some(point), None],
        }
    }
    pub(crate) fn has_registrations(
        self,
        runtime: &crate::validation::engine::InvariantRuntimeView<'_>,
        point: crate::contracts::validation::data::execution::InvariantExecutionPoint,
    ) -> bool {
        self.registration_points(point)
            .into_iter()
            .flatten()
            .any(|point| {
                (self.native()
                    && !runtime.schema_contract_runtime.invariant_points[point as usize].is_empty())
                    || (self.custom()
                        && runtime
                            .schema_contract_runtime
                            .custom_invariant_registries
                            .at(point)
                            .next()
                            .is_some())
            })
    }

    pub(super) fn native(self) -> bool {
        !matches!(self, Self::Custom { .. } | Self::CustomAfterBoundary { .. })
    }

    pub(super) fn custom(self) -> bool {
        !matches!(self, Self::Native | Self::NativeAfterBoundary { .. })
    }

    pub(super) fn packet_offset(self) -> usize {
        match self {
            Self::Custom { packet_offset }
            | Self::CustomAfterBoundary { packet_offset }
            | Self::NativeAfterBoundary { packet_offset } => packet_offset,
            _ => 0,
        }
    }
}
