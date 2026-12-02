# Contributing to egui_markdown

## Get started

1. Clone the repository.
2. Install Rust 1.95 or later, which egui 0.38 requires (`rustup update stable`).
3. Run `cargo check` to verify your setup.
4. Run `cargo run --example showcase` to see the library render every markdown construct that it supports.

## Code style

Read [ARCHITECTURE.md](ARCHITECTURE.md) before you change the layout or the caches.

- All inline comments end with a period.
- Doc comments (`///`) come before `#[allow(...)]` attributes.
- No comment banners or section headers.
- No `.to_string()` inside a formatting macro such as `format!`, `println!`, or `tracing::info!`.
- Keep `use` imports sorted.

## Check a change, and report a bug

`cargo run --example showcase` renders `examples/markdown/showcase.md`, which uses every markdown construct that
the crate renders, with a control for each option of the label. Run it, with and without `--features images`,
to check a change: try the widths, the wrap modes, the code block options and both themes, and play or scrub
the stream with `heal` on. The source pane takes your own markdown.

The sections of the document are numbered. When you report a bug, name the section and the options, for
example: "showcase §13, the fence on the marker line, with `scroll_code_blocks` at a width of 320". When a bug
needs markdown that the showcase does not have, add it to the right section, or add a section at the end, so
that the numbers of the other sections stay the same. `tests/showcase.rs` snapshots each section.

## Before you submit

Run the local CI script:

```sh
./check.sh
```

This runs `cargo fmt --check`, `cargo clippy` for three feature sets, `cargo test` with and without the
default features, `cargo doc`, and a wasm check. CI runs `cargo fmt --check`, `cargo clippy` on the library
only, `cargo doc` and the wasm check on Linux. It runs `cargo test` with and without the default features, and
with the `images` feature, on macOS, because the snapshot tests need a GPU.

## Snapshot tests

The tests in `tests/elements.rs` render each markdown element with
[egui_kittest](https://github.com/emilk/egui/tree/main/crates/egui_kittest) and compare the image with a snapshot in
`tests/snapshots/`. CI runs the snapshot tests on macOS, so the macOS images are the source of truth. On macOS, the
test fails when the difference is more than the `[mac]` threshold in `kittest.toml`. On other systems, the threshold
is larger.

A change to the look of the label changes the snapshots. To update them locally, run:

```sh
UPDATE_SNAPSHOTS=1 cargo test
```

If you do not use macOS, CI can fail on a snapshot that passes locally. Then update your snapshots from the last
CI run of your branch. The script downloads the `test-results` artifact with the `gh` CLI:

```sh
./scripts/update_snapshots_from_ci.sh
```

A comment on each pull request links to [kitdiff](https://rerun-io.github.io/kitdiff/), which shows the snapshot
changes of the pull request.

Git stores the snapshots with [git-lfs](https://git-lfs.com/). Install git-lfs, and then run this command once in
the repository:

```sh
git lfs install
```

`.gitattributes` puts each `.png` file in git-lfs, except the README screenshots. A CI check fails when a `.png`
file is not in git-lfs. If you see an `InvalidSignature` error from a snapshot test,
make sure that git-lfs downloaded the images (`git lfs pull`).

## README screenshots

A test renders the README screenshots in `docs/screenshots/` with wgpu. Run it again after a change to the
look of the label or to `examples/markdown/readme.md`:

```sh
README_SCREENSHOTS=1 cargo test --test readme_screenshots
```

Without `README_SCREENSHOTS`, the test does nothing.

The README screenshots stay in plain git, not in git-lfs, because raw.githubusercontent.com and crates.io do not
serve git-lfs content. `.gitattributes` excludes `docs/screenshots/` from git-lfs.

## Pull request guidelines

- Keep each pull request to a single change.
- Add tests for new parser or layout behavior.
- Update `CHANGELOG.md` under an `[Unreleased]` section.
- Make sure that `./check.sh` passes before you request a review.
