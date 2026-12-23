# changelog

notable user-facing changes are recorded here. versions follow the [Semantic Versioning](https://semver.org/) format.

## [1.3.0] - 2026-12-23

### fixed

- isolated two-pass encoding statistics in a unique directory for each render, preventing simultaneous renders in one application from sharing or deleting each other's pass logs.
- report and stop cleanly when the exclusive two-pass work directory cannot be created.
- inventory audio and subtitle streams and let users select the audio track exported by FFmpeg.
- ensure render cancellation and drop use one child-process reaper, avoiding a shutdown wait race.
- resolve default configuration paths using Linux XDG, macOS Application Support, or Windows APPDATA conventions.
- report render progress pipe errors as failures and clean up their temporary outputs.
- preserve the existing public `build_commands` API while adding app-level audio-track selection.
- keep subtitle streams explicitly omitted from renders; subtitle preservation remains deferred until supported codecs and timing cases have broader coverage.

### verification

- Linux x86_64: `cargo fmt --all -- --check`, strict Clippy, all 68 tests, and `cargo build --release` passed with Rust 1.100.1 and FFmpeg/ffprobe n9.1.
- real FFmpeg tests verified selection of the second audio stream by its distinct language tag; macOS and Windows builds and runtime remain unverified.

## [1.2.0] - 2026-12-19

### changed

- clarified which video settings apply during stream copy and improved settings-pane spacing.
- added a scrollable command inspector opened with `v`, including clipboard copying with `y`.
- separated application state, input, editing, playback, and render coordination into focused modules.

### fixed

- audio playback uses supported ffplay options and reports playback failures instead of silently exiting.
- preview playback is capped at 8 fps and 640 pixels wide to keep Kitty and other image terminals responsive during playback.
- gif renders map only the palette-filter output, avoiding a duplicate video stream rejected by the gif muxer.
- media probing marks variable-frame-rate inputs by comparing average and nominal frame rates.

### tests

- added real FFmpeg integration fixtures for rotated video, variable frame rate, audio-only conversion, gif export, two-pass encoding, and landscape, portrait, and square inputs.

## [1.1.0] - 2026-12-19

### reliability

- theme changes are saved with atomic replacement and invalid or unreadable configuration files are preserved.
- preview, playback, render, keyframe, and waveform workers stop and join during shutdown; keyframe output is streamed into a bounded index.
- waveform results are only returned after successful ffmpeg completion.
- frame grabs report their actual ffmpeg result and do not overwrite an existing image.
- ffmpeg subprocesses explicitly disable stdin interaction; non-finite edit and bitrate settings are rejected.
- render finalization preserves a completed output if temporary-file cleanup fails.

### verification

- verified locally on linux x86_64 with rust 1.100.1, ffmpeg n9.1, and ffprobe n9.1.
- `cargo fmt --all -- --check`, strict Clippy, and all 46 tests passed on Linux x86_64.
- FFmpeg integration tests verified rendered codec, resolution, stream presence, duration, failure cleanup, cancellation, and preservation of existing files using generated fixtures.
- release cross-target builds and hosted workflow execution remain unverified locally.
- ai assistance drafted portions of the reliability fixes, tests, and release documentation; the changes were checked against the code paths and verified with the commands and real media tests above.

## [1.0.0] - 2026-12-19

initial release.

### features

- trim, crop, scale, frame-rate, target-size, audio, and gif export workflows.
- ffmpeg command preview, progress reporting, cancellation, and stderr details on failure.
- frame preview, timeline scrubbing, keyframe markers, waveform, and audio playback.
- undo/redo, mouse support, configurable themes, and toml configuration.
- cli options for printing commands, disabling previews, and selecting a config file.

### verification

- verified on linux x86_64 with rust 1.100.1 and ffmpeg n9.1.
- ai assistance contributed drafts of the initial crate layout, modules, ui, tests, and documentation. the maintainer reviewed the release artifacts and verified the listed checks.

[1.0.0]: https://github.com/programmersd21/lazyframe/releases/tag/v1.0.0
[1.1.0]: https://github.com/programmersd21/lazyframe/releases/tag/v1.1.0
[1.2.0]: https://github.com/programmersd21/lazyframe/releases/tag/v1.2.0
[1.3.0]: https://github.com/programmersd21/lazyframe/releases/tag/v1.3.0
