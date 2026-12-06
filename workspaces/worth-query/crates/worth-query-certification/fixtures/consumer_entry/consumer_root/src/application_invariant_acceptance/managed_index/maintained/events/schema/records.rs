//! One record model owns field lowering and reusable scalar bindings.
use super::*;
use crate::application_invariant_acceptance::catalog_authorization::{
    DirectoryEditor, DirectoryParent,
};
use worth_query_decl::facade::application_schema::{
    fragment::{self, *},
    *,
};
pub struct CatalogRecords;
impl fragment::Fragment for CatalogRecords {
    type Truth = fragment::Branched;
    const NAME: &'static str = "catalog_records";
    type Bindings = CatalogRecordsBindings;
    type Members = (ExternalMapping, Principal, Directory, Item);
}
pub struct CatalogRecordsBindings;
impl fragment::BindingSet for CatalogRecordsBindings {
    type Work<'a> = ValueDecodeAdmission<'a>;
    fn with_admission<T>(
        work: &mut Self::Work<'_>,
        run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
    ) -> T {
        run(work)
    }
}
impl fragment::Scalar<WorthQueryExternalPrincipalIdentity> for CatalogRecordsBindings {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;

    const WRITABLE: bool = false;
}
impl fragment::Scalar<WorthQueryPrincipalMappingStatus> for CatalogRecordsBindings {
    type Binding = WorthQueryPrincipalMappingStatusBinding;

    const WRITABLE: bool = true;
}
impl fragment::Scalar<u64> for CatalogRecordsBindings {
    type Binding = U64ApplicationValueBinding;

    const WRITABLE: bool = false;
}
impl fragment::Scalar<String> for CatalogRecordsBindings {
    type Binding = StringApplicationValueBinding;

    const WRITABLE: bool = false;
}
impl fragment::Scalar<CatalogName> for CatalogRecordsBindings {
    type Binding = NameBinding;

    const WRITABLE: bool = true;
}
impl fragment::Scalar<bool> for CatalogRecordsBindings {
    type Binding = BoolApplicationValueBinding;

    const WRITABLE: bool = true;
}
pub struct ExternalMapping;
impl fragment::Entity for ExternalMapping {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "ExternalMapping";
    type Aspects = (ExternalIdentity,);
    type Relations = (MappingTarget,);
}
pub struct Principal;
impl fragment::Entity for Principal {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Principal";
    type Aspects = (PrincipalFacts,);
    type Relations = ();
}
impl Principal {
    pub fn reference() -> ApplicationEntityRef<Catalog, Self> {
        entity(CatalogRecords, Self)
    }
}
pub struct Directory;
impl fragment::Entity for Directory {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Directory";
    type Aspects = (DirectoryFacts,);
    type Relations = (
        Contains,
        Previous,
        Retires,
        DirectoryEditor<Principal>,
        DirectoryParent<Directory>,
    );
}
impl Directory {
    pub fn reference() -> ApplicationEntityRef<Catalog, Self> {
        entity(CatalogRecords, Self)
    }
    pub fn editor() -> ApplicationRelationRef<Catalog, DirectoryEditor<Principal>, Self, Principal>
    {
        relation(CatalogRecords, Self, DirectoryEditor::marker())
    }

    pub fn parent() -> ApplicationRelationRef<Catalog, DirectoryParent<Self>, Self, Self> {
        relation(CatalogRecords, Self, DirectoryParent::marker())
    }
}
pub struct Item;
impl fragment::Entity for Item {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Item";
    type Aspects = (ItemFacts, Option<ItemBadge>);
    type Relations = (Children,);
}
impl Item {
    pub fn reference() -> ApplicationEntityRef<Catalog, Self> {
        entity(CatalogRecords, Self)
    }
}
pub struct ExternalIdentity;
impl fragment::Aspect for ExternalIdentity {
    const NAME: &'static str = "ExternalIdentity";
    type Row = ExternalIdentityValue;
}

