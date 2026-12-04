//! Operation declarations for governed elevation lifecycle transitions.
use worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder;

use super::inputs::*;
use super::schema::*;

pub fn declare_elev_ops(
    s: ApplicationSchemaDeclarationBuilder<RootedSchema>,
) -> ApplicationSchemaDeclarationBuilder<RootedSchema> {
    let req = ReqElevOp::reference();
    let app = ApproveElevOp::reference();
    let rev = RevokeElevOp::reference();
    let cmp = CompleteReviewOp::reference();
    s.operation(
        req.definition()
            .no_external_effect()
            .no_aftermath()
            .finish(),
    )
    .operation_projection_work_budget(req, 64)
    .operation_read_field(req, DocumentRow::COL.doc_id)
    .operation_read_field(req, FolderRow::COL.folder_id)
    .operation_read_field(req, GrantRow::COL.grant_id)
    .operation_create(req, Elevation::reference())
    .operation_create(req, Review::reference())
    .operation_write(req, ElevationRow::COL.elevation_id)
    .operation_write(req, ElevationRow::COL.reason)
    .operation_write(req, ElevationRow::COL.elev_status)
    .operation_write(req, ElevationRow::COL.not_before)
    .operation_write(req, ElevationRow::COL.not_after)
    .operation_write(req, ReviewRow::COL.review_id)
    .operation_write(req, ReviewRow::COL.review_kind)
    .operation_write(req, ReviewRow::COL.review_status)
    .operation_link(req, ElevationRequester::reference())
    .operation_link(req, ElevationGrant::reference())
    .operation_link(req, ElevationReview::reference())
    .operation_link(req, ReviewDoc::reference())
    .operation(
        app.definition()
            .no_external_effect()
            .no_aftermath()
            .finish(),
    )
    .operation_projection_work_budget(app, 96)
    .operation_read_field(app, ElevationRow::COL.elevation_id)
    .operation_read_field(app, ElevationRow::COL.reason)
    .operation_read_field(app, ElevationRow::COL.elev_status)
    .operation_read_field(app, ElevationRow::COL.not_before)
    .operation_read_field(app, ElevationRow::COL.not_after)
    .operation_read_field(app, ReviewRow::COL.review_id)
    .operation_read_field(app, ReviewRow::COL.review_kind)
    .operation_read_field(app, ReviewRow::COL.review_status)
    .operation_read_relation(app, ElevationRequester::reference())
    .operation_read_relation(app, ElevationApprover::reference())
    .operation_read_relation(app, ElevationGrant::reference())
    .operation_read_relation(app, ElevationDoc::reference())
    .operation_read_relation(app, ElevationReview::reference())
    .operation_read_relation(app, ReviewDoc::reference())
    .operation_read_relation(app, Reviewer::reference())
    .operation_write(app, ElevationRow::COL.elev_status)
    .operation_link(app, ElevationApprover::reference())
    .operation(
        rev.definition()
            .no_external_effect()
            .no_aftermath()
            .finish(),
    )
    .operation_projection_work_budget(rev, 96)
    .operation_read_field(rev, ElevationRow::COL.elevation_id)
    .operation_write(rev, ElevationRow::COL.elev_status)
    .operation_write(rev, ElevationRow::COL.closed_at)
    .operation(
        cmp.definition()
            .no_external_effect()
            .no_aftermath()
            .finish(),
    )
    .operation_projection_work_budget(cmp, 96)
    .operation_read_field(cmp, ReviewRow::COL.review_id)
    .operation_write(cmp, ReviewRow::COL.review_status)
    .operation_write(cmp, ReviewRow::COL.reviewed_at)
    .operation_link(cmp, Reviewer::reference())
}
