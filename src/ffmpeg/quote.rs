// single shell-quoting helper shared by the cmd row, clipboard copy, and --print-cmd.
// i keep it conservative so pasted commands survive bash, zsh, and fish without surprises.

/// wraps a token in single quotes when it contains anything outside safe posix characters.
pub fn quote_arg(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
    {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('\'');
    for ch in arg.chars() {
        if ch == '\'' {
            // close the quote, emit a literal quote, reopen. ugly but universally posix.
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// joins an argv slice into a single shell-ready command line.
pub fn join_argv(argv: &[String]) -> String {
    argv.iter()
        .map(|a| quote_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}
