//! LivePage, committed, and query-page operator runtime trait implementations.

use worth_query_decl::lowering::{FieldType, PageSpec};
use worth_query_runtime::{
    LiveId, LiveStats, QueryPlan, RuntimeLive, RuntimeLiveGroup, RuntimeQueryPage,
};

use crate::live::{LiveGroup, LivePage};
use crate::query::QueryPage;

impl<E> RuntimeQueryPage for QueryPage<E> {
    fn runtime_plan(&self) -> QueryPlan {
        self.plan_inner()
    }
}

impl<P, Q: PageSpec> RuntimeLive for LivePage<P, Q> {
    fn runtime_stats(&self) -> LiveStats {
        self.stats_inner()
    }
    fn runtime_id(&self) -> LiveId {
        self.id_inner()
    }
}

impl<P, Q: PageSpec, K: FieldType + Ord> RuntimeLiveGroup for LiveGroup<P, Q, K> {
    fn runtime_stats(&self) -> LiveStats {
        self.stats_inner()
    }
    fn runtime_id(&self) -> LiveId {
        self.id_inner()
    }
}
