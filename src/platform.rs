//! The only module allowed to care what OS this is. Everything OS-specific
//! (secret storage, opening a browser, setting the clipboard) funnels through
//! here so the rest of the codebase never checks the platform.

use std::io::{IsTerminal, Write};
use std::process::{Command, Stdio};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

const KEYCHAIN_ACCOUNT: &str = "birchfeed";
const KEYCHAIN_SERVICE: &str = "birchfeed-cli";

/// Read the token from the platform secret store. macOS gets the Keychain.
/// Linux gets None on purpose: libsecret is not universally installed and fails
/// on headless machines, which is exactly where a terminal stream is likely to
/// run, so the baseline there is the 0600 config file.
pub fn get_secret() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = Command::new("security")
        .args(["find-generic-password", "-a", KEYCHAIN_ACCOUNT, "-s", KEYCHAIN_SERVICE, "-w"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!token.is_empty()).then_some(token)
}

/// Store the token if this platform has a secret store; false means "put it
/// somewhere else". Arguments go straight to the process, never a shell.
pub fn set_secret(token: &str) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    Command::new("security")
        .args(["add-generic-password", "-a", KEYCHAIN_ACCOUNT, "-s", KEYCHAIN_SERVICE, "-w", token, "-U"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Hand a URL to the system browser. Fire-and-forget: the stream must not
/// block on it, and a missing opener is not worth crashing over.
pub fn open_url(url: &str) {
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    if let Ok(mut child) = Command::new(opener)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        // Reap it off the main thread so it never lingers as a zombie.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Set the clipboard. First choice is OSC 52, an escape sequence asking the
/// terminal itself to do it, which works over SSH and inside tmux. It is
/// fire-and-forget, so the binary fallbacks run after it regardless. Only a
/// binary that confirms counts as success.
pub fn copy_to_clipboard(text: &str) -> bool {
    let mut stdout = std::io::stdout();
    if stdout.is_terminal() {
        let _ = write!(stdout, "\x1b]52;c;{}\x07", STANDARD.encode(text));
        let _ = stdout.flush();
    }

    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else {
        &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"]), ("xsel", &["--clipboard", "--input"])]
    };
    candidates.iter().any(|(cmd, args)| pipe_to(cmd, args, text))
}

fn pipe_to(cmd: &str, args: &[&str], text: &str) -> bool {
    let Ok(mut child) = Command::new(cmd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let wrote = child.stdin.take().is_some_and(|mut s| s.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|s| s.success()) && wrote
}
