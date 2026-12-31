# Contributing

Bug reports, ideas, new looks and code are all welcome. For anything big, please open an issue first so that nobody works for nothing.

## Set up

Windows 11 and [Rust](https://rustup.rs). Then:

```powershell
cargo build
cargo test --profile quick
```

No graphics card, or a weak one? This runs the pixel tests on the processor, as GitHub does. It is slow.

```powershell
$env:SEGUE_SOFT = 1; cargo test --profile quick
```

## Tests that need more

These are off by default. Quit your own Segue before the ones that use the real screen.

| Command, after `cargo test --profile quick` | What it does |
|---|---|
| `--test window -- --ignored` | drives the Settings window off-screen, 15 s |
| `--test live safety -- --exact --ignored` | graphics failures on a made-up monitor, 35 s |
| `--test live unlock_rules -- --ignored` | when an unlock plays, 25 s |
| `--test live live -- --exact --ignored` | plays on your real screen |
| `--test live lock_picture_comes_back -- --ignored` | changes your real lock screen and puts it back |

A key press or mouse move ends an animation, so leave the PC alone during `live` tests.

## Add a look

Add a line to `src/looks.txt`: style, background, three colours, name. The first line of a style is its default. Never rename an existing look, because favourites are kept by name.

See it without a build:

```powershell
$env:DRAFT = "aurora"; $env:LOOKS = "all"; cargo test --profile quick draft -- --ignored
```

The pictures land in `out\draft`. A new style is one shader in `src/styles`; [ARCHITECTURE.md](ARCHITECTURE.md) has the rules it must follow.

## Rules for changes

- Nobody may lose their wallpaper or lock screen picture. Anything near them needs a test for the way back.
- At rest: nothing drawn, no timers, no processor time.
- Never take the focus, and draw nothing while the PC is locked.
- Settings must work with the keyboard and a screen reader.
- No new dependencies without a good reason. Old settings files must keep working.
- Keep changes small, run `cargo clippy --all-targets`, and write commit messages like `fix: ...` or `feat: ...`.

## Make a release

Versions count up one at a time: 0.1.1, 0.1.2 and so on to 0.1.99, then 0.2.0.

1. Set the version in `Cargo.toml`, run `cargo build`, and add a section to `CHANGELOG.md`.
2. Push a tag such as `v0.1.1`.
3. GitHub builds the installer and checksums into a **draft** release. Try it, then publish it by hand.

`tools\release.ps1 -Unsigned` builds the same files here. It needs [NSIS 3](https://nsis.sourceforge.io).
