# design decisions

this is a short record of implementation choices that affect future changes.

- **no async runtime:** dedicated worker threads and a condition variable handle preview, media scans, and rendering without adding an async runtime to the binary.
- **ratatui and image protocol support:** `ratatui` provides the terminal ui. `ratatui-image` is built without its default features to avoid pulling in optional dynamic image dependencies.
- **minimum supported rust:** `Cargo.toml` declares rust 1.90.0 to match the image-quantization dependencies in the locked graph.
- **library crate plus binary:** `src/lib.rs` makes modules available to integration tests while `src/main.rs` remains the cli entry point.
- **application responsibilities:** app state, input dispatch, playback, render-job coordination, and editing operations live in focused `src/app/` modules; the root module owns shared orchestration.
- **shared crossterm version:** crossterm is imported through ratatui's re-export to keep the terminal backend version aligned.
- **playback stream:** playback decodes a continuous raw-video stream in the background instead of spawning ffmpeg once per frame.
- **linux clipboard fallback:** platform clipboard support is attempted through `arboard`; command-line clipboard utilities may be used where available.
- **configuration persistence:** theme changes use a same-directory temporary file and atomic rename. invalid existing TOML is left untouched and surfaced to the user.
- **worker shutdown:** preview, playback, keyframe, waveform, filmstrip, and render workers are owned by handles that stop or kill active children and join on shutdown; ffmpeg workers receive explicit non-interactive stdin settings.
- **segment model:** saved ranges are integer milliseconds in user order (not sorted, so reorder is meaningful); overlapping ranges are rejected at edit time and again when a render is built. export order follows the list.
- **concat by construction:** concatenated segments are rendered as part files with identical settings first and joined with the concat demuxer afterwards, instead of one giant filter graph. matching codec parameters come from building every part the same way.
- **filmstrip bounds:** eight fixed samples, one latest-wins decode at a time, capped cache, and a per-enable failure mark so one undecodable sample cannot stall the strip.
- **profiles exclude trims:** export profiles snapshot encoding settings only. trim points and segments belong to the current file and are never stored in a profile.

revisit these decisions when dependencies or platform support change, and keep this page aligned with the actual implementation.
