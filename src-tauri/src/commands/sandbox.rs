use tauri::AppHandle;

use crate::error::CommandResult;
use crate::sandbox::{self, SandboxieView};

#[tauri::command]
pub async fn sandboxie_status(app: AppHandle) -> CommandResult<SandboxieView> {
    sandbox::view(&app).await
}

#[tauri::command]
pub async fn sandboxie_install(app: AppHandle) -> CommandResult<SandboxieView> {
    sandbox::install_bundled(&app).await
}
