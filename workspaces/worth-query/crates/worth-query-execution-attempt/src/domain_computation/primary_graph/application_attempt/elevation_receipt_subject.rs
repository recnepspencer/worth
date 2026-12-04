//! The lifecycle subject and upper bound projected by every elevation receipt.
macro_rules! elevation_receipt_subject {
    ($receiver:ident, $subject:expr, $bound:expr) => {
        pub const fn requester(&$receiver) -> worth_relational::facade::identity::EntityId {
            $subject.requester()
        }

        pub const fn resource(&$receiver) -> worth_relational::facade::identity::EntityId {
            $subject.resource()
        }

        pub const fn grant(&$receiver) -> worth_relational::facade::identity::EntityId {
            $subject.grant()
        }

        pub fn action(&$receiver) -> &worth_foundational::facade::AspectValue {
            $bound.action()
        }

        pub fn purpose(&$receiver) -> &worth_foundational::facade::AspectValue {
            $bound.purpose()
        }

        pub fn field(&$receiver) -> Option<&worth_foundational::facade::AspectValue> {
            $bound.field()
        }

        pub fn magnitude(&$receiver) -> Option<&worth_foundational::facade::AspectValue> {
            $bound.magnitude()
        }

        pub fn cardinality(&$receiver) -> u32 {
            $bound.cardinality()
        }

        pub const fn reason(&$receiver) -> &worth_foundational::facade::AspectValue {
            $subject.reason()
        }

        pub const fn issued_at(&$receiver) -> &worth_foundational::facade::AspectValue {
            $subject.issued_at()
        }

        pub const fn expires_at(&$receiver) -> &worth_foundational::facade::AspectValue {
            $subject.expires_at()
        }
    };
}

macro_rules! elevation_receipt_entities {
    ($receiver:ident, $subject:expr) => {
        pub const fn approver(&$receiver) -> worth_relational::facade::identity::EntityId {
            $subject.approver()
        }

        pub const fn elevation(&$receiver) -> worth_relational::facade::identity::EntityId {
            $subject.elevation()
        }

        pub const fn review(&$receiver) -> worth_relational::facade::identity::EntityId {
            $subject.review()
        }
    };
}

pub(super) use {elevation_receipt_entities, elevation_receipt_subject};
