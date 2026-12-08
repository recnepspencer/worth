//! Binding an immutable name to one exact Home frontier.

use crate::application_home::HomeForkRetention;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_home_integration::{create_named_branch, home_product_branch, home_world_ports},
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    product::WorthQueryProductBranch,
};
use worth_runtime_world::facade::{
    FrontierTag, PinId, PinScope, RuntimeWorldReferenceDenial, TagName,
};

use super::audit_trail::{BranchAuditOperation, BranchLabel};
use super::decision::{operate, BranchOperation};
use super::{BranchAbility, BranchDenial, ProductRevision};
use crate::application_home::environment_fork::SessionBranches;
use crate::program::InstallableProgram;

/// The scope every tag's frontier pin is recorded under: "tagrefs" in ASCII.
const TAG_PIN_SCOPE: PinScope = PinScope::new(0x7461_6772_6566_73);

/// A tag, and what it binds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrontierTagging {
    name: TagName,
    tag: FrontierTag,
}

impl FrontierTagging {
    pub const fn name(&self) -> &TagName {
        &self.name
    }

    pub const fn tag(&self) -> &FrontierTag {
        &self.tag
    }

    /// The tagged branch's revision.
    pub const fn revision(&self) -> ProductRevision {
        ProductRevision(self.tag.product_revision())
    }
}

impl<P: InstallableProgram> SessionBranches<'_, '_, P> {
    /// Bind `name` to the Home's frontier and the session's branch as it is
    /// now. The tag keeps both for good, and tagging the name again refuses.
    pub fn tag_frontier(&self, name: &TagName) -> Result<FrontierTagging, BranchDenial> {
        operate(self.session, |operation| {
            operation.audited(
                BranchAuditOperation::TagFrontier,
                BranchLabel::Named(name.as_str()),
                || {
                    operation.require(BranchAbility::TagFrontier)?;
                    let environments = self.session.home.environments();
                    // A tag half made by one caller looks interrupted to another.
                    let _turn = environments.lifecycle();
                    let retention = environments.catalog().retention()?;
                    operation.settle_interrupted(name, &retention)?;
                    let branch = self.session.branch();
                    let tagged = operation.observe(branch)?;
                    // Pinned before the reference exists: the branch still has this head
                    // when the reference is cut from it, so it had it at the frontier.
                    let pin = retention.pin(TAG_PIN_SCOPE, None)?;
                    let tag = settle_tag_pin(
                        operation.seal(name, branch, &tagged, pin, &retention),
                        || {
                            let _ = retention.expire(pin);
                        },
                    )?;
                    Ok(FrontierTagging {
                        name: name.clone(),
                        tag,
                    })
                },
            )
        })
    }
}

/// Expire the pin only when the tag record was definitely refused. Reopening
/// needs the pin if an unresolved record made it to disk.
fn settle_tag_pin(
    sealed: Result<FrontierTag, BranchDenial>,
    expire: impl FnOnce(),
) -> Result<FrontierTag, BranchDenial> {
    match &sealed {
        Ok(_)
        | Err(BranchDenial::Reference(
            RuntimeWorldReferenceDenial::PendingRequest(_)
            | RuntimeWorldReferenceDenial::ReopenRequired,
        )) => {}
        Err(_) => expire(),
    }
    sealed
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    fn seal(
        &self,
        name: &TagName,
        branch: WorthQueryProductBranch,
        tagged: &worth_runtime_world::facade::ProductBranchObservation,
        pin: PinId,
        retention: &HomeForkRetention,
    ) -> Result<FrontierTag, BranchDenial> {
        let manifest = retention.frontier(pin)?;
        let reference = home_product_branch(create_named_branch(
            self.graph,
            self.phase,
            self.execution,
            branch,
            name.reference().as_str(),
        )?);
        let sealed = self.observe(reference)?;
        let tag = self
            .branch_port()
            .tag_reference(self.execution, &sealed, tagged, pin, &manifest)
            .map_err(BranchDenial::from);
        // A held observation would keep the history the close releases.
        drop(sealed);
        if matches!(tag, Err(BranchDenial::Moved)) {
            self.close_unwanted(reference)?;
        }
        tag
    }

    /// Refuse a tag that exists. Otherwise release what an earlier tagging left
    /// before it was recorded: its reference, and pins no tag names.
    fn settle_interrupted(
        &self,
        name: &TagName,
        retention: &HomeForkRetention,
    ) -> Result<(), BranchDenial> {
        let mut bound = Vec::new();
        for installed in self.installed_branches()? {
            let Some(existing) = TagName::of_reference(installed.branch_identity().name()) else {
                continue;
            };
            let occurrence = installed.lifecycle_incarnation();
            match self.branch_port().frontier_tag(occurrence)? {
                Some(_) if existing == *name => return Err(BranchDenial::TagAlreadyExists),
                Some(tag) => bound.push(tag.pin()),
                None => self.close_unwanted(home_product_branch(occurrence))?,
            }
        }
        for pin in retention.pins_in_scope(TAG_PIN_SCOPE)? {
            if !bound.contains(&pin) {
                retention.expire(pin)?;
            }
        }
        Ok(())
    }
}

/// The reference that carries a tag.
pub(crate) fn tagged_branch<S: ApplicationSchema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: &ExecutionRequest<'_, '_>,
    name: &TagName,
) -> Result<WorthQueryProductBranch, BranchDenial> {
    let ports = home_world_ports(graph);
    let installed = ports
        .observation_port()
        .installed_product_branches(execution)
        .map_err(BranchDenial::Inventory)?;
    let occurrence = installed
        .branches()
        .iter()
        .find(|branch| branch.branch_identity().name() == name.reference())
        .ok_or(BranchDenial::NotFound)?
        .lifecycle_incarnation();
    ports
        .branch_port()
        .frontier_tag(occurrence)?
        .ok_or(BranchDenial::NotFound)?;
    Ok(home_product_branch(occurrence))
}

#[cfg(test)]
#[path = "../../../unit/tag_pin_custody.rs"]
mod tag_pin_custody;
