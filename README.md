<div align="center">
  <img src="assets/lazyframe-wordmark.svg" alt="lazyframe" width="420">
  <br><br>
  <img src="assets/demo.png" alt="lazyframe terminal interface" width="900">
  <br><br>
  <a href="https://github.com/programmersd21/lazyframe/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/programmersd21/lazyframe/ci.yml?style=for-the-badge&amp;label=CI&amp;labelColor=000000&amp;color=000000" alt="CI"></a>
  <a href="https://github.com/programmersd21/lazyframe/releases/latest"><img src="https://img.shields.io/github/v/release/programmersd21/lazyframe?style=for-the-badge&amp;label=release&amp;labelColor=000000&amp;color=000000" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/programmersd21/lazyframe?style=for-the-badge&amp;label=license&amp;labelColor=000000&amp;color=000000" alt="MIT license"></a>
</div>

**a terminal video editor for everyday ffmpeg tasks.** trim clips, crop and resize video, target a file size, export gifs, adjust audio, and inspect the exact ffmpeg command before rendering.

## features

- fast stream-copy trims when the selected edits and output format allow it.
- crop, scale, frame-rate, audio, and target-size controls.
- gif export with palette generation for cleaner colors.
- live preview, timeline scrubbing, waveform, and render progress.
- command preview and copy, undo/redo, and configurable themes.
- local processing through ffmpeg; no network access or telemetry.

## requirements

- ffmpeg 4.4 or newer, with both `ffmpeg` and `ffprobe` on `PATH`.
- rust 1.90 or newer when building from source.
- a terminal that supports unicode. kitty graphics, sixel, and iterm2 image protocols improve preview detail but are optional. other terminals use a half-block preview. you can force it with `ui.image_protocol = "halfblock"` in your config.
- mouse input uses the standard xterm mouse-reporting protocol supported by terminals such as kitty, alacritty, and foot. when running inside tmux, enable mouse reporting with `set -g mouse on`; keyboard shortcuts remain available without mouse support.

you do **not** need a kitty terminal to use lazyframe. windows terminal can use the half-block preview with a compatible ffmpeg installation.

## install

download the archive for your operating system and cpu from [github releases](https://github.com/programmersd21/lazyframe/releases), or install from source with cargo:

```sh
cargo install --git https://github.com/programmersd21/lazyframe
```

prebuilt archives contain the binary, this readme, and the mit license. ffmpeg is a separate dependency and is not bundled.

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

lazyframe focuses on single-file, everyday conversions and edits. it does not currently support subtitles, batch queues, multi-track editing, custom filter chains, or automatic updates.

## license

lazyframe is distributed under the [mit license](LICENSE).
