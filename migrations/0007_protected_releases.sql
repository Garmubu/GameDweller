-- Password-protected releases (0.2.3): label "Protected" on search results and downloads.
-- protection: 'probable' (release name, password note beside an archive) or 'confirmed'
-- (encrypted archive found by the static analysis).
ALTER TABLE releases ADD COLUMN protection TEXT
    CHECK (protection IN ('probable', 'confirmed'));
ALTER TABLE downloads ADD COLUMN protection TEXT
    CHECK (protection IN ('probable', 'confirmed'));
-- Path (inside the download) of the note that gives the password, shown on request.
ALTER TABLE downloads ADD COLUMN password_note TEXT;

-- Releases known to be protected, so that the label is shown as soon as they appear again
-- in a search: same info hash, or same title on the same indexer.
-- source: 'note' (password note in the torrent) or 'archive' (encrypted archive).
CREATE TABLE protected_releases (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    info_hash    TEXT,
    title_key    TEXT    NOT NULL,
    indexer_id   INTEGER REFERENCES indexers (id) ON DELETE SET NULL,
    source       TEXT    NOT NULL CHECK (source IN ('note', 'archive')),
    detected_at  INTEGER NOT NULL
);

CREATE INDEX idx_protected_releases_hash ON protected_releases (info_hash);
CREATE INDEX idx_protected_releases_title ON protected_releases (title_key);

-- Downloads flagged by the former `password_archive` finding (archive and password note
-- only): probably protected. The finding is removed, the note kept.
UPDATE downloads
SET protection = 'probable',
    password_note = (
        SELECT json_extract(value, '$.params.path') FROM json_each(downloads.file_findings)
        WHERE json_extract(value, '$.code') = 'password_archive' LIMIT 1
    ),
    file_findings = (
        SELECT json_group_array(json(value)) FROM json_each(downloads.file_findings)
        WHERE json_extract(value, '$.code') <> 'password_archive'
    )
WHERE CASE WHEN json_valid(file_findings) AND json_type(file_findings) = 'array' THEN EXISTS (
    SELECT 1 FROM json_each(downloads.file_findings)
    WHERE json_extract(value, '$.code') = 'password_archive'
) ELSE 0 END;

UPDATE releases SET protection = 'probable'
WHERE protection IS NULL
  AND id IN (SELECT release_id FROM downloads WHERE protection IS NOT NULL);
