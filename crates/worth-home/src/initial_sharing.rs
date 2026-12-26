//! The initial sharing policy belongs to the main branch at creation.
use crate::{Error, Home};
use worth_relational::admit;
use worth_value::Value;
impl Home {
    /// Publish the program default and its marker together. A private branch
    /// has no protection row, so that row cannot tell us whether to initialize.
    pub fn initialize_main(&self, protection: worth_authz::BranchProtection) -> Result<(), Error> {
        use crate::record_edit::Records;
        use worth_relational::{RefOp, RootDelta, SetSharingOp, Sharing, MAIN};
        const SPACE: &str = "worth.host.initial-sharing";
        let pass = admit::<SetSharingOp>(&self.shared.admission)?;
        let lanes = self.lanes(&[MAIN])?;
        self.publish(&pass, lanes, |root, limits| {
            let mut records = Records::new(root);
            let main = root.reference(MAIN)?;
            if !main.is_live()
                || records.get(SPACE, b"main")?.is_some()
                || main.movement_generation() != 0
                || main.sharing() != Sharing::Private
            {
                return Ok(None);
            }
            let sharing = Sharing::Shared(protection);
            let row = self.sharing_write(root, MAIN, sharing, None, limits)?;
            records.write(SPACE, b"main", Some(vec![Value::Bool(true)]))?;
            let delta = RootDelta::transaction(
                vec![RefOp::SetSharing {
                    branch: MAIN,
                    sharing,
                }],
                records.settled(vec![row])?,
            );
            Ok(Some((delta, None)))
        })
        .into_result()
        .map(drop)
    }
}
