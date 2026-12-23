<div align="center">
  <p><img src="assets/lazyframe-wordmark.png" alt="lazyframe" width="440"></p>
  <p><img src="assets/demo.png" alt="lazyframe terminal interface" width="900"></p>
  <p>
    <a href="https://github.com/programmersd21/lazyframe/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/programmersd21/lazyframe/ci.yml?style=for-the-badge&amp;label=ci&amp;labelColor=000&amp;color=555&amp;logo=githubactions&amp;logoColor=fff" alt="CI status"></a>
    <a href="https://github.com/programmersd21/lazyframe/releases/latest"><img src="https://img.shields.io/github/v/release/programmersd21/lazyframe?style=for-the-badge&amp;label=release&amp;labelColor=000&amp;color=555&amp;logo=github&amp;logoColor=fff" alt="Latest release"></a>
    <a href="https://aur.archlinux.org/packages/lazyframe-bin"><img src="https://img.shields.io/aur/version/lazyframe-bin?style=for-the-badge&amp;label=aur&amp;labelColor=000&amp;color=555&amp;logo=archlinux&amp;logoColor=fff" alt="AUR version"></a>
    <a href="https://github.com/programmersd21/lazyframe"><img src="https://img.shields.io/github/stars/programmersd21/lazyframe?style=for-the-badge&amp;label=stars&amp;labelColor=000&amp;color=555&amp;logo=github&amp;logoColor=fff" alt="GitHub stars"></a>
    <a href="https://github.com/programmersd21/lazyframe/releases"><img src="https://img.shields.io/github/downloads/programmersd21/lazyframe/total?style=for-the-badge&amp;label=downloads&amp;labelColor=000&amp;color=555&amp;logo=github&amp;logoColor=fff" alt="GitHub release downloads"></a>
    <a href="https://github.com/programmersd21/lazyframe"><img src="https://img.shields.io/github/forks/programmersd21/lazyframe?style=for-the-badge&amp;label=forks&amp;labelColor=000&amp;color=555&amp;logo=github&amp;logoColor=fff" alt="GitHub forks"></a>
    <a href="LICENSE"><img src="https://img.shields.io/github/license/programmersd21/lazyframe?style=for-the-badge&amp;label=license&amp;labelColor=000&amp;color=555&amp;logo=github&amp;logoColor=fff" alt="MIT license"></a>
    <a href="https://ratatui.rs/"><img src="https://img.shields.io/badge/Ratatui-555?logo=ratatui&amp;logoColor=fff&amp;style=for-the-badge&amp;labelColor=000" alt="Built with Ratatui"></a>
    <a href="https://ffmpeg.org/"><img src="https://img.shields.io/badge/FFmpeg-555?logo=ffmpeg&amp;logoColor=fff&amp;style=for-the-badge&amp;labelColor=000" alt="Powered by FFmpeg"></a>
    <img src="https://img.shields.io/badge/Rust-1.90%2B-000?logo=rust&amp;logoColor=fff&amp;style=for-the-badge&amp;labelColor=000&amp;color=555" alt="Rust 1.90 or newer">
  </p>
</div>

<p align="center"><strong>a terminal video editor for everyday ffmpeg tasks.</strong><br>trim clips, crop and resize video, target a file size, export gifs, adjust audio, and inspect the exact ffmpeg command before rendering.</p>

## features

- fast stream-copy trims when the selected edits and output format allow it, plus an accurate re-encode trim mode for frame-exact cuts.
- multi-segment trimming: save several ranges on the timeline and export them as separate files or one concatenated file.
- crop, scale, frame-rate, audio, target-size, rotation/flip, and subtitle-passthrough controls.
- saved export profiles (built-in and your own, importable/exportable as toml), audio gain/fades/loudness normalization, and an optional timeline filmstrip.
- gif export with palette generation for cleaner colors.
- live preview, timeline scrubbing, waveform, audio-track selection, and render progress.
- a single-line command preview and scrollable full-command inspector with clipboard copy, plus undo/redo and configurable themes.
- local processing through ffmpeg; no network access or telemetry.
- render output is written to a temporary sibling file and installed only after ffmpeg succeeds. existing destinations are never silently replaced.

## requirements

