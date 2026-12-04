# Contributing

Thanks for your interest in GameDweller! This guide describes the Git workflow and the
quality rules every change follows.

## Branches

| Branch | Role |
|---|---|
| `main` | Latest stable code. Protected: no direct push, merge through a pull request with a green CI. |
| `feature/<topic>` | All work happens here (e.g. `feature/qbittorrent-connector`). Created from `main`, merged into `main` by pull request. |
| `release/<version>` | Created **from `main`** to publish a version (e.g. `release/0.3.2`). Creating it starts the release pipeline. |

## Commits

- [Conventional Commits](https://www.conventionalcommits.org/) in English:
  `feat:`, `fix:`, `refactor:`, `docs:`, `ci:`, `test:`, `chore:`.
- Code, comments and technical documentation are written in English. User-facing texts go
  through `src/lib/i18n/fr.json` and `src/lib/i18n/en.json` (both must define the same
  keys — a unit test checks it).
- Update `CHANGELOG.md` (section `Unreleased`) in every pull request.

## Quality rules

- `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`, `pnpm check`, `pnpm lint` and
  `pnpm test` must pass (the CI runs them on `windows-latest`).
- No `unwrap()` or `expect()` outside tests; typed errors with clear messages.
- No secret in files, logs or the database.
- No downloaded file is ever executed on the real machine without an explicit user action.
- Every outgoing network request has a timeout and a fallback.
- The interface never blocks: long operations are asynchronous.
- Business logic is tested in the crates. The release name parser and the security rule
  engine have dedicated test suites: add a test case with every change.

## Releasing

See [releasing.md](releasing.md).