pub struct ExternalIdentityValue {
    pub external_identity_field: WorthQueryExternalPrincipalIdentity,
    pub mapping_status_field: WorthQueryPrincipalMappingStatus,
}
impl fragment::Record<ExternalIdentityValue> for CatalogRecordsBindings {
    fn record() -> impl fragment::Shape<ExternalIdentityValue, Self> {
        fragment::field("ExternalIdentityField", |row: &ExternalIdentityValue| {
            row.external_identity_field.clone()
        })
        .equality_queryable(true)
        .and("MappingStatusField", |row: &ExternalIdentityValue| {
            row.mapping_status_field
        })
        .equality_queryable(true)
        .build(
            |external_identity_field, mapping_status_field, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(ExternalIdentityValue {
                    external_identity_field,
                    mapping_status_field,
                })
            },
        )
    }
}
pub struct PrincipalFacts;
impl fragment::Aspect for PrincipalFacts {
    const NAME: &'static str = "PrincipalFacts";
    type Row = PrincipalFactsValue;
}

pub struct PrincipalFactsValue {
    pub principal_identity_field: u64,
}
impl fragment::Record<PrincipalFactsValue> for CatalogRecordsBindings {
    fn record() -> impl fragment::Shape<PrincipalFactsValue, Self> {
        fragment::field("PrincipalIdentityField", |row: &PrincipalFactsValue| {
            row.principal_identity_field
        })
        .equality_queryable(true)
        .build(
            |principal_identity_field, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(PrincipalFactsValue {
                    principal_identity_field,
                })
            },
        )
    }
}
pub struct DirectoryFacts;
impl fragment::Aspect for DirectoryFacts {
    const NAME: &'static str = "DirectoryFacts";
    type Row = DirectoryFactsValue;
}

pub struct DirectoryFactsValue {
    pub directory_identity: String,
}
impl fragment::Record<DirectoryFactsValue> for CatalogRecordsBindings {
    fn record() -> impl fragment::Shape<DirectoryFactsValue, Self> {
        fragment::field("DirectoryIdentity", |row: &DirectoryFactsValue| {
            row.directory_identity.clone()
        })
        .equality_queryable(true)
        .build(|directory_identity, _: &mut ValueDecodeAdmission<'_>| {
            Ok::<_, std::convert::Infallible>(DirectoryFactsValue { directory_identity })
        })
    }
}
pub struct ItemFacts;
impl fragment::Aspect for ItemFacts {
    const NAME: &'static str = "ItemFacts";
    type Row = ItemFactsValue;
}

pub struct ItemFactsValue {
    pub item_identity: String,
    pub item_name: CatalogName,
    pub item_enabled: bool,
}
impl fragment::Record<ItemFactsValue> for CatalogRecordsBindings {
    fn record() -> impl fragment::Shape<ItemFactsValue, Self> {
        fragment::field("ItemIdentity", |row: &ItemFactsValue| {
            row.item_identity.clone()
        })
        .equality_queryable(true)
        .and("ItemName", |row: &ItemFactsValue| row.item_name.clone())
        .equality_queryable(true)
        .and("ItemEnabled", |row: &ItemFactsValue| row.item_enabled)
        .equality_queryable(true)
        .build(
            |item_identity, item_name, item_enabled, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(ItemFactsValue {
                    item_identity,
                    item_name,
                    item_enabled,
                })
            },
        )
    }
}
pub type ExternalIdentityField = FieldSelection<
    CatalogRecords,
    ExternalMapping,
    ExternalIdentity,
    WorthQueryExternalPrincipalIdentity,
>;

pub fn select_external_identity_field() -> ExternalIdentityField {
    fragment::select_field(
        CatalogRecords,
        ExternalMapping,
        ExternalIdentity,
        "ExternalIdentityField",
    )
}
pub type MappingStatusField = FieldSelection<
    CatalogRecords,
    ExternalMapping,
    ExternalIdentity,
    WorthQueryPrincipalMappingStatus,
>;

pub fn select_mapping_status_field() -> MappingStatusField {
    fragment::select_field(
        CatalogRecords,
        ExternalMapping,
        ExternalIdentity,
        "MappingStatusField",
    )
}
pub type PrincipalIdentityField = FieldSelection<CatalogRecords, Principal, PrincipalFacts, u64>;

pub fn select_principal_identity_field() -> PrincipalIdentityField {
    fragment::select_field(
        CatalogRecords,
        Principal,
        PrincipalFacts,
        "PrincipalIdentityField",
    )
}
pub type DirectoryIdentity = FieldSelection<CatalogRecords, Directory, DirectoryFacts, String>;

