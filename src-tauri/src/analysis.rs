//! Post-download static analysis.

use std::path::PathBuf;

use gd_core::activity::{self, ActivityKind, ActivityLevel, NewActivity};
use gd_core::downloads;
use gd_core::releases;
use gd_core::security_reports::{self, KIND_STATIC};
use gd_security::Verdict;
use gd_security::static_analysis::{self, StaticInput};
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::{CommandError, CommandResult};
use crate::events;
use crate::state::AppState;

/// Starts the static analysis of a download in the background. Returns the report id.
pub async fn start_static_analysis(app: &AppHandle, download_id: i64) -> CommandResult<i64> {
    let state = app.state::<AppState>();
    let download = downloads::get(&state.db, download_id).await?;
    let report_id = security_reports::start(&state.db, download_id, KIND_STATIC, None).await?;
    let _ = app.emit(events::SECURITY_CHANGED, download.game_id);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = run_static_analysis(&handle, download_id, report_id).await {
            tracing::warn!(download_id, %error, "static analysis failed");
            let state = handle.state::<AppState>();
            let _ = security_reports::finish(
                &state.db,
                report_id,
                Verdict::Error.as_str(),
                &json!([]),
                &json!({ "error": error.message }),
            )
            .await;
            let _ = handle.emit(events::SECURITY_CHANGED, download.game_id);
        }
    });
    Ok(report_id)
}

async fn run_static_analysis(
    app: &AppHandle,
    download_id: i64,
    report_id: i64,
) -> CommandResult<()> {
    let state = app.state::<AppState>();
    // One analysis at a time: they are disk and CPU intensive.
    let _guard = state.analysis_lock.lock().await;
    let download = downloads::get(&state.db, download_id).await?;
    let release = releases::get(&state.db, download.release_id).await?;
    let content = download
        .content_path
        .clone()
        .or_else(|| download.save_path.clone())
        .ok_or_else(|| {
            CommandError::new(
                "analysis.no_files",
                "The location of the downloaded files is unknown.",
            )
        })?;
    let content_path = PathBuf::from(&content);
    let base_path = download
        .save_path
        .clone()
        .map(PathBuf::from)
        .or_else(|| content_path.parent().map(PathBuf::from))
        .unwrap_or_else(|| content_path.clone());
    let input = StaticInput {
        content_path,
        base_path,
        excluded: download.excluded_files.clone(),
        declared_size: release.size,
        defender: true,
    };
    let report = tauri::async_runtime::spawn_blocking(move || static_analysis::analyze(&input))
        .await
        .map_err(|e| CommandError::internal(e.to_string()))?;

    let detections = serde_json::to_value(&report.detections).unwrap_or_default();
    let full = serde_json::to_value(&report).unwrap_or_default();
    security_reports::finish(
        &state.db,
        report_id,
        report.verdict.as_str(),
        &detections,
        &full,
    )
    .await?;

    let level = activity_level(report.verdict);
    activity::record_quietly(
        &state.db,
        NewActivity::new(
            ActivityKind::StaticAnalysis,
            format!(
                "Static analysis of {}: {}",
                download.release_title,
                report.verdict.as_str()
            ),
        )
        .game(download.game_id)
        .level(level)
        .data(json!({
            "title": download.game_title,
            "release": download.release_title,
            "verdict": report.verdict.as_str(),
            "detections": report.detections.len(),
            "reportId": report_id,
        })),
    )
    .await;
    let _ = app.emit(events::SECURITY_CHANGED, download.game_id);
    Ok(())
}

/// Level of the activity entry that records a verdict.
pub(crate) fn activity_level(verdict: Verdict) -> ActivityLevel {
    match verdict {
        Verdict::Malicious | Verdict::Error => ActivityLevel::Error,
        Verdict::Suspicious | Verdict::Incomplete => ActivityLevel::Warning,
        Verdict::NothingDetected => ActivityLevel::Success,
    }
}
