use std::collections::BTreeSet;

use worth_query_decl::{
    BlobField, BoundedString, EntityRef, FieldRef, InlineBytes, SecretEnvelope, SecretField,
    SpatialBox, WorthBinaryValue, WorthSchema,
};

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.photo")]
pub struct Photo {
    pub width: u32,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "acme.scan")]
pub struct Scan {
    pub width: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.owner")]
pub struct Owner {
    pub code: BoundedString<16>,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.vendor")]
pub struct Vendor {
    pub code: BoundedString<16>,
}

#[derive(WorthSchema)]
#[worth(entity = "acme.asset")]
pub struct Asset {
    pub image: BlobField<Photo>,
    pub pin: SecretField<u32>,
    #[worth(weak_ref = "original allocation provenance")] pub owner: EntityRef<Owner>,
    pub label: BoundedString<16>,
    pub bounds: SpatialBox<3>,
    pub floor: u16,
    pub labels: BTreeSet<BoundedString<16>>,
}

const OTHER_PAYLOAD: FieldRef<Asset, BlobField<Scan>> = FieldRef::new(0);
const ENVELOPE: FieldRef<Asset, SecretEnvelope> = FieldRef::new(1);
const OTHER_ENTITY: FieldRef<Asset, EntityRef<Vendor>> = FieldRef::new(2);
const WIDER_TEXT: FieldRef<Asset, BoundedString<64>> = FieldRef::new(3);
const BOX_AS_BYTES: FieldRef<Asset, InlineBytes<64>> = FieldRef::new(4);
const WIDER_INT: FieldRef<Asset, u64> = FieldRef::new(5);
const WIDER_LABELS: FieldRef<Asset, BTreeSet<BoundedString<64>>> = FieldRef::new(6);

fn main() {}
