//! GameDweller desktop application.
//!
//! This crate is a thin layer: it builds the application state, exposes Tauri commands
//! and relays events to the interface. Business logic lives in the `crates/` workspace.

mod analysis;
mod background;
mod backups;
mod commands;
mod crossseed;
mod dlc;
mod elevate;
mod error;
mod events;
mod indexing;
mod installation;
mod launcher;
mod locale;
mod logging;
mod prerequisites;
mod protection;
mod removal;
mod sandbox;
mod scan;
mod searching;
mod state;
mod testing;
mod torrent;
mod uninstall;
mod updates;
mod workers;

use tauri::Manager;

use crate::error::StartupError;
use crate::state::AppState;

fn setup(app: &mut tauri::App) -> Result<(), StartupError> {
    let log_dir = app.path().app_log_dir()?;
    let data_dir = app.path().app_data_dir()?;
    let guard = logging::init(&log_dir)?;
    app.manage(guard);
    tracing::info!(
        version = %app.package_info().version,
        "starting GameDweller"
    );
    let state = tauri::async_runtime::block_on(AppState::initialize(
        app.handle().clone(),
        &data_dir,
        &log_dir,
    ))?;
    app.manage(state);
    workers::start(app.handle());
    sandbox::cleanup_leftovers(app.handle());
    testing::start_worker(app.handle());
    // The games folder is read at each launch, once the interrupted updates are undone.
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        backups::recover(&handle).await;
        scan::start(&handle);
        backups::spawn(handle);
    });
    Ok(())
}

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            setup(app).map_err(|error| {
                tracing::error!(%error, "startup failed");
                Box::new(error) as Box<dyn std::error::Error>
            })
        })
        .invoke_handler(tauri::generate_handler![
            commands::activity::activity_list,
            commands::app::app_info,
            commands::app::open_log_folder,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::discover::discover_search,
            commands::discover::discover_company,
            commands::discover::discover_featured,
            commands::discover::game_details,
            commands::discover::game_dlcs,
            commands::dlc::dlcs_for_game,
            commands::dlc::dlc_set_installed,
            commands::library::library_add,
            commands::library::library_list,
            commands::library::library_get,
            commands::library::library_genres,
            commands::library::library_remove_preview,
            commands::library::library_remove,
            commands::library::library_refresh_metadata,
            commands::library::library_scan_start,
            commands::library::library_scan_report,
            commands::library::library_associate_folder,
            commands::prerequisites::prerequisites_for_game,
            commands::prerequisites::prerequisites_progress,
            commands::prerequisites::prerequisite_install,
            commands::settings::folders_check,
            commands::services::igdb_status,
            commands::services::igdb_test,
            commands::services::igdb_save,
            commands::services::igdb_clear,
            commands::indexers::indexers_list,
            commands::indexers::indexers_add,
            commands::indexers::indexers_update,
            commands::indexers::indexers_set_enabled,
            commands::indexers::indexers_delete,
            commands::indexers::indexers_test,
            commands::indexers::indexers_test_form,
            commands::indexers::indexers_status,
            commands::indexers::indexers_resume,
            commands::indexers::indexers_add_catalog,
            commands::indexers::indexers_update_catalog,
            commands::indexers::indexers_test_catalog_form,
            commands::indexers::indexer_definitions_list,
            commands::indexers::indexer_definitions_refresh,
            commands::indexers::indexer_definition_get,
            commands::indexers::indexers_open_custom_dir,
            commands::search::search_releases,
            commands::search::releases_for_game,
            commands::client::client_kinds,
            commands::client::client_get,
            commands::client::client_test,
            commands::client::client_save,
            commands::downloads::download_release,
            commands::downloads::downloads_list,
            commands::downloads::downloads_unlock,
            commands::downloads::downloads_password_note,
            commands::downloads::downloads_for_game,
            commands::downloads::download_remove,
            commands::downloads::download_delete_shared_files,
            commands::downloads::builtin_overview,
            commands::downloads::download_files,
            commands::downloads::download_trackers,
            commands::downloads::builtin_action,
            commands::downloads::builtin_shutdown,
            commands::crossseed::cross_seed_of_game,
            commands::crossseed::cross_seed_search,
            commands::crossseed::cross_seed_remove,
            commands::crossseed::cross_seed_remove_all,
            commands::crossseed::cross_seed_count,
            commands::security::analysis_static_run,
            commands::security::security_reports_for_game,
            commands::security::security_report_get,
            commands::install::install_preview,
            commands::install::install_start,
            commands::install::install_cancel,
            commands::install::install_status,
            commands::install::installation_get,
            commands::install::installation_executables,
            commands::install::installation_set_executable,
            commands::install::installation_set_version,
            commands::install::installation_open_folder,
            commands::install::installation_forget,
            commands::install::installation_uninstall_preview,
            commands::install::installation_uninstall,
            commands::install::installation_roll_back,
            commands::install::backups_overview,
            commands::install::backups_delete,
            commands::install::game_launch,
            commands::install::games_running,
            commands::sandbox::sandboxie_status,
            commands::sandbox::sandboxie_install,
            commands::testing::test_start,
            commands::testing::test_cancel,
            commands::testing::test_finish_now,
            commands::testing::tests_status,
            commands::updates::updates_for_game,
            commands::updates::updates_check,
            commands::updates::updates_check_all,
            commands::updates::updates_status,
            commands::updates::updates_set_ignored,
            commands::updates::updates_set_watched,
            commands::updates::updates_overview,
        ]);

    match builder.build(tauri::generate_context!()) {
        Ok(app) => app.run(|app, event| {
            // The integrated client keeps where its downloads are before the end.
            if matches!(event, tauri::RunEvent::Exit)
                && let Some(state) = app.try_state::<AppState>()
            {
                tauri::async_runtime::block_on(state.clients.stop_builtin());
            }
        }),
        Err(error) => {
            eprintln!("GameDweller could not start: {error}");
            std::process::exit(1);
        }
    }
}
