//! The abilities a program names for its branches.

use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, ApplicationBindingContext, ApplicationSchema,
};
use worth_query_execution::facade::application_home_integration::WorthQueryReachKey;
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase, branch_merge::WorthQueryDisclosureScope,
    eligibility::WorthQueryEligibilityQuestion,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequest;

use super::reach::Reach;
use super::BranchDenial;
use crate::application_home::environment_fork::authorization::{ask, Ask};

/// An ability over a Home's branches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchAbility {
    ReadBranches,
    CreateBranch,
    DeleteBranch,
    StageBlob,
    TagFrontier,
    /// Fast-forward the serving branch, or merge, pick or revert into any.
    Merge,
    AdministerBranchProtection,
}

/// The installed abilities that govern one program's branches.
pub struct BranchAuthorization<Schema> {
    read: Ask<Schema>,
    create: Option<Ask<Schema>>,
    delete: Option<Ask<Schema>>,
    stage_blob: Option<Ask<Schema>>,
    tag: Option<Ask<Schema>>,
    merge: Option<Ask<Schema>>,
    administer: Option<Ask<Schema>>,
    disclosing: Vec<(WorthQueryDisclosureScope<Schema>, Ask<Schema>)>,
    reaching: Vec<Reach<Schema>>,
}

macro_rules! names_ability {
    ($(#[$doc:meta])* $method:ident, $field:ident) => {
        $(#[$doc])*
        pub fn $method<Context, Ability, Field>(
            mut self,
            question: WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
        ) -> Self
        where
            Context: ApplicationBindingContext<Schema> + 'static,
            Ability: 'static,
            Field: RecordSelection + Send + Sync + 'static,
            Field::Value: Clone + Send + Sync,
        {
            self.$field = Some(ask(question));
            self
        }
    };
}

impl<Schema: ApplicationSchema> BranchAuthorization<Schema> {
    /// Listing, resolving and comparing references needs the question's ability. It
    /// shows the whole product, as any two commits of it differ.
    pub fn reading<Context, Ability, Field>(
        question: WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Self
    where
        Context: ApplicationBindingContext<Schema> + 'static,
        Ability: 'static,
        Field: RecordSelection + Send + Sync + 'static,
        Field::Value: Clone + Send + Sync,
    {
        Self {
            read: ask(question),
            create: None,
            delete: None,
            stage_blob: None,
            tag: None,
            merge: None,
            administer: None,
            disclosing: Vec::new(),
            reaching: Vec::new(),
        }
    }

    names_ability!(
        /// Creating a branch needs this ability.
        creating,
        create
    );
    names_ability!(
        /// Deleting a branch needs this ability.
        deleting,
        delete
    );
    names_ability!(
        /// Staging a relational blob needs this ability.
        staging_blobs,
        stage_blob
    );
    names_ability!(
        /// Tagging a frontier needs this ability.
        tagging,
        tag
    );
    names_ability!(
        /// Fast-forwarding the serving branch, merging, picking and reverting need
        /// this ability, beside the one to read branches.
        merging,
        merge
    );
    names_ability!(
        /// Changing a branch's protection needs this ability.
        administering,
        administer
    );

    /// Showing what `scope` names of a diff or preview needs the question's
    /// ability. A principal may be shown every scope whose ability it holds, and
    /// one that may read branches is shown the whole product.
    pub fn disclosing<Context, Ability, Field>(
        mut self,
        scope: WorthQueryDisclosureScope<Schema>,
        question: WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Self
    where
        Context: ApplicationBindingContext<Schema> + 'static,
        Ability: 'static,
        Field: RecordSelection + Send + Sync + 'static,
        Field::Value: Clone + Send + Sync,
    {
        self.disclosing.push((scope, ask(question)));
        self
    }

    /// A principal reaches a record of `key`'s kind where it holds the ability
    /// `question` asks about it, by its value of the unique column `key`.
    ///
    /// Within its reach, a principal that may not read branches is shown, of a
    /// scoped diff or preview, only the records of a covered kind it reaches and
    /// the relations between them: the rest is as if it did not exist. Records of
    /// a kind no reach covers are shown as the declared scope grants them.
    ///
    /// A principal that may read branches but not merge lands a merge, an
    /// approval or a promotion where it reaches every record the source touched.
    /// For that, a record of a kind no reach covers, or a relation joining one,
    /// is reached by nobody. Reading branches is still required, and picks,
    /// reverts, reapplying an undone merge and every change of a merge session
    /// still need the merge ability. Reach is asked of the serving branch, as
    /// every ability is.
    pub fn reaching<Key, Context, Ability, Field>(
        mut self,
        key: Key,
        question: impl Fn(Key::Value) -> WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        Key: RecordSelection,
        Context: ApplicationBindingContext<Schema> + 'static,
        Ability: 'static,
        Field: RecordSelection + Send + Sync + 'static,
        Field::Value: Clone + Send + Sync,
    {
        self.reaching
            .push(Reach::asking(WorthQueryReachKey::of(key), key, question));
        self
    }

    /// Every reach the program declares, in declaration order.
    pub(super) fn reaches(&self) -> &[Reach<Schema>] {
        &self.reaching
    }

    /// The scopes whose ability the request's principal holds at its branch.
    pub(super) fn scopes(
        &self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<Vec<&WorthQueryDisclosureScope<Schema>>, BranchDenial> {
        let mut granted = Vec::new();
        for (scope, asked) in &self.disclosing {
            if asked(request, phase)
                .map_err(BranchDenial::from)?
                .is_eligible()
            {
                granted.push(scope);
            }
        }
        Ok(granted)
    }

    /// Refuse unless the request's principal holds `ability` at its branch.
    pub(in crate::application_home) fn require(
        &self,
        ability: BranchAbility,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<(), BranchDenial> {
        let asked = match ability {
            BranchAbility::ReadBranches => Some(&self.read),
            BranchAbility::CreateBranch => self.create.as_ref(),
            BranchAbility::DeleteBranch => self.delete.as_ref(),
            BranchAbility::StageBlob => self.stage_blob.as_ref(),
            BranchAbility::TagFrontier => self.tag.as_ref(),
            BranchAbility::Merge => self.merge.as_ref(),
            BranchAbility::AdministerBranchProtection => self.administer.as_ref(),
        }
        .ok_or(BranchDenial::AbilityNotDeclared(ability))?;
        match asked(request, phase) {
            Ok(verdict) if verdict.is_eligible() => Ok(()),
            Ok(_) => Err(BranchDenial::AbilityDenied(ability)),
            Err(cause) => Err(BranchDenial::from(cause)),
        }
    }
}
