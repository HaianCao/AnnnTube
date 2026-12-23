# Contributing

Issues and pull requests are welcome, in English or Vietnamese.

New sources, themes and languages do not go here: they are extensions, in
[annntube-extensions](https://github.com/HaianCao/annntube-extensions). The app
itself names no site; what is special about one belongs in its extension.

New to the code? [ARCHITECTURE.md](ARCHITECTURE.md) shows which file does what.
For a larger change, open an issue first, so that we agree on it before you
spend the time.

## Setting up

You need Node.js 22.13 or newer, stable Rust, the
[Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) of your system,
and FFmpeg with FFprobe in `PATH`.

```bash
npm install
npm run tauri dev -- --config '{"identifier":"com.annntube.desktop.test"}'
```

In PowerShell, write the quotes inside as `\"`.

The separate identifier keeps your tests away from the library and settings of
an installed AnnnTube.

## Before a pull request

```bash
npm run typecheck
npm run lint
npm test
npm run build
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
```

CI runs the same checks.

- **Size**: keep a commit under about 500 changed lines, each passing the checks.
- **What you see**: a change to the interface comes with a screenshot, in a dark
  and a light theme.
- **Commit titles**: `feat(scope): …`, `fix(scope): …`, `test`, `docs`, `ci`,
  `chore`, then a short body saying why.
- **Comments** are in English and say why, not what the next line does.
- **Texts** shown to users live in `src/i18n.ts`, in both `vi` and `en`. Errors
  from Rust use `err!("key", …)` with an `err.<key>` text. After changing texts,
  run `node scripts/export-locale-reference.mjs` for the language packs.
- **Blocking work** in Rust (files, network, processes) stays off the UI thread,
  and the database lock is not held during it.
- **Downloads** are one video at a time through the queue. There is deliberately
  no "download all".

## Releasing (maintainers)

The website shows the newest published release by itself.

1. Set the version in `package.json`, `src-tauri/Cargo.toml` and
   `src-tauri/tauri.conf.json`, refresh both lock files, and run
   `npm run check-versions`.
2. Move *Unreleased* in `CHANGELOG.md` under the new version.
3. Push the tag `vX.Y.Z`. The workflow tests, builds and makes a draft release.
4. Publish the draft, download its Windows installer, then write and commit
   `update.json` with `scripts/make-update-manifest.mjs` (see its header).
   Pushing it to `main` offers the update to everyone.
