# changelog

notable user-facing changes are recorded here. versions follow the [Semantic Versioning](https://semver.org/) format.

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
