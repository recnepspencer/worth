//! Both authored shrinks drive the same occurrence component.
use super::super::{
    producers::{child, leaf, parent},
    program::*,
    query::generator::*,
    *,
};

macro_rules! generated_children {
    ($connection:ident, $alias:ident, $supplier:ident, $target:ident, $from:ident, $out:ident, $to:ident, $in:ident, $name:literal, $select:ident) => {
        pub struct $connection;
        impl ApplicationConnectionIdentity for $connection {
            const IDENTITY: &'static str = $name;
        }
        impl ApplicationOccurrenceConnectionBinding<Schema, $from, $to> for $connection {}
        pub type $alias = ApplicationConnectionRef<Schema, $from, $out, $to, $in, $connection>;
        impl WorthQueryApplicationDependentOutputConnection<Schema> for $connection {
            type RootDemand = $supplier::Demand;
            type Demand = $target::Demand;
            type Discovery = children::ReadChildren;
            const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;

            fn discovery_from_root(
                root: &$supplier::Demand,
            ) -> Result<Self::Discovery, WorthQueryRequiredOutputConnectionDenial> {
                Ok(children::ReadChildren(root.0.clone()))
            }

            fn demands_from_discovery(
                children: &children::Children,
            ) -> Result<Vec<$target::Demand>, WorthQueryRequiredOutputConnectionDenial> {
                Ok($select(&children.0)
                    .map(|key| $target::Demand(key.clone()))
                    .collect())
            }
        }
        impl WorthQueryApplicationPrerequisiteOutputConnection<Schema> for $connection {
            type Prerequisites = ReadGenerator;
            type PrerequisiteRow = KeyBinding;
            type Selection = query::generator::Selection;

            fn prerequisite_rows() -> Self::Selection {
                generator()
            }

            fn prerequisites_from_target(
                target: &$target::Demand,
            ) -> Result<ReadGenerator, WorthQueryRequiredOutputConnectionDenial> {
                Ok(ReadGenerator(target.0.clone()))
            }

            fn parent_from_prerequisite(
                row: &GeneratorKey,
            ) -> Result<$supplier::Demand, WorthQueryRequiredOutputConnectionDenial> {
                Ok($supplier::Demand(row.0.clone()))
            }
        }
    };
}
generated_children!(
    ParentChildren,
    ParentChildrenConnection,
    parent,
    child,
    SplitParent,
    SplitParentOutput,
    SplitChild,
    SplitChildInput,
    "dispatch.resize.parent-children",
    all
);
generated_children!(
    ChildLeaves,
    ChildLeavesConnection,
    child,
    leaf,
    SplitChild,
    SplitChildOutput,
    SplitLeaf,
    SplitLeafInput,
    "dispatch.resize.child-leaves",
    all
);

generated_children!(
    SelectedLeaves,
    SelectedLeavesConnection,
    child,
    leaf,
    SplitChild,
    SplitChildOutput,
    SplitLeaf,
    SplitLeafRootInput,
    "dispatch.resize.selected-leaves",
    select_survivor
);

fn all(keys: &[String]) -> impl Iterator<Item = &String> {
    keys.iter()
}

// This separate connection selects a different surviving leaf when root.1 shrinks.
fn select_survivor(keys: &[String]) -> impl Iterator<Item = &String> {
    let selected = if keys.len() == 3 {
        "root.1.1"
    } else {
        "root.1.0"
    };
    keys.iter().filter(move |key| key.as_str() == selected)
}

pub struct Generators;
impl ApplicationOccurrenceComponent<Schema> for Generators {
    type Connections = (
        ParentChildrenConnection,
        ChildLeavesConnection,
        SelectedLeavesConnection,
    );
}

macro_rules! resize_root {
    ($root:ident, $graph:ident, $family:ident, $target:ident, $port:ident, $name:literal) => {
        pub struct $root;
        impl ApplicationConnectionIdentity for $root {
            const IDENTITY: &'static str = $name;
        }
        impl ApplicationOccurrenceConnectionBinding<Schema, SplitEntry, $target> for $root {}
        impl WorthQueryApplicationRequiredOutputConnection<Schema> for $root {
            type Source = source_control::Binding;
            type Demand = $family::Demand;
            const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;

            fn demand_from_source(
                edit: &source_control::Control,
            ) -> Result<Self::Demand, WorthQueryRequiredOutputConnectionDenial> {
                Ok($family::Demand(edit.key.clone()))
            }
        }
        impl WorthQueryApplicationRequiredOutputSource<Schema, $root> for source_control::Binding {
            fn demand_from_source(
                edit: &source_control::Control,
            ) -> Result<$family::Demand, WorthQueryRequiredOutputConnectionDenial> {
                <$root as WorthQueryApplicationRequiredOutputConnection<Schema>>::demand_from_source(edit)
            }
        }
        pub type $graph = ApplicationOutputGraph<
            ApplicationConnectionRef<Schema, SplitEntry, SplitEntryOutput, $target, $port, $root>,
            ApplicationOutputOccurrences<Generators>,
        >;
    };
}
resize_root!(
    ResizeParent,
    ParentGraph,
    parent,
    SplitParent,
    SplitParentInput,
    "dispatch.resize.parent"
);
resize_root!(
    ResizeChild,
    ChildGraph,
    child,
    SplitChild,
    SplitChildRootInput,
    "dispatch.resize.child"
);

pub struct Shrink;
impl ApplicationProgramDefinition<Schema> for Shrink {
    type Contributions = (Contribution,);
    type Outputs = ApplicationProgramOutputs<(ParentGraph, ChildGraph)>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("succession.shrink.program");

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        program::features()
    }
}
