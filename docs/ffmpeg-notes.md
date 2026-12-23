# ffmpeg implementation notes

this page records behavior and failure cases that are easy to miss when changing `src/ffmpeg/` or `src/media/`.

## process output

the render runner reads ffmpeg progress from stdout and drains stderr on a separate thread. if stderr is not drained, its pipe can fill and block the child process. the runner retains the latest 40 stderr lines for failure details.

ffmpeg's `-progress pipe:1` output includes `out_time_us`. the parser prefers that key and treats `out_time_ms` as microseconds only when `out_time_us` is absent.

all ffmpeg worker commands use argument vectors and `-nostdin`; user paths are passed as individual process arguments. waveform data is returned only after stdout is fully drained and ffmpeg exits successfully.

the probe records all stream indices, types, codecs, language/title tags, and default dispositions. exports map the selected audio stream by its zero-based audio ordinal (not the global ffprobe index); an unavailable saved selection falls back to the first track and adds a plan note. subtitle streams the output container can stream-copy (mkv: anything; mp4/mov: mov_text/webvtt; webm: webvtt) are mapped by global index and copied; the rest are dropped with a plan note, never converted implicitly.

## accurate trims and transforms

fast mode stream-copies when the container allows it, so cuts land on keyframes. accurate mode always re-encodes video and audio, which lands cuts on the requested frame. rotation/flip transforms also force a re-encode and run before crop in the filter chain; crop coordinates are clamped in post-transform dimensions. the same `transform_filters` helper feeds the export chain, the paused preview decoder, the playback stream, frame grabs, and filmstrip thumbnails, so every surface draws the same orientation; the preview cache key includes the transform for the same reason. loudness normalization is single-pass dynamic loudnorm (-16 LUFS), not measured two-pass.

## aspect handling for exact sizes

`Scale::Exact` is a bounding box, never a stretch. fit scales with `force_original_aspect_ratio=decrease` and pads with black bars; fill scales with `increase` and center-crops. `force_divisible_by=2` keeps yuv420p chroma planes valid on both paths. the planner notes the source→target aspect change and whether it pads or crops, and warns when the target upscales beyond the source. platform profiles pick fill for vertical targets (letterboxed shorts look broken) and fit for landscape ones, and every built-in is editable rather than an official platform spec.

## output verification

after ffmpeg exits successfully, the runner probes each finished temporary file before installing it: at least one stream must exist, a reported duration must be positive, and it must be at least 50ms (the app never plans anything shorter than a 100ms trim, so a sub-frame duration means the trim missed every frame). this catches ffmpeg exiting 0 with an empty or single-frame container (a trim past the last frame, a filter graph that emitted nothing) so a black or streamless file never replaces a real one. a clip that is legitimately all black at the sampled time is not rejected: blackness is content, emptiness is a bug.

## segment exports

each segment renders with the same resolved settings (size targets scaled by duration share in concat mode so bitrates match across parts), then either installs as its own file or goes through the concat demuxer with stream copy. part files and the concat list live in a hidden work directory beside the destination and are removed on success, failure, and cancellation.

## seeking and stream copy

input seeking uses `-ss` before `-i` for faster seeking. with stream copy, `-avoid_negative_ts make_zero` helps normalize timestamps after seeking. stream-copy trim points may be constrained by source keyframes; they are not frame-accurate cuts.

## two-pass encoding

the first pass omits audio and writes statistics to a per-render passlog directory. it sends video to the platform null device (`NUL` on windows, `/dev/null` elsewhere). pass logs are removed after success, cancellation, or failure.

the render worker drains stderr independently and reaps each process. installation is transactional: an existing destination is renamed to a hidden sibling backup (never deleted), the new file is hard-linked into place, and any failure removes the new links and renames backups back, so a partial multi-output install rolls back and an old output survives a failed replacement. output directories that do not support hard links report a finalization error instead of falling back to a copy. once installation succeeded, removing temporary files is best-effort and can no longer turn the result into a reported failure.

## crop and scale

crop coordinates and dimensions are aligned to even pixels for common 4:2:0 formats. the free dimension in width- or height-based scaling uses ffmpeg's `-2` value to preserve aspect ratio while producing an even dimension.

## gif export

gif output uses an `fps` and `lanczos` scale chain, `palettegen=stats_mode=diff`, and `paletteuse=dither=bayer:bayer_scale=5`. the palette result is explicitly mapped as the sole video stream. target-size settings do not apply to gif output.

## target-size estimates

target sizes use binary megabytes (1 mib = 1,048,576 bytes). the bitrate planner reserves configurable headroom for container overhead and audio. actual output size can still differ because of codec and muxer behavior.

## real ffmpeg verification

for changes to ffmpeg argument generation or media processing, test with a real ffmpeg build and record the command, ffmpeg version, input characteristics, and observed result in the pull request.
