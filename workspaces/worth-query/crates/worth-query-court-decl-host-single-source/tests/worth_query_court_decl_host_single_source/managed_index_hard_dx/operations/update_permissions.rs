//! Compile-time write permissions of the asset update body.
use super::{AssetFactsRow, UpdateAssetOp};
use worth_query_decl::facade::application_schema::fragment::{column_member, RecordColumnMember};
worth_query_decl::facade::worth_query_operation_writes!(UpdateAssetOp => [
    <AssetFactsRow as RecordColumnMember<{ column_member("title") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("start_min") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("end_min") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("min_x") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("min_y") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("min_z") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("max_x") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("max_y") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("max_z") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("fmin_y") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("fmax_x") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("fmax_y") }>>::WriteMarker,
    <AssetFactsRow as RecordColumnMember<{ column_member("fmin_x") }>>::WriteMarker,
]);
