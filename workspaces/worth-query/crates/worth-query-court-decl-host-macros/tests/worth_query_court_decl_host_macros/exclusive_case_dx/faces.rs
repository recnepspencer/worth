//! The two faces a dimension's text is read from, and the group they form.
use worth_query_decl::facade::{
    application_schema::*, WorthQueryComponentSet, WorthQueryDerivedRelation, WorthQueryFiniteCase,
    WorthQueryProjectedDomain,
};

use super::schema::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryFiniteCase)]
pub enum Face {
    Near,
    Far,
}

#[derive(WorthQueryProjectedDomain)]
#[worth_query(schema = SketchSchema, id = "DimensionFaces", carrier = Dimension, case = Face)]
pub struct Faces;

type Recipe<From> = Result<
    ApplicationDerivedRelation<SketchSchema, From, Faces>,
    ApplicationDerivedRelationDefinitionDenial,
>;

fn face(name: &'static str) -> Recipe<Dimension> {
    let domain = <Faces as ApplicationProjectedDomain<SketchSchema>>::reference();
    let case = ApplicationProjectedMemberCaseRef::<_, _, Face>::new(domain, name);
    ApplicationDerivedRelation::carrier_case(domain, case)
}

/// A dimension's own faces.
#[derive(WorthQueryDerivedRelation)]
#[worth_query(
    schema = SketchSchema, id = "FacesOf", from = Dimension, to_projected = Faces,
    recipe = faces_of
)]
pub struct FacesOf;

fn faces_of() -> Recipe<Dimension> {
    Ok(face("Near")?.union(face("Far")?))
}

/// Each face with the other face of its dimension.
#[derive(WorthQueryDerivedRelation)]
#[worth_query(schema = SketchSchema, id = "Opposite", projected = Faces, recipe = opposite)]
pub struct Opposite;

fn opposite() -> Recipe<Faces> {
    let across = face("Near")?.reversed().then(face("Far")?);
    let back = face("Far")?.reversed().then(face("Near")?);
    Ok(across.union(back))
}

#[derive(WorthQueryComponentSet)]
#[worth_query(schema = SketchSchema, id = "FacePairs", projected = Faces, source = Opposite)]
pub struct FacePairs;
