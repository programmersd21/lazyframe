// clipboard copy with external helpers first and arboard as fallback.
// wayland compositors love dropping clipboard ownership on exit, so arboard is a fallback,
// not a religion. on macOS, pbcopy is the only backend: arboard is not even compiled for
// darwin, because it pulls in apple frameworks a linux cross-build cannot link.

use std::io::Write;
use std::process::{Command, Stdio};

/// copies `text` to the system clipboard, returning true if any backend succeeded.
pub fn copy_text(text: &str) -> bool {
    if cfg!(target_os = "macos") {
        if pipe_to_cmd("pbcopy", &[], text) {
            return true;
        }
    } else {
        // prefer wl-copy / xclip / xsel on linux because arboard drops ownership when dropped.
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && pipe_to_cmd("wl-copy", &[], text) {
            return true;
        }
        if std::env::var_os("DISPLAY").is_some() {
            if pipe_to_cmd("xclip", &["-selection", "clipboard"], text) {
                return true;
            }
            if pipe_to_cmd("xsel", &["--clipboard", "--input"], text) {
                return true;
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    if let Ok(mut cb) = arboard::Clipboard::new()
        && cb.set_text(text.to_string()).is_ok()
    {
        return true;
    }

    false
}

fn pipe_to_cmd(bin: &str, args: &[&str], text: &str) -> bool {
    let Ok(mut child) = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(text.as_bytes()).is_err()
    {
        let _ = child.wait();
        return false;
    }
    child.wait().is_ok_and(|s| s.success())
}
