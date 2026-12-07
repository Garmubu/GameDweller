-- Verdict "incomplete" of the isolated tests (0.2.3): the game was not run during the
-- test. SQLite cannot change a CHECK constraint: the table is rebuilt with its data.
CREATE TABLE security_reports_new (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    download_id  INTEGER NOT NULL REFERENCES downloads (id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('static', 'sandbox')),
    mode         TEXT,
    verdict      TEXT    NOT NULL
        CHECK (verdict IN ('running', 'malicious', 'suspicious', 'nothing_detected',
                           'incomplete', 'error')),
    started_at   INTEGER NOT NULL,
    finished_at  INTEGER,
    detections   TEXT    NOT NULL DEFAULT '[]',
    report       TEXT    NOT NULL DEFAULT '{}'
);

INSERT INTO security_reports_new
    (id, download_id, kind, mode, verdict, started_at, finished_at, detections, report)
SELECT id, download_id, kind, mode, verdict, started_at, finished_at, detections, report
FROM security_reports;

DROP TABLE security_reports;
ALTER TABLE security_reports_new RENAME TO security_reports;
CREATE INDEX idx_security_reports_download ON security_reports (download_id);
