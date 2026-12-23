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

<p align="center"><strong>a terminal video editor for everyday ffmpeg tasks.</strong><br>trim precisely or instantly, cut many segments at once, resize, rotate, fix the audio, keep your subtitles — then read the exact ffmpeg command before anything renders.</p>

lazyframe is a single-binary, keyboard-first tui built on ratatui and ffmpeg. it does the everyday jobs — clipping a moment for chat, shrinking a phone video, pulling clean audio, exporting a gif — without a heavyweight desktop editor, a project file, or a network connection. every render is planned in the open: the command line is visible in the ui before you press enter, output lands in a temporary sibling file first, and an existing file is never silently replaced.

## features

**trimming, two honest speeds**

- fast mode stream-copies when the container allows it: near-instant, lossless, but cuts land on keyframes.
- accurate mode re-encodes so the out-point lands on the requested frame, not the nearest keyframe.
- multi-segment trimming: save several ranges on the timeline and export them as separate files or one concatenated file, in the order you arranged them.

**picture**

- crop with aspect presets, scale by height/width/exact size, frame-rate conversion.
- rotation (90° cw/ccw, 180°) and horizontal/vertical flips — applied live in preview, playback, frame grabs, filmstrip, and export, identically.
- gif export with a two-step palette chain for clean colors instead of 256-color soup.
- target a file size (discord/whatsapp/email presets included) with one-pass hardware or two-pass software bitrate control.

**sound and subtitles**

- pick the audio track, set bitrate, gain, fade-in/out, or single-pass loudness normalization (-16 LUFS).
- subtitle streams the container can stream-copy (subrip into mkv, mov_text into mp4, webvtt into webm) are carried through; the rest are dropped with a note, never silently converted.

**profiles**

- platform presets: youtube, youtube shorts/4k/1440p/720p, instagram reels/stories/feed/portrait, tiktok, facebook reels, linkedin, x/twitter.
- utility presets: resolution caps (480p–2160p), discord/whatsapp/email size limits, gif, audio, archive, web, lossless.
- aspect handling is explicit: fit letterboxes, fill center-crops, and lazyframe never stretches footage. the planner tells you the aspect change and policy before you render.
- `Space` opens the profile picker with details for each entry; save your own with `P`, rename with `R`, duplicate with `D`, delete with `X`; export/import files with `W`/`U`. profiles store encoding settings only — never trim points — and persist in your config file.

**workflow and safety**

- live preview with crop overlay, timeline scrubbing with waveform and optional filmstrip thumbnails, audio-track selection, and weighted render progress.
- the full ffmpeg command is one key away (`v`), copyable with `y`, and available without the ui via `--print-cmd`.
- renders write to a hidden temporary sibling and install only on success; cancellation, failure, and overwrite checks are explicit.
- undo/redo (`u` / `Ctrl+R`) across settings, segments, and profile applies; themes persist atomically.

## requirements

- **ffmpeg 4.4 or newer**, with both `ffmpeg` and `ffprobe` on `PATH`. hardware encoder availability depends on your ffmpeg build and drivers; detection never promises a device will encode successfully.
- **rust 1.90 or newer** when building from source.
- a unicode-capable terminal. kitty graphics, sixel, and iterm2 protocols give a detailed preview; every other terminal gets a half-block preview. force it with `ui.image_protocol = "halfblock"`.
- mouse reporting is optional (xterm protocol; in tmux use `set -g mouse on`). every action is on the keyboard.

you do **not** need a kitty terminal. windows terminal with the half-block preview and a compatible ffmpeg works fine.

## install

```sh
cargo install lazyframe          # from crates.io
paru -S lazyframe-bin            # arch linux, via the aur
```

