# librqbit-tracker-comms, modified copy

Copy of [`librqbit-tracker-comms`](https://crates.io/crates/librqbit-tracker-comms) 9.1.0
(Apache-2.0, see `LICENSE`), the part of `librqbit` that talks to the trackers. `Cargo.toml`
of the repository puts it in place of the published crate (`[patch.crates-io]`).

`librqbit` only keeps the peers of the answer of a tracker. This copy also keeps what
GameDweller shows: the seeds and the other peers announced, and the last error.

Changes:

- `src/reports.rs` is new;
- `src/tracker_comms.rs` fills the reports; its requests are not changed;
- `src/tracker_comms_http.rs`: a count missing from an answer is unknown instead of 0;
- `src/tracker_comms_udp.rs`: the counts are read (attributes only);
- the test that needs a recorded answer is left out with its file.

When `librqbit` is updated, copy the same version of the crate here and apply these changes
again: the build fails while the versions differ, since `gd-torrent` uses the reports.
