-- Updates and DLC of the installed games.

-- Version installed. `version_source` says where it comes from: the name of the installed
-- release, the GOG installation, or the user.
ALTER TABLE installations ADD COLUMN version TEXT;
ALTER TABLE installations ADD COLUMN build TEXT;
ALTER TABLE installations ADD COLUMN version_source TEXT
    CHECK (version_source IN ('release', 'gog', 'user'));

-- What is installed for a game: the base game, then its updates and DLC in the order they
-- were applied. `installations.download_id` stays the download of the base game.
CREATE TABLE installed_components (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    installation_id  INTEGER NOT NULL REFERENCES installations (id) ON DELETE CASCADE,
    kind             TEXT    NOT NULL CHECK (kind IN ('base', 'update', 'dlc')),
    title            TEXT    NOT NULL,
    version          TEXT,
    build            TEXT,
    dlc_appid        INTEGER,
    download_id      INTEGER REFERENCES downloads (id) ON DELETE SET NULL,
    files            TEXT    NOT NULL DEFAULT '[]',  -- files it added to the game (JSON)
    backup           TEXT,              -- name of the backup folder made before it
    previous         TEXT,              -- installation and contents before it (JSON)
    installed_at     INTEGER NOT NULL
);

CREATE INDEX idx_installed_components ON installed_components (installation_id);

-- Releases newer than the installed version.
CREATE TABLE game_updates (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    game_id     INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    release_id  INTEGER NOT NULL REFERENCES releases (id) ON DELETE CASCADE,
    version     TEXT,
    build       TEXT,
    confirmed   INTEGER NOT NULL DEFAULT 0,  -- version announced by several results
    ignored     INTEGER NOT NULL DEFAULT 0,  -- version left aside by the user
    found_at    INTEGER NOT NULL,
    UNIQUE (game_id, release_id)
);

ALTER TABLE games ADD COLUMN watch_updates INTEGER NOT NULL DEFAULT 1;
ALTER TABLE games ADD COLUMN updates_checked_at INTEGER;
ALTER TABLE games ADD COLUMN update_notified TEXT;   -- last version announced to the user

-- Games already installed: the version of the release they come from, when it is still there.
UPDATE installations SET
    version = (SELECT r.version FROM downloads d JOIN releases r ON r.id = d.release_id
               WHERE d.id = installations.download_id AND r.release_type IS NOT 'dlc_only'),
    build = (SELECT json_extract(r.parsed, '$.build') FROM downloads d
             JOIN releases r ON r.id = d.release_id
             WHERE d.id = installations.download_id AND r.release_type IS NOT 'dlc_only'
             AND json_valid(r.parsed));
UPDATE installations SET version_source = 'release'
    WHERE version IS NOT NULL OR build IS NOT NULL;

INSERT INTO installed_components
    (installation_id, kind, title, version, build, download_id, installed_at)
SELECT n.id, 'base', COALESCE(r.title, g.title), n.version, n.build, n.download_id, n.installed_at
FROM installations n JOIN games g ON g.id = n.game_id
LEFT JOIN downloads d ON d.id = n.download_id
LEFT JOIN releases r ON r.id = d.release_id;

-- An installed game whose status followed the download of one of its updates.
UPDATE games SET status = 'installed', status_detail = NULL
    WHERE status <> 'installed'
    AND EXISTS (SELECT 1 FROM installations n WHERE n.game_id = games.id);
