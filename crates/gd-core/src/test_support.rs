//! Rows the repository tests start from.

use crate::db::Database;
use crate::download_clients::{self, ClientInput};
use crate::games::{self, NewGame};
use crate::releases::{self, NewRelease};

/// A Steam game of the library.
pub(crate) fn game(appid: i64, title: &str) -> NewGame {
    NewGame {
        steam_appid: Some(appid),
        title: title.into(),
        ..NewGame::default()
    }
}

/// A migrated database holding one game, with the id of the game.
pub(crate) async fn database_with_game(new: &NewGame) -> (Database, i64) {
    let db = Database::in_memory().await.unwrap();
    let game = games::insert(&db, new).await.unwrap();
    (db, game.id)
}

/// A release of the game and the download client. Returns their ids.
pub(crate) async fn release_and_client(db: &Database, game_id: i64, title: &str) -> (i64, i64) {
    let release = releases::save_search_results(
        db,
        game_id,
        &[NewRelease {
            guid: "g".into(),
            title: title.into(),
            ..NewRelease::default()
        }],
    )
    .await
    .unwrap();
    let client = download_clients::save_default(
        db,
        &ClientInput {
            kind: "qbittorrent".into(),
            url: "http://localhost:8080".into(),
            ..ClientInput::default()
        },
    )
    .await
    .unwrap();
    (release[0].id, client.id)
}
