use crate::archive_decode_authority::ARCHIVE_DECODE;
use std::marker::PhantomData;

use crate::application_query::{ApplicationQueryRootPath, ApplicationQueryRootPathMeaning};
use crate::application_schema::{
    ApplicationComponentSetRef, ApplicationOperationRef, ApplicationProjectedMemberDomainRef,
    OperationReads, Projected,
};

use super::{
    ApplicationOperationComponentReadMeaning, WorthQueryPortableOperationComponentReadParts,
};

/// The complete authored path union from an operation scope to visible set members.
pub struct ApplicationOperationComponentReadDefinition<Schema, Operation, Root, Set, Member> {
    operation: &'static str,
    set: &'static str,
    member: &'static str,
    root: String,
    paths: Vec<ApplicationQueryRootPathMeaning>,
    _marker: PhantomData<fn() -> (Schema, Operation, Root, Set, Member)>,
}

impl<Schema, Operation, Root, Set, Member>
    ApplicationOperationComponentReadDefinition<Schema, Operation, Root, Set, Member>
where
    Set: OperationReads<Operation>,
{
    pub fn new<Input>(
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        set: ApplicationComponentSetRef<Schema, Set, Member>,
        path: ApplicationQueryRootPath<Schema, Root, Member>,
    ) -> Self {
        Self::from_path(operation, set, path.into_meaning())
    }

    /// Grants visibility to projected members through their stored carriers.
    pub fn projected<Input, Carrier>(
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        set: ApplicationComponentSetRef<Schema, Set, Member, Projected<Member>>,
        _domain: ApplicationProjectedMemberDomainRef<Schema, Member, Carrier>,
        path: ApplicationQueryRootPath<Schema, Root, Carrier>,
    ) -> Self {
        Self::from_path(operation, set, path.into_meaning())
    }

    fn from_path<Input, Space>(
        operation: ApplicationOperationRef<Schema, Operation, Input>,
        set: ApplicationComponentSetRef<Schema, Set, Member, Space>,
        path: ApplicationQueryRootPathMeaning,
    ) -> Self {
        Self {
            operation: operation.name(),
            set: set.name(),
            member: set.member(),
            root: path.start_entity().to_owned(),
            paths: vec![path],
            _marker: PhantomData,
        }
    }
}

impl<Schema, Operation, Root, Set, Member>
    ApplicationOperationComponentReadDefinition<Schema, Operation, Root, Set, Member>
{
    pub fn also_path(mut self, path: ApplicationQueryRootPath<Schema, Root, Member>) -> Self {
        self.paths.push(path.into_meaning());
        self
    }

    pub(crate) fn into_meaning(mut self) -> ApplicationOperationComponentReadMeaning {
        self.paths.sort();
        self.paths.dedup();
        ApplicationOperationComponentReadMeaning::from_untrusted_parts(
            ARCHIVE_DECODE,
            WorthQueryPortableOperationComponentReadParts {
                operation: self.operation.to_owned(),
                set: self.set.to_owned(),
                root: self.root,
                member: self.member.to_owned(),
                paths: self.paths,
            },
        )
    }
}
