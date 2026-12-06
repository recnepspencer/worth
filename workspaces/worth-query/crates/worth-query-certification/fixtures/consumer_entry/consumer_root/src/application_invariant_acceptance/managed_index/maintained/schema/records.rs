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

    const WRITABLE: bool = true;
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
    type Relations = (
        super::protected::access::grants::GrantGrantee,
        super::protected::access::grants::GrantGrantor,
    );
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
        super::geometry::schema::ContainsEdge,
        Shelves,
        super::super::ordered_decision::Previous,
        super::super::ordered_decision::Retires,
        super::super::ordered_decision::Entries,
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
    type Aspects = (ItemFacts,);
    type Relations = ();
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
    pub directory_note: String,
}
impl fragment::Record<DirectoryFactsValue> for CatalogRecordsBindings {
    fn record() -> impl fragment::Shape<DirectoryFactsValue, Self> {
        fragment::field("DirectoryIdentity", |row: &DirectoryFactsValue| {
            row.directory_identity.clone()
        })
        .equality_queryable(true)
        .read_only()
        .and("DirectoryNote", |row: &DirectoryFactsValue| {
            row.directory_note.clone()
        })
        .equality_queryable(true)
        .build(
            |directory_identity, directory_note, _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(DirectoryFactsValue {
                    directory_identity,
                    directory_note,
                })
            },
        )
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
    pub item_bounds: super::bounds::Coordinates,
}
impl fragment::Record<ItemFactsValue> for CatalogRecordsBindings {
    fn record() -> impl fragment::Shape<ItemFactsValue, Self> {
        fragment::field("ItemIdentity", |row: &ItemFactsValue| {
            row.item_identity.clone()
        })
        .equality_queryable(true)
        .read_only()
        .and("ItemName", |row: &ItemFactsValue| row.item_name.clone())
        .equality_queryable(true)
        .and("ItemEnabled", |row: &ItemFactsValue| row.item_enabled)
        .equality_queryable(true)
        .and("ItemBounds", |row: &ItemFactsValue| row.item_bounds)
        .equality_queryable(true)
        .read_only()
        .build(
            |item_identity,
             item_name,
             item_enabled,
             item_bounds,
             _: &mut ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(ItemFactsValue {
                    item_identity,
                    item_name,
                    item_enabled,
                    item_bounds,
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
    fragment::select_field(CatalogRecords, ExternalMapping, ExternalIdentity, "ExternalIdentityField")
}
pub type MappingStatusField = FieldSelection<
    CatalogRecords,
    ExternalMapping,
    ExternalIdentity,
    WorthQueryPrincipalMappingStatus,
>;

pub fn select_mapping_status_field() -> MappingStatusField {
    fragment::select_field(CatalogRecords, ExternalMapping, ExternalIdentity, "MappingStatusField")
}
pub type PrincipalIdentityField = FieldSelection<CatalogRecords, Principal, PrincipalFacts, u64>;

pub fn select_principal_identity_field() -> PrincipalIdentityField {
    fragment::select_field(CatalogRecords, Principal, PrincipalFacts, "PrincipalIdentityField")
}
pub type DirectoryIdentity = FieldSelection<CatalogRecords, Directory, DirectoryFacts, String>;

pub fn select_directory_identity() -> DirectoryIdentity {
    fragment::select_field(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity")
}
pub type DirectoryNote = FieldSelection<CatalogRecords, Directory, DirectoryFacts, String>;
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
/// A shelf Directory groups Directories: a second shared-owner relation.
pub struct Shelves;
impl fragment::Relation for Shelves {
    const NAME: &'static str = "Shelves";
    type To = Directory;
}
impl Shelves {
    pub fn reference() -> ApplicationRelationRef<Catalog, Self, Directory, Directory> {
        relation(CatalogRecords, Directory, Self)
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

impl Scalar<super::bounds::Coordinates> for CatalogRecordsBindings {
    type Binding = super::bounds::CoordinatesBinding;

    const WRITABLE: bool = false;
}
