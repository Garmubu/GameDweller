//! DLC of a game of the library: those the store knows, and those installed.

use std::path::Path;

use gd_core::components::{self, Component, ComponentKind};
use gd_core::{games, installations};
use gd_indexers::dlc::is_same_dlc;
use gd_indexers::parse_release_name;
use gd_metadata::{DlcInfo, GameSource, MAX_DLC};
use serde::Serialize;

use crate::error::CommandResult;
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DlcState {
    Installed,
    /// Held by the release of the game, according to its name.
    Included,
    Missing,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDlc {
    #[serde(flatten)]
    info: DlcInfo,
    state: DlcState,
    /// Marked by the user, who can remove the mark.
    marked: bool,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDlcs {
    dlcs: Vec<GameDlc>,
    /// DLC of the store that are not listed.
    others: usize,
    /// An installed release says that it includes DLC, without naming them.
    announced: bool,
}

/// State of a DLC of a game, from the installed contents and the names of the DLC that a GOG
/// installer left in its folder.
fn state_of(game: &str, dlc: &DlcInfo, contents: &[Component], gog: &[String]) -> (DlcState, bool) {
    let own: Vec<&Component> = contents
        .iter()
        .filter(|content| content.dlc_appid == Some(dlc.appid))
        .collect();
    if let Some(content) = own
        .iter()
        .find(|content| content.kind == ComponentKind::Dlc)
    {
        (DlcState::Installed, content.is_mark())
    } else if gog.iter().any(|name| is_same_dlc(game, name, &dlc.title)) {
        (DlcState::Installed, false)
    } else if own.is_empty() {
        (DlcState::Missing, false)
    } else {
        (DlcState::Included, false)
    }
}

/// The DLC of a game on Steam, without the soundtracks and artbooks. Empty for a game that is
/// not on Steam.
pub async fn of_game(state: &AppState, game_id: i64) -> CommandResult<GameDlcs> {
    let game = games::get(&state.db, game_id).await?;
    let Some(appid) = game.steam_appid else {
        return Ok(GameDlcs::default());
    };
    let language = state.metadata_language().await;
    let details = state
        .metadata
        .details(GameSource::Steam, appid, language)
        .await?;
    if details.dlc_appids.is_empty() {
        return Ok(GameDlcs::default());
    }
    let list = state.metadata.dlcs(appid, language).await?;
    let contents = components::list(&state.db, game_id).await?;
    let gog = match installations::get_for_game(&state.db, game_id).await? {
        Some(installation) => tauri::async_runtime::spawn_blocking(move || {
            gd_install::gog::installed_dlcs(Path::new(&installation.path))
        })
        .await
        .unwrap_or_default(),
        None => Vec::new(),
    };
    Ok(GameDlcs {
        dlcs: list
            .into_iter()
            .filter(|dlc| !dlc.extra)
            .map(|info| {
                let (state, marked) = state_of(&game.title, &info, &contents, &gog);
                GameDlc {
                    info,
                    state,
                    marked,
                }
            })
            .collect(),
        others: details.dlc_appids.len().saturating_sub(MAX_DLC),
        announced: contents
            .iter()
            .any(|content| parse_release_name(&content.title).dlc_included),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dlc(appid: i64, title: &str) -> DlcInfo {
        DlcInfo {
            appid,
            title: title.to_owned(),
            release_date_label: None,
            header: None,
            extra: false,
        }
    }

    fn content(kind: ComponentKind, dlc_appid: Option<i64>, files: &[&str]) -> Component {
        Component {
            id: 1,
            kind,
            title: "Hades-GRP".into(),
            version: None,
            build: None,
            dlc_appid,
            download_id: None,
            installed_at: 0,
            backup: None,
            files: files.iter().map(|file| (*file).to_owned()).collect(),
        }
    }

    #[test]
    fn the_state_of_a_dlc_comes_from_what_is_installed() {
        let contents = [
            content(ComponentKind::Base, Some(1), &[]),
            content(ComponentKind::Dlc, Some(2), &["dlc.pak"]),
            content(ComponentKind::Dlc, Some(3), &[]),
        ];
        let gog = ["Hades: Blood Price".to_owned()];
        let state = |appid, title| state_of("Hades", &dlc(appid, title), &contents, &gog);
        assert_eq!(state(1, "Hades: One"), (DlcState::Included, false));
        assert_eq!(state(2, "Hades: Two"), (DlcState::Installed, false));
        assert_eq!(state(3, "Hades: Three"), (DlcState::Installed, true));
        assert_eq!(
            state(4, "Hades - Blood Price"),
            (DlcState::Installed, false)
        );
        assert_eq!(state(5, "Hades: Five"), (DlcState::Missing, false));
    }
}
