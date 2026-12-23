-- What the torrent client tells of a running download, for the table of the Downloads page.
-- NULL when the client does not tell it, or when the download does not run.

ALTER TABLE downloads ADD COLUMN upload_speed INTEGER;  -- bytes per second
ALTER TABLE downloads ADD COLUMN ratio        REAL;     -- uploaded / downloaded
ALTER TABLE downloads ADD COLUMN seeds        INTEGER;  -- connected, with the whole torrent
ALTER TABLE downloads ADD COLUMN peers        INTEGER;  -- the other ones connected
ALTER TABLE downloads ADD COLUMN swarm_seeds  INTEGER;  -- announced by the trackers
ALTER TABLE downloads ADD COLUMN swarm_peers  INTEGER;