- ffmpeg 4.4 or newer, with both `ffmpeg` and `ffprobe` on `PATH`. hardware encoder availability depends on the local ffmpeg build and device drivers; successful capability detection does not guarantee a particular device will encode successfully.
- rust 1.90 or newer when building from source.
- a terminal that supports unicode. kitty graphics, sixel, and iterm2 image protocols improve preview detail but are optional. other terminals use a half-block preview. you can force it with `ui.image_protocol = "halfblock"` in your config.
- mouse input uses the standard xterm mouse-reporting protocol supported by terminals such as kitty, alacritty, and foot. when running inside tmux, enable mouse reporting with `set -g mouse on`; keyboard shortcuts remain available without mouse support.

you do **not** need a kitty terminal to use lazyframe. windows terminal can use the half-block preview with a compatible ffmpeg installation.

## install

install with cargo to download and build lazyframe from crates.io, so you can install it without manually downloading a release archive:

```sh
cargo install lazyframe
```

install the prebuilt package on arch linux with an aur helper:

```sh
paru -S lazyframe-bin
```

prebuilt binaries are also available from [github releases](https://github.com/programmersd21/lazyframe/releases). choose the archive for your operating system and cpu if you prefer not to build with cargo. release archives contain the binary, this readme, and the mit license. ffmpeg is a separate dependency and is not bundled.

## quick start

```sh
lazyframe path/to/video.mp4
```

use `1`, `2`, or `3` to focus the preview, settings, or timeline. press `?` in the app for the full keymap.

common tasks:

1. **target a file size:** focus settings, press `d` to cycle the discord, whatsapp, and email presets, then press `Enter` to render.
2. **trim without re-encoding:** seek to the in-point and press `i`; seek to the out-point and press `o`; review the stream-copy indicator and press `Enter`.
3. **export a gif:** focus settings, select the gif container, adjust frame rate or scale if needed, then render.
4. **crop:** focus preview, press `c` to enable cropping, and use `r` to cycle aspect ratios. use `h/j/k/l` to move the crop and `H/J/K/L` to resize it.

## the workspace

### preview

view the current frame, inspect media details, and adjust the crop area.

![preview pane](assets/preview-pane.png)

### settings

choose output format, video and audio options, and rendering settings.

![settings pane](assets/settings-pane.png)

### timeline

scrub through the media, inspect its waveform, and set trim points.

![timeline pane](assets/timeline-pane.png)

## tips and tricks

- on the audio settings tab, select the `track` row and use `h`/`l` to choose the default or another detected audio stream.
- press `?` in the app to see the complete, context-aware keyboard reference.
- use `1`, `2`, and `3` to jump straight to preview, settings, and timeline; `Tab` also cycles focus.
- for precise trimming, seek to each boundary and press `i` for the in-point and `o` for the out-point. use `I` and `O` to reset them.
- enable keyframe snapping with `s` in the timeline when you want to land on nearby keyframes.
- press `v` to inspect the complete wrapped FFmpeg command; press `y` there to copy it. `--print-cmd` prints the command without opening the editor.
- if detailed terminal image graphics are unavailable, set `ui.image_protocol = "halfblock"` in the config for a compatible preview.

## command-line options

```text
lazyframe [options] <file>

--print-cmd    print the resolved ffmpeg command(s) and exit
--no-preview   disable frame preview and waveform
--config <p>   use a specific config file
-h, --help     show help
-V, --version  show version
```

`--print-cmd` prints commands for inspection; it does not render the output.

## configuration

the optional configuration file is read from `$XDG_CONFIG_HOME/lazyframe/config.toml` or `~/.config/lazyframe/config.toml`. see the [example config](docs/config.example.toml) for available settings.

## documentation

- [keybindings](docs/keybindings.md)
- [ffmpeg implementation notes](docs/ffmpeg-notes.md)
- [design decisions](docs/decisions.md)
- [changelog](CHANGELOG.md)
- [contributing](CONTRIBUTING.md)
- [security policy](SECURITY.md)
- [code of conduct](CODE_OF_CONDUCT.md)
- [support](SUPPORT.md)
- [ai assistance policy](AI_POLICY.md)

## scope

lazyframe focuses on single-file, everyday conversions and edits. subtitle streams that the output container can stream-copy (for example subrip into mkv, mov_text into mp4) are carried through; others are dropped with a note on the plan. it does not currently support subtitle editing or conversion, batch queues, multi-track timelines, custom filter chains, or automatic updates. the in-app preview does not apply rotation/flips; those transforms are applied at export time.

## license

lazyframe is distributed under the [mit license](LICENSE).
