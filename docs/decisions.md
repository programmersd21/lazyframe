# design decisions

this is a short record of implementation choices that affect future changes.

- **no async runtime:** dedicated worker threads and a condition variable handle preview, media scans, and rendering without adding an async runtime to the binary.
- **ratatui and image protocol support:** `ratatui` provides the terminal ui. `ratatui-image` is built without its default features to avoid pulling in optional dynamic image dependencies.
- **minimum supported rust:** `Cargo.toml` declares rust 1.90.0 to match the image-quantization dependencies in the locked graph.
- **library crate plus binary:** `src/lib.rs` makes modules available to integration tests while `src/main.rs` remains the cli entry point.
- **application responsibilities:** app state, input dispatch, playback, render-job coordination, and editing operations live in focused `src/app/` modules; the root module owns shared orchestration.
- **shared crossterm version:** crossterm is imported through ratatui's re-export to keep the terminal backend version aligned.
- **playback stream:** playback decodes a continuous raw-video stream in the background instead of spawning ffmpeg once per frame.
- **clipboard backends:** external helpers are tried first (`pbcopy` on macOS, `wl-copy`/`xclip`/`xsel` on Linux), with `arboard` as the fallback on non-macOS targets. `arboard` is intentionally not a dependency on darwin: it links apple frameworks, and macOS releases are cross-built on Linux with zig, which cannot provide them.
- **macOS release builds:** cross-compiled on Linux with `cargo-zigbuild` instead of using GitHub's hosted macOS runners, whose queue has been unreliable. CI still has no macOS runner; darwin binaries are compile-verified by the release workflow itself.
- **configuration persistence:** theme changes use a same-directory temporary file and atomic rename. invalid existing TOML is left untouched and surfaced to the user.
- **worker shutdown:** preview, playback, keyframe, waveform, filmstrip, and render workers are owned by handles that stop or kill active children and join on shutdown; ffmpeg workers receive explicit non-interactive stdin settings.
- **segment model:** saved ranges are integer milliseconds in user order (not sorted, so reorder is meaningful); overlapping ranges are rejected at edit time and again when a render is built. export order follows the list.
- **concat by construction:** concatenated segments are rendered as part files with identical settings first and joined with the concat demuxer afterwards, instead of one giant filter graph. matching codec parameters come from building every part the same way.
- **filmstrip bounds:** eight fixed samples, one latest-wins decode at a time, capped cache, and a per-enable failure mark so one undecodable sample cannot stall the strip.
- **profiles exclude trims:** export profiles snapshot encoding settings only. trim points and segments belong to the current file and are never stored in a profile.
- **preview transforms:** rotation/flip filters are constructed once in `plan::transform_filters` and shared by export, paused preview, playback, frame grabs, and the filmstrip. the frame cache key includes the transform, and changing rotation/flip clears filmstrip state and re-requests the preview immediately, so the picture can never lag one edit behind the settings.
- **never stretch:** exact target sizes are a bounding box with an explicit fit (pad) or fill (crop) policy; there is no stretch option at all. platform profiles are ordinary editable profiles, not hardcoded platform behavior, and the planner always states which aspect choice is in effect.
- **verify before install:** rendered temps are ffprobed for streams and duration before the atomic install step. an ffmpeg exit code alone is not proof that usable media came out.

revisit these decisions when dependencies or platform support change, and keep this page aligned with the actual implementation.
