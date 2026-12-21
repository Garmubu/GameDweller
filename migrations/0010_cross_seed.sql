-- Cross-seed: downloads also shared on other trackers, and what was already searched.
-- A cross-seed is removed by GameDweller before its download (client, hard links, row), so
-- there is no cascade: a row left is a cross-seed still to remove.

CREATE TABLE cross_seeds (
    info_hash    TEXT    PRIMARY KEY,
    source_hash  TEXT    NOT NULL,
    download_id  INTEGER NOT NULL,
    game_id      INTEGER NOT NULL,
    client_id    INTEGER NOT NULL,
    indexer_id   INTEGER,
    indexer_name TEXT    NOT NULL,
    name         TEXT    NOT NULL,
    link_dir     TEXT,                          -- folder of its hard links
    links        TEXT    NOT NULL DEFAULT '[]',
    added_at     INTEGER NOT NULL
);

CREATE TABLE cross_seed_searches (
    source_hash  TEXT    NOT NULL,
    indexer_id   INTEGER NOT NULL,
    searched_at  INTEGER NOT NULL,
    PRIMARY KEY (source_hash, indexer_id)
);

CREATE TABLE cross_seed_backfill (
    day   TEXT    PRIMARY KEY,
    count INTEGER NOT NULL
);

-- A torrent of the integrated client that only shares files already there.
ALTER TABLE builtin_torrents ADD COLUMN seed_only INTEGER NOT NULL DEFAULT 0;
