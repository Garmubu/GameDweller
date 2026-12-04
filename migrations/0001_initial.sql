-- GameDweller initial schema.
-- All timestamps are Unix epoch milliseconds (UTC).
-- JSON columns are stored as TEXT and always contain valid JSON.

CREATE TABLE games (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    steam_appid         INTEGER UNIQUE,
    igdb_id             INTEGER UNIQUE,
    title               TEXT    NOT NULL,
    slug                TEXT    NOT NULL,
    description         TEXT,
    release_date        TEXT,              -- ISO 8601 date (YYYY-MM-DD) when it could be parsed
    release_date_label  TEXT,              -- date as displayed by the metadata source
    genres              TEXT    NOT NULL DEFAULT '[]',
    images              TEXT    NOT NULL DEFAULT '{}',
    status              TEXT    NOT NULL DEFAULT 'wanted'
        CHECK (status IN ('wanted', 'searching', 'downloading', 'to_analyze', 'tested', 'installed', 'error')),
    status_detail       TEXT,
    added_at            INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL
);

CREATE INDEX idx_games_status ON games (status);
CREATE INDEX idx_games_added_at ON games (added_at);

CREATE TABLE indexers (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    name         TEXT    NOT NULL,
    kind         TEXT    NOT NULL CHECK (kind IN ('torznab')),
    url          TEXT    NOT NULL,
    api_key_ref  TEXT,                     -- name of the Windows Credential Manager entry
    categories   TEXT    NOT NULL DEFAULT '[4050]',
    priority     INTEGER NOT NULL DEFAULT 25,
    enabled      INTEGER NOT NULL DEFAULT 1,
    trusted      INTEGER NOT NULL DEFAULT 0,
    source       TEXT    NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'prowlarr')),
    external_id  INTEGER,                  -- identifier of the indexer inside Prowlarr
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);

CREATE UNIQUE INDEX idx_indexers_prowlarr ON indexers (source, external_id) WHERE source = 'prowlarr';

CREATE TABLE download_clients (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    kind             TEXT    NOT NULL CHECK (kind IN ('qbittorrent')),
    url              TEXT    NOT NULL,
    credentials_ref  TEXT,                 -- name of the Windows Credential Manager entry
    category         TEXT    NOT NULL DEFAULT 'gamedweller',
    enabled          INTEGER NOT NULL DEFAULT 1,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);

CREATE TABLE releases (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    game_id        INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    indexer_id     INTEGER REFERENCES indexers (id) ON DELETE SET NULL,
    guid           TEXT    NOT NULL,
    title          TEXT    NOT NULL,
    size           INTEGER,
    seeders        INTEGER,
    leechers       INTEGER,
    info_hash      TEXT,
    link           TEXT,                   -- download link, stored without any API key
    magnet         TEXT,
    published_at   INTEGER,
    version        TEXT,
    languages      TEXT    NOT NULL DEFAULT '[]',
    release_type   TEXT,
    release_group  TEXT,
    parsed         TEXT    NOT NULL DEFAULT '{}',
    risk_flags     TEXT    NOT NULL DEFAULT '[]',
    relevance      REAL,
    created_at     INTEGER NOT NULL,
    UNIQUE (game_id, guid)
);

CREATE INDEX idx_releases_game ON releases (game_id);

CREATE TABLE downloads (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    release_id      INTEGER NOT NULL REFERENCES releases (id) ON DELETE CASCADE,
    game_id         INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    client_id       INTEGER REFERENCES download_clients (id) ON DELETE SET NULL,
    client_hash     TEXT,
    save_path       TEXT,
    content_path    TEXT,
    state           TEXT    NOT NULL DEFAULT 'queued',
    progress        REAL    NOT NULL DEFAULT 0,
    download_speed  INTEGER NOT NULL DEFAULT 0,
    eta_seconds     INTEGER,
    total_size      INTEGER,
    excluded_files  TEXT    NOT NULL DEFAULT '[]',
    file_findings   TEXT    NOT NULL DEFAULT '[]',
    error           TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    completed_at    INTEGER
);

CREATE INDEX idx_downloads_game ON downloads (game_id);
CREATE INDEX idx_downloads_state ON downloads (state);

CREATE TABLE security_reports (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    download_id  INTEGER NOT NULL REFERENCES downloads (id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('static', 'sandbox')),
    mode         TEXT,
    verdict      TEXT    NOT NULL
        CHECK (verdict IN ('running', 'malicious', 'suspicious', 'nothing_detected', 'error')),
    started_at   INTEGER NOT NULL,
    finished_at  INTEGER,
    detections   TEXT    NOT NULL DEFAULT '[]',
    report       TEXT    NOT NULL DEFAULT '{}'
);

CREATE INDEX idx_security_reports_download ON security_reports (download_id);

CREATE TABLE installations (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    game_id           INTEGER NOT NULL UNIQUE REFERENCES games (id) ON DELETE CASCADE,
    download_id       INTEGER REFERENCES downloads (id) ON DELETE SET NULL,
    path              TEXT    NOT NULL,
    executable        TEXT,
    arguments         TEXT,
    installer_kind    TEXT,
    installed_at      INTEGER NOT NULL,
    playtime_seconds  INTEGER NOT NULL DEFAULT 0,
    last_played_at    INTEGER
);

CREATE TABLE activity (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp  INTEGER NOT NULL,
    kind       TEXT    NOT NULL,
    level      TEXT    NOT NULL DEFAULT 'info' CHECK (level IN ('info', 'success', 'warning', 'error')),
    game_id    INTEGER REFERENCES games (id) ON DELETE SET NULL,
    message    TEXT    NOT NULL,
    data       TEXT    NOT NULL DEFAULT '{}'
);

CREATE INDEX idx_activity_timestamp ON activity (timestamp DESC);
CREATE INDEX idx_activity_game ON activity (game_id);
CREATE INDEX idx_activity_kind ON activity (kind);

CREATE TABLE metadata_cache (
    key         TEXT    PRIMARY KEY,
    source      TEXT    NOT NULL,
    content     TEXT    NOT NULL,
    expires_at  INTEGER NOT NULL
);

CREATE TABLE settings (
    key    TEXT PRIMARY KEY,
    value  TEXT NOT NULL
);
