# ai assistance policy

ai tools may help with drafts, but generated work must be reviewed, understood, and verified before it is proposed or released.

## responsibilities

- a named human author is responsible for every proposed change.
- disclose material ai assistance in the pull request and release notes. describe what was drafted, how it was changed, and what was verified.
- authors must be able to explain each change and its relevant failure modes.
- do not hide errors, broaden catch-all handling, weaken tests to get a green check, or use sleeps and retries to mask races.
- verify dependencies, cli flags, configuration keys, and ffmpeg arguments against the lockfile, authoritative documentation, or an actual run.
- keep comments useful: explain intent and constraints rather than restating code.
- keep pull requests reviewable and group related changes together.

## required checks

- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --locked -- -D warnings`
- `cargo test --locked`
- for changes in `src/ffmpeg/` or `src/media/`, include the ffmpeg version and notes from a real run.
