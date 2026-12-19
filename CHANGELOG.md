# changelog

notable user-facing changes are recorded here. versions follow the [Semantic Versioning](https://semver.org/) format.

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
