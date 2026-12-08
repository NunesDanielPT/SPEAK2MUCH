# Contributing to SPEAK2MUCH

Thanks for helping out! A few ground rules keep the project easy to work on.

## Development

```bash
cargo test --workspace            # all tests (server end-to-end test included)
cargo run -p speak2much-server    # run a local server on port 9987
cargo run -p speak2much           # run the client (Windows is the main target)
```

- Code, comments, commit messages and docs are written in **English**.
- Keep the client light: anything heavy (images, permissions, history) belongs on the server.
- Run `cargo fmt` before opening a pull request.

## Translations

The client uses gettext-style translations: the English text in the code *is* the key.

1. Copy `client/locales/pt.json` to `client/locales/<code>.json` (for example `es.json`).
2. Translate every value. Keep `{}` placeholders; use `{0}`, `{1}`… if your language needs a different order.
3. Add your language to `LOCALES` in `client/src/i18n.rs`.
4. Run `cargo test -p speak2much` — a test checks that placeholders match.

Missing entries fall back to English, so partial translations are fine.

## Releases

Bump `version` in the root `Cargo.toml` and push to `main`. CI builds the Windows installer,
publishes the Docker image to `ghcr.io/<owner>/speak2much-server` and creates the `vX.Y.Z`
release. Clients built by CI check that repository's releases for updates.
