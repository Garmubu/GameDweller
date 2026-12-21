//! The cases of cinearr's `crossseed_test.go`.

use super::*;

const FOLDER: &str = "Game.v1.0-GRP";

fn file(path: &str, size: i64) -> SharedFile {
    SharedFile {
        path: path.into(),
        size,
    }
}

fn source() -> Vec<SharedFile> {
    vec![
        file("Game.v1.0-GRP/setup.bin", 4_000_000_000),
        file("Game.v1.0-GRP/Docs/fr.txt", 30_000),
    ]
}

fn under(folder: &str, files: &[(&str, i64)]) -> Vec<SharedFile> {
    files
        .iter()
        .map(|(path, size)| file(&format!("{folder}/{path}"), *size))
        .collect()
}

#[test]
fn only_identical_files_match() {
    let same = [("setup.bin", 4_000_000_000), ("Docs/fr.txt", 30_000)];
    let matched = compare(&source(), &under(FOLDER, &same)).unwrap();
    assert!(!matched.renamed());
    assert!(
        compare(&source(), &under(FOLDER, &[same[1], same[0]])).is_ok(),
        "other order"
    );
    let renamed = compare(&source(), &under("Game 1.0", &same)).unwrap();
    assert!(renamed.renamed());
    let mut padded = under(FOLDER, &same);
    padded.push(file(".pad/12", 12));
    assert!(!compare(&source(), &padded).unwrap().renamed());

    for (case, candidate) in [
        (
            "other size",
            under(
                FOLDER,
                &[("setup.bin", 4_000_000_001), ("Docs/fr.txt", 29_999)],
            ),
        ),
        (
            "other file name",
            under(FOLDER, &[same[0], ("Docs/en.txt", 30_000)]),
        ),
        (
            "one file more",
            under(FOLDER, &[same[0], same[1], ("info.nfo", 0)]),
        ),
        ("single file", vec![file("setup.bin", 4_000_030_000)]),
        (
            "nested otherwise",
            under(FOLDER, &[("Game/setup.bin", 4_000_000_000), same[1]]),
        ),
    ] {
        assert!(compare(&source(), &candidate).is_err(), "{case}");
    }
}

#[test]
fn a_single_file_is_renamed_and_old_padding_ignored() {
    let one = vec![
        file("Game.zip", 700),
        file("_____padding_file_0_if you see this", 300),
    ];
    let matched = compare(&one, &[file("Game (GOG).zip", 700)]).unwrap();
    assert!(matched.renamed());
    assert_eq!(matched.root, "Game (GOG).zip");
    assert_eq!(shared_size(&one), 700);
    assert_eq!(
        links(&one, &[file("Game (GOG).zip", 700)]),
        [("Game (GOG).zip".to_owned(), "Game.zip".to_owned())]
    );
}

#[test]
fn links_follow_the_names_of_the_candidate() {
    let candidate = vec![
        file("Game 1.0/setup.bin", 4_000_000_000),
        file(".pad/1", 1),
        file("Game 1.0/Docs/fr.txt", 30_000),
    ];
    assert_eq!(
        links(&source(), &candidate),
        [
            (
                "Game 1.0/setup.bin".to_owned(),
                "Game.v1.0-GRP/setup.bin".to_owned()
            ),
            (
                "Game 1.0/Docs/fr.txt".to_owned(),
                "Game.v1.0-GRP/Docs/fr.txt".to_owned()
            ),
        ]
    );
}

#[test]
fn requests_to_one_indexer_are_spaced() {
    let mut limiter = Limiter::default();
    let now = Instant::now();
    let spacing = Duration::from_secs(10);
    assert_eq!(limiter.book(1, now, spacing), Duration::ZERO);
    assert_eq!(limiter.book(1, now, spacing), spacing);
    assert_eq!(limiter.book(1, now, spacing), spacing * 2);
    // another indexer does not wait for the first
    assert_eq!(limiter.book(2, now, spacing), Duration::ZERO);
}

#[tokio::test]
async fn searches_are_remembered_and_the_catch_up_is_bounded() {
    let db = Database::in_memory().await.unwrap();
    assert!(!searched_recently(&db, "abc", 1).await.unwrap());
    mark_searched(&db, "abc", 1).await.unwrap();
    assert!(searched_recently(&db, "abc", 1).await.unwrap());
    assert!(!searched_recently(&db, "abc", 2).await.unwrap());
    assert_eq!(take_backfill(&db, "2026-01-01", 30).await.unwrap(), 30);
    assert_eq!(take_backfill(&db, "2026-01-01", 30).await.unwrap(), 20);
    assert_eq!(take_backfill(&db, "2026-01-01", 30).await.unwrap(), 0);
    assert_eq!(take_backfill(&db, "2026-01-02", 30).await.unwrap(), 30);
}
