# contributing

thanks for helping improve lazyframe. focus pull requests on a clear problem, explain user-visible behavior, and include regression coverage for bug fixes.

## before opening a pull request

1. check the issue tracker for an existing report or discussion.
2. run `cargo fmt --all -- --check`.
3. run `cargo clippy --all-targets --locked -- -D warnings`.
4. run `cargo test --locked`.
5. for changes in `src/ffmpeg/` or `src/media/`, include notes from a real ffmpeg run and the ffmpeg version used.
6. check yaml changes with a yaml parser and verify release-workflow changes on a test tag or workflow branch before relying on them for a production release.

keep pull requests reviewable and avoid mixing unrelated refactors. do not commit private media, generated outputs, credentials, or local configuration.

## ai-assisted changes

follow the [ai assistance policy](AI_POLICY.md). the pr author is responsible for understanding, reviewing, testing, and disclosing ai-assisted changes.
