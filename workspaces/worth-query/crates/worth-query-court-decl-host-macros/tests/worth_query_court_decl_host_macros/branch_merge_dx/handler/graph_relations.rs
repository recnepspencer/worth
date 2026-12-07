//! Stock actions used to author dependency and ownership histories.
use super::*;

pub(super) enum GraphDecision {
    Link {
        endpoint: Target<StockSchema, Item>,
        dependency: Option<WorthQueryInvariantRelation<StockSchema, DependsOn, Item, Item>>,
    },
    CreateComponent,
    RetitleComponent(Target<StockSchema, Component>),
    DiscardComponent(Target<StockSchema, Component>),
}

impl GraphDecision {
    pub(super) fn read(
        edit: &Edit,
        item: &worth_query_host::facade::primary_graph::WorthQueryInvariantEntityIdentity<
            StockSchema,
            Item,
        >,
        reader: &mut Reader<'_, '_, '_>,
    ) -> Result<Option<Self>, HandlerExecutionDenial> {
        let sku = match edit {
            Edit::DependOn(sku, _)
            | Edit::ChangeDependency(sku, _)
            | Edit::RemoveDependency(sku) => sku,
            Edit::AddComponent(_) => return Ok(Some(Self::CreateComponent)),
            Edit::RetitleComponent(key, _) | Edit::DiscardComponent(key) => {
                let component =
                    reader.resolve_entity(ComponentRow::COL.component_key, key.clone())?;
                reader.entity(&component, Component::reference())?;
                reader.field(&component, ComponentRow::COL.title)?;
                let component = reader.mutation_target(&component)?;
                return Ok(Some(match edit {
                    Edit::DiscardComponent(_) => Self::DiscardComponent(component),
                    _ => Self::RetitleComponent(component),
                }));
            }
            _ => return Ok(None),
        };
        let endpoint = reader.resolve_entity(ItemRow::COL.sku, sku.clone())?;
        let dependency = match edit {
            Edit::ChangeDependency(..) | Edit::RemoveDependency(..) => {
                let relation = reader
                    .relations_from(DependsOn::reference(), item)
                    .map_err(HandlerExecutionDenial::new)?
                    .into_iter()
                    .find(|edge| edge.to() == &endpoint)
                    .expect("the dependency was authored");
                reader.relation_field(&relation, dependency_weight())?;
                Some(relation)
            }
            _ => None,
        };
        Ok(Some(Self::Link {
            endpoint: reader.mutation_target(&endpoint)?,
            dependency,
        }))
    }

    pub(super) fn write(
        &self,
        input: &EditStock,
        writer: &mut Writer<'_>,
        item: &worth_query_host::facade::primary_graph::WorthQueryApplicationEffectEntity<
            StockSchema,
            Item,
        >,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let key = || format!("{}-{}", input.sku, input.by);
        let (endpoint, dependency) = match (self, &input.edit) {
            (Self::CreateComponent, Edit::AddComponent(component_key)) => {
                let component = writer.create_entity_in_context(
                    item,
                    Component::reference(),
                    WorthQueryApplicationEntityKey::new(component_key.clone()).unwrap(),
                )?;
                writer.initialize_field(
                    &component,
                    ComponentRow::COL.component_key,
                    component_key.clone(),
                )?;
                writer.initialize_field(
                    &component,
                    ComponentRow::COL.title,
                    component_key.clone(),
                )?;
                return writer.link(OwnedBy::reference(), key(), &component, item);
            }
            (Self::RetitleComponent(component), Edit::RetitleComponent(_, title)) => {
                let component = writer.projected_entity(component)?;
                return writer.write_field(&component, ComponentRow::COL.title, title.clone());
            }
            (Self::DiscardComponent(component), Edit::DiscardComponent(_)) => {
                let component = writer.projected_entity(component)?;
                return writer.delete_entity(Component::reference(), &component);
            }
            (
                Self::Link {
                    endpoint,
                    dependency,
                },
                _,
            ) => (writer.projected_entity(endpoint)?, dependency),
            _ => unreachable!("the graph decision came from this edit"),
        };
        let weight = |value| ApplicationEncodedScalarValue::try_new(value).unwrap();
        match &input.edit {
            Edit::DependOn(_, value) => {
                let edge = writer.link_for_initialization(
                    DependsOn::reference(),
                    key(),
                    item,
                    &endpoint,
                )?;
                writer.initialize_relation_field(&edge, dependency_weight(), weight(*value))
            }
            Edit::ChangeDependency(_, value) => writer.write_relation_field(
                dependency.as_ref().unwrap(),
                dependency_weight(),
                weight(*value),
            ),
            Edit::RemoveDependency(_) => writer.unlink(DependsOn::reference(), item, &endpoint),
            _ => unreachable!("only graph edits have a graph decision"),
        }
    }
}
