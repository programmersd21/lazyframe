# changelog

notable user-facing changes are recorded here. versions follow the [Semantic Versioning](https://semver.org/) format.

## [1.4.1] - 2026-12-23

### fixed

- macOS release binaries are cross-built on Linux with zig as the linker: github's hosted macOS runner pool has been badly backlogged, so jobs could sit queued indefinitely. the resulting binaries are standard Mach-O for intel and apple silicon.
- `arboard` is no longer compiled for macOS (it pulls in apple frameworks a linux cross-build cannot link). macos already preferred `pbcopy`, which remains the only clipboard backend there; linux and windows behaviour is unchanged.

## [1.4.0] - 2026-12-23

### added

- multi-segment trimming on the timeline: `a` saves the current range as a segment, `A` writes edits back into the selected segment, `,`/`.` pick segments, `<`/`>` reorder, `X` removes, and `C` toggles between separate `*_partNN` exports and one concatenated file. segments are stored as integer milliseconds, kept in user order, and overlaps are rejected instead of silently merged.
- accurate trim mode (`fx` tab, `trim mode` row) that re-encodes video and audio so cuts land on the requested frame rather than the nearest keyframe; the default fast mode keeps stream-copy behaviour.
- subtitle passthrough: compatible subtitle streams are stream-copied into mkv/mp4/mov/webm outputs (toggle on the `fx` tab); streams the container cannot hold are dropped with a plan note instead of failing the render.
- saved export profiles: platform presets (youtube, youtube shorts/4k/1440p/720p, instagram reels/stories/feed/portrait, tiktok, facebook reels, linkedin, x/twitter), resolution caps (480p through 2160p), discord/whatsapp/email size presets, gif, audio, archive, web, and lossless, plus user profiles persisted under `[[profiles]]` in the config file. the `fx` tab applies them with h/l; `Space` opens a scrollable profile picker with per-profile details; `P` saves the current settings as a profile, `R` renames, `D` duplicates, `X` deletes, and `W`/`U` export/import profile files. profiles do not store trim points or segments.
- aspect handling for exact target sizes: fit (letterbox) or fill (center-crop), never stretch. the planner states the source→target aspect change, which policy applies, and warns when a target upscales beyond the source.
- renders are verified with ffprobe (streams present, duration at least 50ms) before being installed, so an empty, streamless, or single-frame ffmpeg output can never replace a real file.
- video transforms on the `fx` tab: 90°/180° rotation, horizontal/vertical flips, and reset by cycling back to none. transforms force a re-encode because stream copy cannot rotate pixels.
- audio loudness normalization (single-pass `-16 LUFS`) on the audio tab, alongside the existing gain and fades.
- optional timeline filmstrip (`f` in the timeline): eight evenly spaced thumbnails decoded by one background worker into a bounded cache, without blocking the ui.

### fixed

- segment renders install outputs only after every part succeeds, and concatenated jobs clean up their part files and list file on success, failure, and cancellation alike.
- a filmstrip sample whose decode never answers (corrupt input) no longer stalls the strip; it is marked failed for that enable instead of retrying forever.
- rotation and flip changes now update the preview, playback, frame grabs, and filmstrip immediately (previously export-only); the preview pane shows an active-transform indicator, and the `fx` settings tab is grouped into trim / transform / output / profile sections like the other tabs.
- confirmed overwrites now actually replace the destination: previously the prompt accepted `y` and the install step then failed with "output already exists". replacement is transactional now: the old file is renamed to a backup, the new one linked into place, and the backup restored if anything fails, so an overwrite can never lose the previous output.
- multi-file installs roll back as a unit: if the third segment file cannot be installed, the first two are removed again instead of leaving a mixed set.
- temporary-file cleanup after a successful install is best-effort and no longer reports the render as failed when the output is already on disk.
- a rollback that cannot fully undo an install now reports each failure (including where the previous output is preserved) instead of silently leaving it stranded under a hidden backup name; backup paths are collision-safe.
- sub-frame renders (a trim that missed every frame) are rejected before install instead of opening as a black file in players.

### verification

- Linux x86_64 (Rust 1.100.1, FFmpeg/ffprobe n9.1): `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings`, all 109 tests, and `cargo build --release` pass.
- real-FFmpeg fixtures cover separate and concatenated segment exports (duration and stream checks via ffprobe), accurate-vs-copy trim start frame (red/blue fixture with a single keyframe), rotation dimension swap, subtitle passthrough into mkv, non-black transformed/gif/two-pass outputs, preview rotation, and rejection of empty, single-frame, and unconfirmed-overwrite renders.
- exported fx variants (rotation, fit/fill, two-pass, concat, 10-bit, HEVC, VFR sources) were played with VLC 3 and decoded without errors.
- macOS and Windows runtime behaviour remains unverified beyond CI builds.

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
[1.4.0]: https://github.com/programmersd21/lazyframe/releases/tag/v1.4.0
[1.4.1]: https://github.com/programmersd21/lazyframe/releases/tag/v1.4.1
