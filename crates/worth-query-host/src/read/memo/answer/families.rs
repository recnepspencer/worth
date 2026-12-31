use super::*;

impl crate::home::Core {
    /// A packed part has exactly one entity field (the owner) and one
    /// blob field (the payload). The derive permits only scalar metadata.
    pub(crate) fn install_families(self: &Arc<Self>) -> Result<(), Error> {
        let mut parts = std::collections::BTreeMap::new();
        for part in self.program.parts().entities {
            let Some(owner) = part.part_of() else {
                continue;
            };
            let layout = self.lowered.layout(part.table())?;
            let via = layout
                .fields
                .iter()
                .position(|f| f.shape().target() == Some(owner))
                .ok_or_else(corrupt)?;
            let payload = layout
                .fields
                .iter()
                .position(|f| f.shape().kind() == worth_value::ValueKind::Blob)
                .ok_or_else(corrupt)?;
            parts.insert(
                part.table(),
                (layout.aspect_of(via)?, layout.aspect_of(payload)?),
            );
        }
        if parts.is_empty() {
            return Ok(());
        }
        let home = Arc::downgrade(self);
        self.rel
            .install_families(worth_relational::FamilyCustody::new(
                parts,
                move |view, row, work| {
                    let core = home.upgrade().ok_or(worth_relational::Error::HomeClosed)?;
                    let reader = view.audience().into();
                    let fenced = crate::home::Fenced {
                        posture: view.posture()?.into(),
                        view,
                    };
                    let pin = super::super::Pinned::in_attempt(core, fenced, reader);
                    let found = inspect(&pin, pin.origin(), row, work).map_err(|error| {
                        if let Error::Relational(e) = error {
                            return *e;
                        }
                        if let Error::Store(e) = error {
                            return worth_relational::Error::Store(*e);
                        }
                        if let Error::Exec(e) = error {
                            return e.into();
                        }
                        work.first_stop()
                            .map_or(worth_relational::Error::ReleaseUnavailable, Into::into)
                    })?;
                    Ok(found.map(|answer| worth_relational::FamilyOwner {
                        standing: answer.verdict,
                        supplied: answer.asking.value.is_some(),
                        directory_empty: answer.asking.family.as_bytes().is_empty(),
                    }))
                },
            ))?;
        Ok(())
    }
}
