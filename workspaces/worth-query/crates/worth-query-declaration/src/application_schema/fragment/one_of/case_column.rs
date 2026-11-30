//! The stored columns that let a query select any case of a one-of.
use super::super::super::{
    ApplicationFieldBindingLocus, ApplicationFieldBindingRecipe, ApplicationFieldPresence,
};
use super::super::{native_aspect_name, record_presence, Aspect, Record, RecordRefusal, Shape};

/// One stored column of one case, including the internal column that records
/// the presence of a case whose own columns are all optional.
#[doc(hidden)]
#[derive(Clone)]
pub struct CaseColumn {
    case: &'static str,
    presence: ApplicationFieldPresence,
    recipe: ApplicationFieldBindingRecipe,
}

impl CaseColumn {
    /// Appends `A`'s columns, or only when its stored aspect is `selected`.
    pub(super) fn append<Set: Record<A::Row>, A: Aspect>(
        entity: &str,
        selected: Option<&str>,
        output: &mut Vec<Self>,
    ) -> Result<(), RecordRefusal> {
        let aspect = native_aspect_name(entity, A::NAME);
        if selected.is_some_and(|selected| selected != aspect) {
            return Ok(());
        }
        let columns = <Set as Record<A::Row>>::record().columns("")?;
        let marked = columns
            .iter()
            .all(|column| column.presence == ApplicationFieldPresence::Optional);
        output.extend(columns.into_iter().map(|column| Self {
            case: A::NAME,
            presence: column.presence,
            recipe: (column.recipe)(ApplicationFieldBindingLocus::new(
                entity,
                &aspect,
                &column.path,
            )),
        }));
        if marked {
            let marker = record_presence::definition(entity, &aspect, A::NAME);
            output.push(Self {
                case: A::NAME,
                presence: marker.presence,
                recipe: marker.recipe,
            });
        }
        Ok(())
    }

    pub fn case(&self) -> &'static str {
        self.case
    }
    pub fn aspect(&self) -> &str {
        self.recipe.locus().aspect()
    }
    pub fn field(&self) -> &str {
        self.recipe.locus().field()
    }
    pub fn presence(&self) -> ApplicationFieldPresence {
        self.presence
    }
    pub fn recipe(&self) -> &ApplicationFieldBindingRecipe {
        &self.recipe
    }
    /// A presence column of the case or of an optional record inside it.
    pub(crate) fn is_presence(&self) -> bool {
        record_presence::is_marker(self.field())
    }
    /// The case's own presence column, which no row field decodes.
    pub fn is_case_marker(&self) -> bool {
        self.field() == record_presence::COLUMN
    }
}
