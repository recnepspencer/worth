//! Installed recipes, shared by every session of this home. A question
//! names one by its stamp and never supplies the code that answers it.
mod call;
mod evidence;
pub use call::{ends_request, passing, Asks, Call};
pub use evidence::{head_decides, Evidence};

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::EntityId;
use worth_query_decl::lowering::NoRefusal;
use worth_query_decl::{lowering::ProducerDecl, ProgramDecl};
use worth_relational::RecipeStamp;
use worth_value::{RawBytes, Value};

use super::Pinned;
use crate::error::Demanded;
use crate::memo::stored::stamp;
use crate::Error;

/// One question, encoded once: the recipe that answers it and its operands.
pub type Question = (RecipeStamp, RawBytes);

/// Answers the encoded question on one confined snapshot.
pub type Run =
    dyn Fn(&Call<'_>, &Arc<Pinned>, &[u8]) -> Result<Value, Demanded<NoRefusal>> + Send + Sync;

#[derive(Clone)]
// v2-guard: plain-data
pub struct Recipe {
    pub decl: ProducerDecl,
    /// Whether it declares a refusal, which a callback could make of a
    /// refused read. Without one it can only answer around the read.
    pub typed: bool,
    /// The one row an encoded question is about.
    pub about: fn(&[u8]) -> Result<Option<EntityId>, Error>,
    pub run: Arc<Run>,
    /// Whether causal inspection can reach it from a published answer.
    pub traced: bool,
}

impl Recipe {
    /// The field that stands for this answer in causal inspection.
    pub fn output(&self, question: &[u8]) -> Result<Option<(EntityId, usize)>, Error> {
        let Some(field) = self.decl.published_field() else {
            return Ok(None);
        };
        let row = (self.about)(question)?.ok_or(Error::unsupported(
            self.decl.name(),
            "a published answer needs a question about one row",
        ))?;
        Ok(Some((row, field.index())))
    }
}

/// One implementation per recipe. Opening refuses a missing or second one.
#[derive(Clone, Default)]
pub struct Recipes {
    installed: BTreeMap<&'static str, Recipe>,
    twice: Option<&'static str>,
}

impl Recipes {
    pub fn install(&mut self, recipe: Recipe) {
        let name = recipe.decl.name();
        if self.installed.insert(name, recipe).is_some() {
            self.twice.get_or_insert(name);
        }
    }

    /// Installs what a declaration computes by itself. Every part that uses
    /// one registers the same computation.
    pub fn derived(&mut self, recipe: Recipe) {
        self.installed.entry(recipe.decl.name()).or_insert(recipe);
    }

    pub fn get(&self, stamped: &RecipeStamp) -> Result<&Recipe, Error> {
        self.installed
            .get(stamped.name)
            .filter(|recipe| stamp(recipe.decl) == *stamped)
            .ok_or(Error::undeclared(stamped.name))
    }

    /// Every question `program` declares has its one implementation here.
    pub fn admit(&mut self, program: &ProgramDecl) -> Result<(), Error> {
        if let Some(recipe) = self.twice {
            return Err(crate::error::error_from_inner(
                crate::error::ErrorInner::RecipeBinding {
                    recipe,
                    reason: crate::RecipeBinding::Duplicate,
                },
            ));
        }
        let asked = program.parts().producers.iter().filter(|p| p.is_asked());
        for decl in asked {
            let bound = self.installed.get(decl.name());
            if bound.is_none_or(|recipe| recipe.decl != *decl) {
                return Err(crate::error::error_from_inner(
                    crate::error::ErrorInner::RecipeBinding {
                        recipe: decl.name(),
                        reason: if bound.is_none() {
                            crate::RecipeBinding::Missing
                        } else {
                            crate::RecipeBinding::DeclarationMismatch
                        },
                    },
                ));
            }
        }
        self.trace();
        Ok(())
    }

    /// Marks what a published answer can lead causal inspection to.
    fn trace(&mut self) {
        let published = |recipe: &&Recipe| recipe.decl.published_field().is_some();
        let mut next: Vec<_> = (self.installed.values().filter(published))
            .map(|recipe| recipe.decl.name())
            .collect();
        while let Some(name) = next.pop() {
            if let Some(recipe) = self.installed.get_mut(name)
                && !std::mem::replace(&mut recipe.traced, true)
            {
                let inputs = recipe.decl.inputs();
                next.extend(inputs.asked);
                next.extend(inputs.folds);
            }
        }
    }
}
