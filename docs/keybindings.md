# keybindings

press `?` inside lazyframe to open the interactive help overlay.

mouse support depends on the terminal or multiplexer forwarding xterm mouse reports. in tmux, enable this with `set -g mouse on`. all editing actions are also available from the keyboard.

| context | key | action |
|---|---|---|
| global | `1` / `2` / `3` | focus preview, settings, or timeline |
| global | `Tab` / `Shift+Tab` | cycle pane focus |
| global | `i` / `o` | set trim in-point or out-point at the playhead |
| global | `I` / `O` | reset in-point to start or out-point to end |
| global | `[` / `]` | jump to previous or next keyframe |
| global | `Home` / `End` | jump to trim in-point or out-point |
| global | `y` | copy the ffmpeg command |
| global | `Enter` | start rendering |
| global | `x` | cancel the current render |
| global | `u` / `Ctrl+R` | undo / redo |
| global | `t` | change theme |
| global | `p` | play or pause preview with audio |
| global | `v` | open or close the full ffmpeg command inspector |
| global | `?` | open or close help |
| global | `q` / `Ctrl+C` | quit |
| mouse | click / drag | focus panes, scrub the timeline, switch tabs, change settings, or copy the command |
| mouse | scroll | scrub frames or move through settings |
| preview | `h` / `l` | scrub one frame; move crop while crop mode is active |
| preview | `H` / `L` | scrub by the coarse step; resize crop while crop mode is active |
| preview | `k` / `j` | move crop up or down while crop mode is active |
| preview | `K` / `J` | resize crop up or down while crop mode is active |
| preview | `c` / `r` / `z` | toggle crop / cycle aspect ratio / reset crop |
| preview | `g` | save a frame at the playhead |
| timeline | `h` / `l` | scrub one frame |
| timeline | `H` / `L` | scrub by the coarse step |
| timeline | `s` / `Space` | toggle keyframe snapping / jump to the nearer trim point |
| timeline | `a` / `A` | add current range as a segment / write edits into the selected segment |
| timeline | `,` / `.` | select previous / next segment (loads its bounds into the trim) |
| timeline | `<` / `>` | move selected segment earlier / later in export order |
| timeline | `X` / `C` | remove selected segment / toggle concat vs separate segment export |
| timeline | `f` | toggle the filmstrip thumbnail strip |
| settings | `j` / `k` | move between rows |
| settings | `h` / `l` | change the selected value |
| settings | `H` / `L` | change the selected value by a larger step |
| settings | `n` | type an exact value when supported by the selected row |
| settings | `d` / `m` | cycle target-size presets / toggle metadata stripping |
| settings | `e` / `a` / `f` | select encode / audio / fx tab |
| settings · fx | `P` / `R` | save current settings as a profile / rename the active user profile |
| settings · fx | `D` / `X` | duplicate the active profile / delete the active user profile |
| settings · fx | `W` / `U` | export profiles to a typed path / import profiles from a typed path |
| settings · fx | `Space` | open the profile picker (j/k move, `Enter` apply, `Esc` close) |
| settings · audio | `h` / `l` | select the default or another detected audio stream |
| command inspector | `y` | copy the complete command to the clipboard |
| command inspector | `j` / `k`, arrows, mouse wheel | scroll the wrapped command |
| command inspector | `PgUp` / `PgDn`, `Home` / `End` | page or jump through a long command |
| command inspector | `Esc` / `q` / `v` | close the inspector |
| help overlay | `j` / `k`, `PgUp` / `PgDn`, `g` / `G` | scroll long help (also mouse wheel) |
