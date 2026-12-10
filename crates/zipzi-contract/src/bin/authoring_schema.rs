//! Export the shared v4 authoring contract without SDK/Runtime dependencies.
use zipzi_contract::api_shape::ApiShape;
fn main() {
    println!(
        "{}",
        serde_json::to_string(&serde_json::json!({
            "protocol":zipzi_contract::protocol::CONTRACT,
            "command":zipzi_contract::kernel_commands::Command::api_shape(),
            "operation":zipzi_contract::kernel_wire::Operation::api_shape(),
            "source":zipzi_contract::kernel::QuerySource::api_shape(),
            "query":zipzi_contract::kernel_wire::Query::api_shape(),
            "query_results":zipzi_contract::kernel_wire::QUERY_RESULTS,
            "transform":zipzi_contract::model::Transform::api_shape(),
            "observation_texture_planning":zipzi_contract::observation::ObservationTexturePlanning::api_shape(),
            "ExportPreflightReport":zipzi_contract::kernel_tasks::ExportPreflightReport::api_shape(),
            "RenderPlan":zipzi_contract::render_export::RenderPlan::api_shape(),
            "RenderProgress":zipzi_contract::render_export::RenderProgress::api_shape(),
            "RenderReceipt":zipzi_contract::render_export::RenderReceipt::api_shape(),
            "AnimationRangeEvents":zipzi_contract::authoring::reports::AnimationRangeEvents::api_shape(),
            "MeshDeformSample":zipzi_contract::authoring::reports::MeshDeformSample::api_shape(),
            "WarpGridPreviewMetrics":zipzi_contract::authoring::reports::WarpGridPreviewMetrics::api_shape(),
            "MotionIntervalReport":zipzi_contract::authoring::reports::MotionIntervalReport::api_shape(),
            "MotionSummary":zipzi_contract::authoring::reports::MotionSummary::api_shape(),
            "MotionTrackSummary":zipzi_contract::authoring::reports::MotionTrackSummary::api_shape(),
            "BoneDependencyReport":zipzi_contract::authoring::reports::BoneDependencyReport::api_shape(),
            "InfluenceReport":zipzi_contract::authoring::reports::InfluenceReport::api_shape(),
            "AnimationDeletionImpact":zipzi_contract::authoring::reports::AnimationDeletionImpact::api_shape(),
            "BlendEditTarget":zipzi_contract::authoring::reports::BlendEditTarget::api_shape(),
            "ParameterExportDiagnostic":zipzi_contract::authoring::reports::ParameterExportDiagnostic::api_shape(),
            "animation_issue":zipzi_contract::animation::AnimationIssue::api_shape(),
            "asset":zipzi_contract::kernel::AssetRecord::api_shape(),
            "bone":zipzi_contract::skeleton::BoneRecord::api_shape(),
            "skin":zipzi_contract::skeleton::SkinRecord::api_shape(),
            "skeletal_constraint":zipzi_contract::skeleton::RigConstraint::api_shape(),
        }))
        .unwrap()
    );
}
