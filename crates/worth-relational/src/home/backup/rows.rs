use super::*;
pub(super) fn key_scope(key: &RowKey, scope: Scope) -> Result<(), Error> {
    if key.scope() != scope || ClusterSpec::of(key)?.tier.scope() != scope {
        return Err(Error::Corrupt("checkpoint row scope"));
    }
    Ok(())
}

fn system_cell(root: &DbRoot, key: &RowKey, fields: &Cell) -> Result<(), Error> {
    use crate::rows;
    let cluster = SystemCluster::of(key.cluster()).ok_or(Error::Corrupt("system cluster"))?;
    match cluster {
        SystemCluster::Directory => rows::DirectoryRow::decode(fields).map(|_| ()),
        SystemCluster::RelationOut | SystemCluster::RelationIn => match fields.as_ref() {
            [] | [Value::Entity(_)] => Ok(()),
            _ => Err(Error::Corrupt("relation half-edge")),
        },
        SystemCluster::Unique => rows::UniqueClaimRow::decode(fields)
            .map(|_| ())
            .ok_or(Error::Corrupt("unique claim")),
        SystemCluster::Names => crate::naming::Record::decode(fields).map(|_| ()),
        SystemCluster::NameHolders | SystemCluster::EdgeNames => {
            rows::NameHolderRow::decode(fields).map(|_| ())
        }
        SystemCluster::Schedules => {
            crate::time::Definition::decode(key.entity(), fields).map(|_| ())
        }
        SystemCluster::Frontiers => crate::time::Frontier::decode(fields).map(|_| ()),
        SystemCluster::Principals => rows::PrincipalRow::decode(fields).map(|_| ()),
        SystemCluster::HomeGrants => {
            let grant = rows::GrantRow::decode(fields)?;
            crate::constraints::rights_of(grant.builtin, grant.custom).map(drop)
        }
        SystemCluster::Approvals => rows::ApprovalRow::decode(fields).map(|_| ()),
        SystemCluster::BranchProtections => rows::BranchSharingRow::decode(fields).map(|_| ()),
        SystemCluster::Leases => rows::LeaseState::decode(key.entity(), fields).map(|_| ()),
        SystemCluster::Memberships | SystemCluster::SpentNonces | SystemCluster::LeaseExpiries => {
            if !fields.is_empty() {
                return Err(Error::Corrupt("nonempty marker row"));
            }
            Ok(())
        }
        SystemCluster::Effects if *key == crate::effects::effect_key(key.entity().slot()) => {
            let record = crate::effects::record::EffectRecord::decode(fields)?;
            if *key != crate::effects::effect_key(record.id()) {
                return Err(Error::Corrupt("effect ledger key"));
            }
            crate::BreakGlassAudit::of(&record)?;
            if record.dispatchable {
                crate::EffectRetry::load(&root.home_rows, record.policy_revision())?;
            }
            for projection in rows::EffectRow::decode(fields)?
                .projections()
                .into_iter()
                .flatten()
            {
                if root.home_rows.get(&projection)?.is_none() {
                    return Err(Error::Corrupt("missing effect projection"));
                }
            }
            Ok(())
        }
        SystemCluster::EffectPosture => {
            let posture = rows::EffectPosture::decode(fields)?;
            if *key != rows::posture_key() || posture.cell() != *fields {
                return Err(Error::Corrupt("effect posture"));
            }
            Ok(())
        }
        SystemCluster::EffectPolicy => {
            let slot = key.entity().slot();
            if *key != rows::policy_key(slot) {
                return Err(Error::Corrupt("effect policy key"));
            }
            let revision = if slot == 0 {
                let [Value::UInt(revision)] = fields.as_ref() else {
                    return Err(Error::Corrupt("effect policy revision"));
                };
                *revision
            } else {
                slot
            };
            crate::EffectRetry::load(&root.home_rows, revision).map(|_| ())
        }
        SystemCluster::EffectTurn => {
            if *key != rows::turn_key() {
                return Err(Error::Corrupt("effect turn key"));
            }
            crate::home::due::decode_turn(fields).map(|_| ())
        }
        SystemCluster::EffectOperation => crate::home::operation::check_owner(root, *key),
        SystemCluster::Effects
        | SystemCluster::EffectDead
        | SystemCluster::EffectDue
        | SystemCluster::EffectFlight
        | SystemCluster::EffectWait => {
            let id = if cluster == SystemCluster::EffectDead {
                key.entity().slot()
            } else {
                key.item().slot()
            };
            let ledger = root
                .home_rows
                .get(&crate::effects::effect_key(id))?
                .ok_or(Error::Corrupt("orphan effect projection"))?;
            if !fields.is_empty()
                || !rows::EffectRow::decode(ledger.cell())?
                    .projections()
                    .contains(&Some(*key))
            {
                return Err(Error::Corrupt("effect projection"));
            }
            Ok(())
        }
        SystemCluster::KeyedRuns => match key.aspect().get() {
            0 => rows::KeyedReceiptRow::decode(fields).map(|_| ()),
            1 => rows::RetentionRow::decode(fields).map(|_| ()),
            _ => Err(Error::Corrupt("keyed run aspect")),
        },
        SystemCluster::Records => match key.aspect().get() {
            0 => Ok(()),
            1 => rows::ReferenceMarkerRow::decode(fields).map(|_| ()),
            2 => rows::MergeReviewRow::decode(fields).map(|_| ()),
            _ => Err(Error::Corrupt("record aspect")),
        },
        SystemCluster::Memo | SystemCluster::Tags | SystemCluster::BlobCustody => Ok(()),
    }
}

pub(super) fn cell(
    root: &DbRoot,
    schema: &Schema,
    key: &RowKey,
    fields: &Cell,
    retained: Retained<'_>,
) -> Result<(), Error> {
    if !key.bundled() {
        system_cell(root, key, fields)?;
    } else if key.aspect() != PRESENCE {
        check_shape(schema, key.entity(), key.aspect(), fields)?;
    } else if !fields.is_empty() {
        return Err(Error::Corrupt("nonempty presence row"));
    }
    if let Some(blobs) = retained {
        for field in fields.iter() {
            if let Value::Blob(blob) = field
                && blobs.get(&BlobId::from_bytes(blob.chunk_root())) != Some(&blob.length())
            {
                return Err(Error::Corrupt("missing snapshot blob"));
            }
        }
    }
    Ok(())
}

pub(super) fn rows(
    root: &DbRoot,
    space: &RowSpace,
    scope: Scope,
    schema: &Schema,
    retained: Retained<'_>,
) -> Result<(), Error> {
    let mut result = Ok(());
    space.tree().visit(
        ..,
        |_| true,
        |key, row| {
            if result.is_err() {
                return;
            }
            result = key_scope(key, scope).and_then(|()| match row {
                RowVersion::Cell { cell: fields, .. } if !key.bundled() => {
                    cell(root, schema, key, fields, retained)
                }
                RowVersion::Bundle(bundle) if key.bundled() && *key == key.physical() => {
                    for (aspect, atom) in bundle.atoms() {
                        cell(
                            root,
                            schema,
                            &crate::rows::aspect_of(key, aspect),
                            atom.cell(),
                            retained,
                        )?;
                    }
                    Ok(())
                }
                RowVersion::Cell { .. } | RowVersion::Bundle(_) => {
                    Err(Error::Corrupt("checkpoint row representation"))
                }
            });
        },
    )?;
    result
}