pub fn select_directory_identity() -> DirectoryIdentity {
    fragment::select_field(
        CatalogRecords,
        Directory,
        DirectoryFacts,
        "DirectoryIdentity",
    )
}
pub type ItemIdentity = FieldSelection<CatalogRecords, Item, ItemFacts, String>;

pub fn select_item_identity() -> ItemIdentity {
    fragment::select_field(CatalogRecords, Item, ItemFacts, "ItemIdentity")
}
pub type ItemName = FieldSelection<CatalogRecords, Item, ItemFacts, CatalogName>;

pub fn select_item_name() -> ItemName {
    fragment::select_field(CatalogRecords, Item, ItemFacts, "ItemName")
}
pub type ItemEnabled = FieldSelection<CatalogRecords, Item, ItemFacts, bool>;

pub fn select_item_enabled() -> ItemEnabled {
    fragment::select_field(CatalogRecords, Item, ItemFacts, "ItemEnabled")
}
pub struct MappingTarget;
impl fragment::Relation for MappingTarget {
    const NAME: &'static str = "MappingTarget";
    type To = Principal;
}
impl MappingTarget {
    pub fn reference() -> ApplicationRelationRef<Catalog, Self, ExternalMapping, Principal> {
        relation(CatalogRecords, ExternalMapping, Self)
    }
}
pub struct Contains;
impl fragment::Relation for Contains {
    const NAME: &'static str = "Contains";
    type To = Item;
}
impl Contains {
    pub fn reference() -> ApplicationRelationRef<Catalog, Self, Directory, Item> {
        relation(CatalogRecords, Directory, Self)
    }
}
pub struct Children;
impl fragment::Relation for Children {
    const NAME: &'static str = "Children";
    type To = Item;
}
impl Children {
    pub fn reference() -> ApplicationRelationRef<Catalog, Self, Item, Item> {
        relation(CatalogRecords, Item, Self)
    }
}
pub struct Previous;
impl fragment::Relation for Previous {
    const NAME: &'static str = "Previous";
    const CARDINALITY: ApplicationRelationCardinality =
        ApplicationRelationCardinality::new(None, Some(1), None, None, None, None);
    type To = Directory;
}
impl Previous {
    pub fn reference() -> ApplicationRelationRef<Catalog, Self, Directory, Directory> {
        relation(CatalogRecords, Directory, Self)
    }
}
pub struct Retires;
impl fragment::Relation for Retires {
    const NAME: &'static str = "Retires";
    type To = Item;
}
impl Retires {
    pub fn reference() -> ApplicationRelationRef<Catalog, Self, Directory, Item> {
        relation(CatalogRecords, Directory, Self)
    }
}

/// One optional parent owns a required flag and an independently optional detail.
pub struct ItemBadge;
impl fragment::Aspect for ItemBadge {
    const NAME: &'static str = "ItemBadge";
    type Row = ItemBadgeValue;
}
impl ItemBadge {
    pub fn reference() -> fragment::AspectSelection<CatalogRecords, Item, Self> {
        fragment::aspect(CatalogRecords, Item, Self)
    }
}
pub struct ItemBadgeValue {
    pub badge_flag: bool,
    pub badge_detail: Option<bool>,
}
impl fragment::Record<ItemBadgeValue> for CatalogRecordsBindings {
    fn record() -> impl fragment::Shape<ItemBadgeValue, Self> {
        fragment::field("BadgeFlag", |row: &ItemBadgeValue| row.badge_flag)
            .and("BadgeDetail", |row: &ItemBadgeValue| row.badge_detail)
            .build(
                |badge_flag, badge_detail, _: &mut ValueDecodeAdmission<'_>| {
                    Ok::<_, std::convert::Infallible>(ItemBadgeValue {
                        badge_flag,
                        badge_detail,
                    })
                },
            )
    }
}
pub type BadgeFlag = FieldSelection<CatalogRecords, Item, ItemBadge, bool>;

pub fn select_badge_flag() -> BadgeFlag {
    fragment::select_field(CatalogRecords, Item, ItemBadge, "BadgeFlag")
}
pub type BadgeDetail = FieldSelection<CatalogRecords, Item, ItemBadge, bool>;

pub fn select_badge_detail() -> BadgeDetail {
    fragment::select_field(CatalogRecords, Item, ItemBadge, "BadgeDetail")
}
