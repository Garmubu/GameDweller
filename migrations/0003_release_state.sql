-- Games added to the library before their release.
-- 'upcoming': not released yet, the torrent search is disabled.
-- 'released': released since it was added, waiting for the user to start the search.
-- A column is added instead of new statuses: rebuilding `games` would delete the rows that
-- depend on it (downloads, reports) through their foreign keys.
ALTER TABLE games ADD COLUMN release_state TEXT
    CHECK (release_state IS NULL OR release_state IN ('upcoming', 'released'));

CREATE INDEX idx_games_release_state ON games (release_state) WHERE release_state IS NOT NULL;
