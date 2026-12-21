-- The integrated torrent client: a fifth kind of download client, with its own settings,
-- and the list of its torrents. SQLite cannot change a CHECK constraint, so the client
-- table is rebuilt; as in 0004, the links of the downloads are saved first and restored.

CREATE TABLE _download_clients AS
SELECT id, client_id FROM downloads WHERE client_id IS NOT NULL;

CREATE TABLE download_clients_new (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    kind             TEXT    NOT NULL
                     CHECK (kind IN ('qbittorrent', 'transmission', 'deluge', 'utorrent',
                                     'builtin')),
    url              TEXT    NOT NULL,     -- empty for the integrated client
    username         TEXT,                 -- the password stays in the Credential Manager
    credentials_ref  TEXT,                 -- name of the Windows Credential Manager entry
    category         TEXT    NOT NULL DEFAULT 'gamedweller',
    save_path        TEXT,                 -- download folder given to the client
    -- settings of the integrated client
    listen_port      INTEGER NOT NULL DEFAULT 51421,
    upnp             INTEGER NOT NULL DEFAULT 0,
    download_limit   INTEGER,              -- KiB/s, no limit when NULL
    upload_limit     INTEGER,              -- KiB/s
    ratio_limit      REAL    DEFAULT 1.0,  -- sharing stops at this ratio
    seed_minutes     INTEGER,              -- sharing stops after this time
    proxy            TEXT,                 -- host:port of a SOCKS5 proxy
    -- the client chosen in the settings; the others keep the downloads they were given
    enabled          INTEGER NOT NULL DEFAULT 1,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);

INSERT INTO download_clients_new (id, kind, url, username, credentials_ref, category,
                                  save_path, enabled, created_at, updated_at)
SELECT id, kind, url, username, credentials_ref, category, save_path, enabled, created_at,
       updated_at
FROM download_clients;

DROP TABLE download_clients;

ALTER TABLE download_clients_new RENAME TO download_clients;

UPDATE downloads
SET client_id = (SELECT d.client_id FROM _download_clients d WHERE d.id = downloads.id)
WHERE id IN (SELECT id FROM _download_clients);

DROP TABLE _download_clients;

CREATE TABLE builtin_torrents (
    info_hash     TEXT    PRIMARY KEY,
    name          TEXT    NOT NULL,
    folder        TEXT    NOT NULL,            -- download folder
    root          TEXT,                        -- folder or file in it, once the files are known
    magnet        TEXT,                        -- until its file list is received
    excluded      TEXT    NOT NULL DEFAULT '[]',
    position      INTEGER NOT NULL,            -- order in the queue
    paused        INTEGER NOT NULL DEFAULT 1,
    private       INTEGER NOT NULL DEFAULT 0,
    size          INTEGER NOT NULL DEFAULT 0,  -- wanted bytes
    done          INTEGER NOT NULL DEFAULT 0,
    received      INTEGER NOT NULL DEFAULT 0,
    uploaded      INTEGER NOT NULL DEFAULT 0,
    seed_seconds  INTEGER NOT NULL DEFAULT 0,
    sharing       INTEGER NOT NULL DEFAULT 1,  -- shared once finished
    unlimited     INTEGER NOT NULL DEFAULT 0,  -- sharing restarted by hand: no limit
    error         TEXT,
    added_at      INTEGER NOT NULL,
    finished_at   INTEGER
);
