# Contributing

Bug reports, missing-feature reports and pull requests are welcome. The issue forms ask for the few things that make a
report useful; the most useful one is the output of `gravesnip.exe --diagnose`.

## What can and cannot go in

gravesnip is an independent rewrite. It must not contain anything that belongs to Microsoft:

- no code, decompiled or otherwise, from Snipping Tool or other Windows components;
- no icons, images, sounds or fonts from them. Icons come from the Segoe Fluent Icons font that Windows already has,
  loaded at runtime;
- no XAML, XBF or string tables from them. UI text is written by hand in `crates/gravesnip/src/strings.rs` to match
  the original's wording.

Studying how the original behaves is fine, and so is using a debugger or a disassembler to understand it. Keep that
material out of the repository (`re/` is in `.gitignore` for this).

No telemetry. The only network requests are the ones the original makes for the same features, and the daily update
check against GitHub releases.

## Building and testing

See "Building from source" in the README. Before opening a pull request:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Tests that start gravesnip must not show anything on the screen of the person running them.
`tests/harness/run-hidden.ps1` runs a command on a hidden desktop; `GRAVESNIP_TEST_QUIET=1` keeps a test copy away
from your real settings, registry and default apps.

Changes to user-facing behaviour should update `docs/feature-matrix.md`, and a decision that someone might later
question goes in `docs/decisions/`.

## AI tools

AI-written contributions are welcome. The pull request template asks you to say whether AI tools were used and whether a person ran the
result. A change that nobody has run on a real Windows PC may still be useful, but it will be tested before merging.
