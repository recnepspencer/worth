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
    .operation_read_field(req, DocumentFacts::doc_id())
    .operation_read_field(req, FolderFacts::folder_id())
    .operation_read_field(req, GrantFacts::grant_id())
    .operation_create(req, Elevation::reference())
    .operation_create(req, Review::reference())
    .operation_write(req, ElevationFacts::elevation_id())
    .operation_write(req, ElevationFacts::reason())
    .operation_write(req, ElevationFacts::elev_status())
    .operation_write(req, ElevationFacts::not_before())
    .operation_write(req, ElevationFacts::not_after())
    .operation_write(req, ReviewFacts::review_id())
    .operation_write(req, ReviewFacts::review_kind())
    .operation_write(req, ReviewFacts::review_status())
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
    .operation_read_field(app, ElevationFacts::elevation_id())
    .operation_read_field(app, ElevationFacts::reason())
    .operation_read_field(app, ElevationFacts::elev_status())
    .operation_read_field(app, ElevationFacts::not_before())
    .operation_read_field(app, ElevationFacts::not_after())
    .operation_read_field(app, ReviewFacts::review_id())
    .operation_read_field(app, ReviewFacts::review_kind())
    .operation_read_field(app, ReviewFacts::review_status())
    .operation_read_relation(app, ElevationRequester::reference())
    .operation_read_relation(app, ElevationApprover::reference())
    .operation_read_relation(app, ElevationGrant::reference())
    .operation_read_relation(app, ElevationDoc::reference())
    .operation_read_relation(app, ElevationReview::reference())
    .operation_read_relation(app, ReviewDoc::reference())
    .operation_read_relation(app, Reviewer::reference())
    .operation_write(app, ElevationFacts::elev_status())
    .operation_link(app, ElevationApprover::reference())
    .operation(
        rev.definition()
            .no_external_effect()
            .no_aftermath()
            .finish(),
    )
    .operation_projection_work_budget(rev, 96)
    .operation_read_field(rev, ElevationFacts::elevation_id())
    .operation_write(rev, ElevationFacts::elev_status())
    .operation_write(rev, ElevationFacts::closed_at())
    .operation(
        cmp.definition()
            .no_external_effect()
            .no_aftermath()
            .finish(),
    )
    .operation_projection_work_budget(cmp, 96)
    .operation_read_field(cmp, ReviewFacts::review_id())
    .operation_write(cmp, ReviewFacts::review_status())
    .operation_write(cmp, ReviewFacts::reviewed_at())
    .operation_link(cmp, Reviewer::reference())
}
