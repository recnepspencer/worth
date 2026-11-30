//! Features that depend on one another, and the operation refreshing one.
use crate::application_operation::ApplicationMutationIntent;
use crate::application_schema::{
    fragment::{Entity, RecordSelection, Relation},
    ApplicationOperationMarkerIdentity, ApplicationRelationRef, ApplicationSchema, OperationReads,
};

/// The value naming one feature of `F`.
pub type FeatureKeyValue<Schema, F> =
    <<F as FeatureDependsOn<Schema>>::Key as RecordSelection>::Value;

/// A family of features joined by one authoritative relation.
///
/// Every link runs from a consumer to the source it depends on. The relation
/// must be declared `acyclic`, so the commit that would link a cycle is
/// refused and no cycle ever reaches a refresh. Declare a family with
/// `#[derive(WorthQueryFeatureDependsOn)]`.
///
/// A schema has one family per feature entity. Features of several kinds share
/// its refresh operation, whose handler tells them apart by what they store.
pub trait FeatureDependsOn<Schema: ApplicationSchema>: Send + Sync + Sized + 'static {
    const IDENTITY: &'static str;
    /// The entity each feature is.
    type Feature: Entity;
    /// Consumer to source.
    type DependsOn: Relation<To = Self::Feature> + OperationReads<Self::LinksRead>;
    /// The field naming a feature.
    type Key: RecordSelection<Entity = Self::Feature>;
    /// The read-only operation observing the links.
    type LinksRead: ApplicationOperationMarkerIdentity<Schema> + 'static;
    /// The operation bringing one feature up to date with its sources. It
    /// writes outputs, never links.
    type Refresh: ApplicationMutationIntent<Schema>;

    fn depends_on() -> ApplicationRelationRef<Schema, Self::DependsOn, Self::Feature, Self::Feature>;

    fn key() -> Self::Key;

    fn refresh(feature: FeatureKeyValue<Schema, Self>) -> Self::Refresh;
}
