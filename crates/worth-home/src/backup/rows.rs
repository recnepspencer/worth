use super::*;
pub(super) fn key_scope(key: &RowKey, scope: Scope) -> Result<(), Error> {
    if key.scope() != scope || ClusterSpec::of(key)?.tier.scope() != scope {
        return Err(Error::Corrupt("checkpoint row scope"));
    }
    Ok(())
}

fn system_cell(root: &DbRoot, key: &RowKey, fields: &StoredCell) -> Result<(), Error> {
    let cluster = SystemCluster::of(key.cluster()).ok_or(Error::Corrupt("system cluster"))?;
    match cluster {
        SystemCluster::Directory => worth_relational::DirectoryRow::decode(fields).map(|_| ()),
        SystemCluster::RelationOut | SystemCluster::RelationIn => match fields.fields()? {
            [] | [Value::Entity(_)] => Ok(()),
            _ => Err(Error::Corrupt("relation half-edge")),
        },
        SystemCluster::Groups => match fields.fields()? {
            []
            | [Value::Entity(_), Value::Bytes(_) | Value::Entity(_)]
            | [Value::Entity(_), Value::UInt(1..), Value::Bytes(_)] => Ok(()),
            // A weak endpoint keeps its ID even when absent. Only false denotes world.
            [Value::Entity(_) | Value::Bool(false), Value::Entity(_) | Value::Bool(false), Value::Bool(_)] => {
                Ok(())
            }
            _ => Err(Error::Corrupt("group occupancy posting")),
        },
        SystemCluster::RankValidity => match fields.fields()? {
            [Value::Bytes(digest)] if digest.as_bytes().len() == 32 => Ok(()),
            _ => Err(Error::Corrupt("topological rank fingerprint")),
        },
        SystemCluster::Emissions => worth_relational::validate_emission(key, fields),
        SystemCluster::Witnesses => worth_relational::validate_witness(key, fields),
        SystemCluster::Unique => worth_relational::UniqueClaimRow::decode(fields)
            .map(|_| ())
            .ok_or(Error::Corrupt("unique claim")),
        SystemCluster::Names => worth_relational::Record::decode(fields).map(|_| ()),
        SystemCluster::NameScopes => worth_relational::validate_name_scope(key, fields),
        SystemCluster::NameHolders | SystemCluster::EdgeNames => {
            worth_relational::NameHolderRow::decode(fields).map(|_| ())
        }
        SystemCluster::Schedules => {
            worth_relational::Definition::decode(key.entity(), fields).map(|_| ())
        }
        SystemCluster::Frontiers => {
            crate::occurrence::Frontier::decode(fields.fields()?).map(|_| ())
        }
        SystemCluster::Principals => worth_relational::PrincipalRow::decode(fields).map(|_| ()),
        SystemCluster::HomeGrants => worth_relational::GrantRow::decode(fields).map(drop),
        SystemCluster::Approvals => worth_relational::ApprovalRow::decode(fields).map(|_| ()),
        SystemCluster::BranchProtections => {
            worth_relational::BranchSharingRow::decode(fields).map(|_| ())
        }
        SystemCluster::Leases => {
            worth_relational::LeaseState::decode(key.entity(), fields).map(|_| ())
        }
        SystemCluster::ApprovalGroups => worth_relational::decode_approval_groups(fields).map(drop),
        SystemCluster::AuthorLinks
        | SystemCluster::Memberships
        | SystemCluster::DisclosureScopes
        | SystemCluster::SpentNonces
        | SystemCluster::LeaseExpiries
        | SystemCluster::IsolatedRefs
        | SystemCluster::Noncanonical => {
            if !fields.is_empty() {
                return Err(Error::Corrupt("nonempty marker row"));
            }
            Ok(())
        }
        SystemCluster::Effects if *key == worth_relational::effect_key(key.entity().slot()) => {
            let record = worth_relational::decode_effect(fields)?;
            if *key != worth_relational::effect_key(record.id()) {
                return Err(Error::Corrupt("effect ledger key"));
            }
            crate::AuditEffect::of(record.intent())?;
            if record.dispatch_enabled() {
                worth_relational::EffectRetry::load(&root.home_rows, record.policy_revision())?;
            }
            for projection in worth_relational::EffectRow::decode(fields)?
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
        SystemCluster::EffectPosture => worth_relational::HomePosture::validate(key, Some(fields)),
        SystemCluster::EffectPolicy => {
            let slot = key.entity().slot();
            if *key != worth_relational::policy_key(slot) {
                return Err(Error::Corrupt("effect policy key"));
            }
            let revision = if slot == 0 {
                let [Value::UInt(revision)] = fields.fields()? else {
                    return Err(Error::Corrupt("effect policy revision"));
                };
                *revision
            } else {
                slot
            };
            worth_relational::EffectRetry::load(&root.home_rows, revision).map(|_| ())
        }
        SystemCluster::EffectTurn => {
            if *key != worth_relational::turn_key() {
                return Err(Error::Corrupt("effect turn key"));
            }
            crate::due::decode_turn(fields.fields()?).map(|_| ())
        }
        SystemCluster::EffectOperation => crate::operation::check_owner(root, *key),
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
                .get(&worth_relational::effect_key(id))?
                .ok_or(Error::Corrupt("orphan effect projection"))?;
            if fields.is_empty() && crate::ledger::cold(root, id)? {
                return Ok(());
            }
            if !fields.is_empty()
                || !worth_relational::EffectRow::decode(ledger.cell())?
                    .projections()
                    .contains(&Some(*key))
            {
                return Err(Error::Corrupt("effect projection"));
            }
            Ok(())
        }
        SystemCluster::KeyedRuns => worth_relational::validate_keyed_row(key, fields),
        SystemCluster::Records => {
            if key.entity().table() == worth_relational::KEYED_RECORD_TABLE {
                worth_relational::cell_expiry(fields).map(|_| ())
            } else {
                match key.aspect().get() {
                    0 => Ok(()),
                    1 => worth_relational::ReferenceMarkerRow::decode(fields).map(|_| ()),
                    2 => worth_relational::MergeReviewRow::decode(fields).map(|_| ()),
                    _ => Err(Error::Corrupt("record aspect")),
                }
            }
        }
        SystemCluster::RecordExpiries => worth_relational::decode_expiry_target(fields).map(|_| ()),
        SystemCluster::MemoPostings
        | SystemCluster::Memo
        | SystemCluster::Tags
        | SystemCluster::Births
        | SystemCluster::BlobCustody => Ok(()),
    }
}

pub(super) fn cell(
    root: &DbRoot,
    schema: &Schema,
    key: &RowKey,
    fields: &StoredCell,
    retained: Retained<'_>,
) -> Result<(), Error> {
    if !key.bundled() {
        // A row of relational's own decodes from fields in memory. Pages
        // that read no blobs leave a spilled one cold: its reference is
        // checked below, its layout when its blob can be read.
        let warm = fields.warm(root.home_rows.pages())?;
        if warm.fields().is_ok() || SystemCluster::of(key.cluster()).is_none() {
            system_cell(root, key, &warm)?;
        }
    } else if key.aspect() != PRESENCE {
        check_shape(schema, key.entity(), key.aspect(), fields)?;
    } else if !fields.is_empty() {
        return Err(Error::Corrupt("nonempty presence row"));
    }
    if let Some(blobs) = retained {
        for blob in fields.held_blobs() {
            if blobs.get(&BlobId::from_bytes(blob.chunk_root())) != Some(&blob.length()) {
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
                            &worth_relational::aspect_of(key, aspect),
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
