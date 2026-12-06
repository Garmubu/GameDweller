-- Indexers of the definition catalog (Cardigann) next to the Torznab feeds.
-- SQLite cannot change a CHECK constraint, so the table is rebuilt. The migration runs in a
-- transaction with foreign keys enforced: dropping the old table sets releases.indexer_id to
-- NULL (ON DELETE SET NULL), so the links are saved first and restored afterwards.

CREATE TABLE _release_indexers AS
SELECT id, indexer_id FROM releases WHERE indexer_id IS NOT NULL;

CREATE TABLE indexers_new (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    name           TEXT    NOT NULL,
    kind           TEXT    NOT NULL CHECK (kind IN ('torznab', 'cardigann')),
    url            TEXT    NOT NULL DEFAULT '',  -- Torznab feed, or chosen address of a site
    api_key_ref    TEXT,                         -- Windows Credential Manager entry (Torznab key)
    categories     TEXT    NOT NULL DEFAULT '[4050]',
    priority       INTEGER NOT NULL DEFAULT 25,
    enabled        INTEGER NOT NULL DEFAULT 1,
    trusted        INTEGER NOT NULL DEFAULT 0,
    source         TEXT    NOT NULL DEFAULT 'manual'
                   CHECK (source IN ('manual', 'catalog', 'custom', 'prowlarr')),
    external_id    INTEGER,                      -- identifier inside Prowlarr (imported in 0.1)
    definition_id  TEXT,                         -- catalog definition of a Cardigann indexer
    settings       TEXT    NOT NULL DEFAULT '{}',-- non-secret settings of the definition (JSON)
    secret_fields  TEXT    NOT NULL DEFAULT '[]',-- settings kept in the Credential Manager (JSON)
    private        INTEGER NOT NULL DEFAULT 0,   -- Torznab feed of a private tracker
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL
);

INSERT INTO indexers_new (id, name, kind, url, api_key_ref, categories, priority, enabled,
                          trusted, source, external_id, created_at, updated_at)
SELECT id, name, kind, url, api_key_ref, categories, priority, enabled, trusted, source,
       external_id, created_at, updated_at
FROM indexers;

DROP TABLE indexers;

ALTER TABLE indexers_new RENAME TO indexers;

CREATE UNIQUE INDEX idx_indexers_prowlarr ON indexers (source, external_id) WHERE source = 'prowlarr';

UPDATE releases
SET indexer_id = (SELECT r.indexer_id FROM _release_indexers r WHERE r.id = releases.id)
WHERE id IN (SELECT id FROM _release_indexers);

DROP TABLE _release_indexers;
