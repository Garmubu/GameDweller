-- The four torrent clients of cinearr: qBittorrent, Transmission, Deluge and µTorrent.
-- SQLite cannot change a CHECK constraint, so the table is rebuilt. The migration runs in a
-- transaction with foreign keys enforced: dropping the old table sets downloads.client_id to
-- NULL (ON DELETE SET NULL), so the links are saved first and restored afterwards.

CREATE TABLE _download_clients AS
SELECT id, client_id FROM downloads WHERE client_id IS NOT NULL;

CREATE TABLE download_clients_new (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    kind             TEXT    NOT NULL
                     CHECK (kind IN ('qbittorrent', 'transmission', 'deluge', 'utorrent')),
    url              TEXT    NOT NULL,
    username         TEXT,                 -- the password stays in the Credential Manager
    credentials_ref  TEXT,                 -- name of the Windows Credential Manager entry
    category         TEXT    NOT NULL DEFAULT 'gamedweller',
    save_path        TEXT,                 -- download folder given to the client
    enabled          INTEGER NOT NULL DEFAULT 1,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
);

INSERT INTO download_clients_new (id, kind, url, credentials_ref, category, enabled,
                                  created_at, updated_at)
SELECT id, kind, url, credentials_ref, category, enabled, created_at, updated_at
FROM download_clients;

DROP TABLE download_clients;

ALTER TABLE download_clients_new RENAME TO download_clients;

UPDATE downloads
SET client_id = (SELECT d.client_id FROM _download_clients d WHERE d.id = downloads.id)
WHERE id IN (SELECT id FROM _download_clients);

DROP TABLE _download_clients;
