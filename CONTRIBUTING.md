# contributing

thanks for helping improve lazyframe. the bar is simple: a clear problem, behavior you can explain, and coverage that proves it. small, focused pull requests review fastest.

## setting up

```sh
git clone https://github.com/programmersd21/lazyframe
cd lazyframe
cargo build
./target/debug/lazyframe path/to/video.mp4
```

you need rust 1.90+ and ffmpeg/ffprobe on `PATH` for the integration tests. the library crate (`src/lib.rs`) is what tests link against; `src/main.rs` is only the cli shell.

## how the code is organized

- `src/app/` — ui-facing state and actions: `state.rs` (types), `input.rs` (dispatch), `editing.rs` (settings + profiles), `segments.rs` (segment list + filmstrip), `playback.rs`, `render.rs` (job spawn/tick).
- `src/ffmpeg/` — the pure core: `plan.rs` (domain model + planner, no io), `args.rs` (argv construction), `segments.rs` (multi-part export builders), `probe.rs`, `runner.rs` (background process execution), `hwaccel.rs`, `bitrate.rs`.
- `src/media/` — background workers: preview/playback, filmstrip, keyframe scan, waveform, caches.
- `src/ui/` — ratatui rendering only; no business logic lives here.

keep it that way: planning decisions in `plan.rs`, flags in `args.rs`, processes in `runner.rs`, pixels in `media/`. see [design decisions](docs/decisions.md).

## before opening a pull request

1. check the issue tracker for an existing report or discussion.
2. `cargo fmt --all -- --check`
3. `cargo clippy --all-targets --locked -- -D warnings`
4. `cargo test --locked`
5. for anything touching `src/ffmpeg/` or `src/media/`: run real ffmpeg, verify the output with ffprobe (streams, codec, duration, dimensions), and note the ffmpeg version and what you observed in the pr. argument-looking-right is not verification.
6. docs touched? keep `README.md`, `docs/keybindings.md`, `docs/config.example.toml`, and `CHANGELOG.md` in sync with behavior.
7. yaml changes: parse them locally, and verify release-workflow changes on a test tag or workflow branch first.

## comments and naming

ordinary implementation comments are written in a lowercase first-person maintainer voice: explain *why*, name the invariant, or say what alternative was rejected. one useful comment beats ten that narrate the code. rust identifiers, types, and ffmpeg flags keep their normal casing — the lowercase rule is for prose, not identifiers. public apis get real doc comments.

## tests

- planner/argv decisions: unit tests in `tests/plan_and_args.rs`.
- app behavior: `tests/app_controls.rs` and snapshot tests in `tests/render_snapshots.rs`.
- anything that renders media: real-ffmpeg integration tests in `tests/media_integration.rs`, verifying output with ffprobe rather than exit codes alone.
- never weaken, delete, or skip a test to get green; fix the code or the test's premise, and say which.

do not commit private media, generated outputs, credentials, local config, or `target/` artifacts. keep pull requests reviewable and free of unrelated refactors.

## ai-assisted changes

follow the [ai assistance policy](AI_POLICY.md). the pr author is responsible for understanding, reviewing, testing, and disclosing ai-assisted changes.
