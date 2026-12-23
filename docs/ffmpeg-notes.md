# ffmpeg implementation notes

this page records behavior and failure cases that are easy to miss when changing `src/ffmpeg/` or `src/media/`.

## process output

the render runner reads ffmpeg progress from stdout and drains stderr on a separate thread. if stderr is not drained, its pipe can fill and block the child process. the runner retains the latest 40 stderr lines for failure details.

ffmpeg's `-progress pipe:1` output includes `out_time_us`. the parser prefers that key and treats `out_time_ms` as microseconds only when `out_time_us` is absent.

all ffmpeg worker commands use argument vectors and `-nostdin`; user paths are passed as individual process arguments. waveform data is returned only after stdout is fully drained and ffmpeg exits successfully.

the probe records all stream indices, types, codecs, language/title tags, and default dispositions. exports map the selected audio stream by its zero-based audio ordinal (not the global ffprobe index); an unavailable saved selection falls back to the first track and adds a plan note. subtitle streams the output container can stream-copy (mkv: anything; mp4/mov: mov_text/webvtt; webm: webvtt) are mapped by global index and copied; the rest are dropped with a plan note, never converted implicitly.

## accurate trims and transforms

fast mode stream-copies when the container allows it, so cuts land on keyframes. accurate mode always re-encodes video and audio, which lands cuts on the requested frame. rotation/flip transforms also force a re-encode and run before crop in the filter chain; crop coordinates are clamped in post-transform dimensions. loudness normalization is single-pass dynamic loudnorm (-16 LUFS), not measured two-pass.

## segment exports

each segment renders with the same resolved settings (size targets scaled by duration share in concat mode so bitrates match across parts), then either installs as its own file or goes through the concat demuxer with stream copy. part files and the concat list live in a hidden work directory beside the destination and are removed on success, failure, and cancellation.

## seeking and stream copy

input seeking uses `-ss` before `-i` for faster seeking. with stream copy, `-avoid_negative_ts make_zero` helps normalize timestamps after seeking. stream-copy trim points may be constrained by source keyframes; they are not frame-accurate cuts.

## two-pass encoding

the first pass omits audio and writes statistics to a per-render passlog directory. it sends video to the platform null device (`NUL` on windows, `/dev/null` elsewhere). pass logs are removed after success, cancellation, or failure.

the render worker drains stderr independently, reaps each process, and only installs a completed file when the destination does not already exist. the final install uses a same-filesystem hard link to avoid a check-then-overwrite race; output directories that do not support hard links will report a finalization error rather than replace an existing file.

## crop and scale

crop coordinates and dimensions are aligned to even pixels for common 4:2:0 formats. the free dimension in width- or height-based scaling uses ffmpeg's `-2` value to preserve aspect ratio while producing an even dimension.

## gif export

gif output uses an `fps` and `lanczos` scale chain, `palettegen=stats_mode=diff`, and `paletteuse=dither=bayer:bayer_scale=5`. the palette result is explicitly mapped as the sole video stream. target-size settings do not apply to gif output.

## target-size estimates

target sizes use binary megabytes (1 mib = 1,048,576 bytes). the bitrate planner reserves configurable headroom for container overhead and audio. actual output size can still differ because of codec and muxer behavior.

## real ffmpeg verification

for changes to ffmpeg argument generation or media processing, test with a real ffmpeg build and record the command, ffmpeg version, input characteristics, and observed result in the pull request.