prebuilt binaries for linux (x86_64, aarch64), macos (intel, apple silicon), and windows are on [github releases](https://github.com/programmersd21/lazyframe/releases), each with `SHA256SUMS`. archives contain the binary, this readme, and the mit license. ffmpeg is a separate dependency and is not bundled.

## quick start

```sh
lazyframe path/to/video.mp4
```

| key | what it does |
|---|---|
| `1` / `2` / `3` | focus preview / settings / timeline (`Tab` cycles) |
| `i` / `o` | set trim in / out at the playhead (`I` / `O` reset) |
| `Enter` | render, `x` cancel, `u` undo, `Ctrl+R` redo |
| `v` | inspect the full ffmpeg command (`y` copies it) |
| `?` | the full, context-aware keymap |

common tasks:

1. **trim without re-encoding:** seek, press `i`, seek, press `o`, press `Enter`. watch for the stream-copy indicator in the settings pane.
2. **frame-exact cut:** settings → `fx` tab → `trim mode: accurate`, then trim as above.
3. **many segments, one file:** timeline — set `i`/`o`, press `a`; repeat per segment. `,`/`.` pick a segment, `A` saves edits into it, `<`/`>` reorder, `C` toggles concat vs separate files. `Enter` renders.
4. **post a short:** settings → `fx` tab → `profile` row → `Space`, pick `youtube shorts` (or tiktok / reels), `Enter`. vertical targets center-crop by default; switch `aspect` to fit if you would rather keep the whole frame with bars.
5. **target a size:** settings, press `d` to cycle discord/whatsapp/email, then `Enter`.
6. **gif:** settings → container `gif`, adjust fps/scale if needed, `Enter`.
7. **crop:** preview, press `c`, `r` cycles aspect ratios, `h/j/k/l` move, `H/J/K/L` resize.
8. **fix rotated phone footage:** settings → `fx` → `rotation`. the preview turns with you; export follows.

## the workspace

### preview

the current frame with crop overlay and media details. rotation and flips apply here live — what you see is what encodes.

![preview pane](assets/preview-pane.png)

### settings

three tabs: `encode` (container, encoder, resolution, target size), `audio` (track, gain, fades, loudnorm), and `fx` (trim mode, segments, transforms, subtitles, profiles) — grouped the same way, with estimates up front.

![settings pane](assets/settings-pane.png)

### timeline

scrub, waveform, keyframe markers, trim edges, and segment status. press `f` for a thumbnail filmstrip.

![timeline pane](assets/timeline-pane.png)

## profiles in your config

user profiles live under `[[profiles]]` in `~/.config/lazyframe/config.toml` and can be shared as standalone files (`W` exports, `U` imports). an exported entry looks like this — copy from an export rather than hand-writing one:

```toml
[[profiles]]
name = "720p"
container = "Mp4"
encoder = "Auto"
scale = { Height = 720 }
# unset options (fps, crop, target size, ...) are simply omitted on export
```

invalid profile files are rejected whole; name collisions import as `name (2)`, `name (3)`, and so on.

## command-line options

```text
lazyframe [options] <file>

--print-cmd    print the resolved ffmpeg command(s) and exit
--no-preview   disable frame preview and waveform
--config <p>   use a specific config file
-h, --help     show help
-V, --version  show version
```

`--print-cmd` is the fastest way to answer "what would lazyframe run?" — include its output in bug reports.

## configuration

optional, merged over defaults; unknown keys warn instead of failing silently. default path: `$XDG_CONFIG_HOME/lazyframe/config.toml` or `~/.config/lazyframe/config.toml` (platform equivalents on macos/windows). see the [example config](docs/config.example.toml).

## documentation

- [keybindings](docs/keybindings.md) — every shortcut, in the app (`?`) and on paper
- [ffmpeg implementation notes](docs/ffmpeg-notes.md) — seeking, two-pass, segments, subtitle rules
- [design decisions](docs/decisions.md) — why the architecture looks the way it does
- [changelog](CHANGELOG.md)
- [contributing](CONTRIBUTING.md) · [support](SUPPORT.md) · [security](SECURITY.md) · [code of conduct](CODE_OF_CONDUCT.md) · [ai assistance policy](AI_POLICY.md)

## scope

lazyframe intentionally stays a single-file, everyday editor. it does not do multi-track timelines, transitions or keyframe animation, subtitle editing/conversion, batch queues, custom filter chains, plugins, accounts, telemetry, or automatic updates. if a feature cannot be answered with "which ffmpeg command does this run?", it probably belongs in a bigger tool — and lazyframe would rather stay small and right.

## license

distributed under the [mit license](LICENSE).
