#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhysicalWorkSignalFamily {
    ReadFault,
    ExactWriteback,
    Publication,
    Lifecycle,
    WalAppend,
    DurabilityBarrier,
    CheckpointCapture,
    RootPublication,
    WalReclamation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalWorkSignalFamilySet(u16);

impl PhysicalWorkSignalFamilySet {
    pub const fn none() -> Self {
        Self(0)
    }

    pub const fn all() -> Self {
        Self(0b1_1111_1111)
    }

    pub const fn only(family: PhysicalWorkSignalFamily) -> Self {
        Self(family_bit(family))
    }

    pub const fn with(mut self, family: PhysicalWorkSignalFamily) -> Self {
        self.0 |= family_bit(family);
        self
    }

    pub const fn contains(self, family: PhysicalWorkSignalFamily) -> bool {
        self.0 & family_bit(family) != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(super) const fn bits(self) -> u16 {
        self.0
    }
}

const fn family_bit(family: PhysicalWorkSignalFamily) -> u16 {
    match family {
        PhysicalWorkSignalFamily::ReadFault => 1 << 0,
        PhysicalWorkSignalFamily::ExactWriteback => 1 << 1,
        PhysicalWorkSignalFamily::Publication => 1 << 2,
        PhysicalWorkSignalFamily::Lifecycle => 1 << 3,
        PhysicalWorkSignalFamily::WalAppend => 1 << 4,
        PhysicalWorkSignalFamily::DurabilityBarrier => 1 << 5,
        PhysicalWorkSignalFamily::CheckpointCapture => 1 << 6,
        PhysicalWorkSignalFamily::RootPublication => 1 << 7,
        PhysicalWorkSignalFamily::WalReclamation => 1 << 8,
    }
}
