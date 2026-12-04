use gd_metadata::igdb::IgdbCredentials;
use serde::Serialize;
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IgdbStatus {
    pub configured: bool,
}

fn credentials(client_id: String, client_secret: String) -> CommandResult<IgdbCredentials> {
    let client_id = client_id.trim().to_owned();
    let client_secret = client_secret.trim().to_owned();
    if client_id.is_empty() || client_secret.is_empty() {
        return Err(CommandError::new(
            "services.missing_credentials",
            "Both the Client ID and the Client Secret are required.",
        ));
    }
    Ok(IgdbCredentials {
        client_id,
        client_secret,
    })
}

#[tauri::command]
pub async fn igdb_status(state: State<'_, AppState>) -> CommandResult<IgdbStatus> {
    Ok(IgdbStatus {
        configured: state.metadata.igdb_configured().await,
    })
}

/// Tests credentials without saving them.
#[tauri::command]
pub async fn igdb_test(
    state: State<'_, AppState>,
    client_id: String,
    client_secret: String,
) -> CommandResult<()> {
    let credentials = credentials(client_id, client_secret)?;
    Ok(state.metadata.test_igdb(credentials).await?)
}

/// Tests then saves credentials in the Windows Credential Manager.
#[tauri::command]
pub async fn igdb_save(
    state: State<'_, AppState>,
    client_id: String,
    client_secret: String,
) -> CommandResult<IgdbStatus> {
    let credentials = credentials(client_id, client_secret)?;
    state.metadata.test_igdb(credentials.clone()).await?;
    state.metadata.save_igdb(credentials).await?;
    Ok(IgdbStatus { configured: true })
}

#[tauri::command]
pub async fn igdb_clear(state: State<'_, AppState>) -> CommandResult<IgdbStatus> {
    state.metadata.clear_igdb().await?;
    Ok(IgdbStatus { configured: false })
}
