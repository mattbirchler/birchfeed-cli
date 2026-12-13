use std::io::{self, IsTerminal, Read, Write};

use crate::api::{ApiErrorKind, Client};
use crate::config::{
    Config, DEFAULT_SERVER, TokenHome, config_path, get_token, load_config, normalize_server_url, store_token,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn help_text() -> String {
    format!(
        "birchfeed: the Birchfeed News Stream in your terminal

Usage:
  birchfeed [stream] [options]   Live stream (the default command)
  birchfeed auth [options]       Connect an account with an app token
  birchfeed help                 Show this help
  birchfeed version              Show the version

Stream options:
  --once             Print the current stream and exit
  --json             One JSON entry per line, then exit
  --plain            One tab-separated line per article, then exit
  --pane             Start with the reading pane open: article text beside
                     the list (toggle any time with p)
  --folder <id>      Only articles from one folder (the id from the web
                     stream's ?folder= URL parameter)
  --server <url>     Birchfeed server (default: {DEFAULT_SERVER})

Auth options:
  --server <url>     Birchfeed server to connect to
  --token <token>    Provide the app token non-interactively

Create an app token in Birchfeed under Settings, then run `birchfeed auth`.
The token is stored in the macOS Keychain, or in ~/.config/birchfeed/config.json
(mode 0600) on platforms without one. BIRCHFEED_TOKEN overrides both.
"
    )
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flags {
    pub once: bool,
    pub json: bool,
    pub plain: bool,
    pub pane: bool,
    pub folder: Option<String>,
    pub server: Option<String>,
    pub token: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub command: String,
    pub flags: Flags,
    pub error: Option<String>,
}

pub fn parse_args(argv: &[String]) -> Parsed {
    let mut flags = Flags::default();
    let mut command: Option<String> = None;
    let mut error: Option<String> = None;

    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| -> Option<String> {
            let v = it.next().cloned();
            if v.is_none() {
                error = Some(format!("{name} needs a value."));
            }
            v
        };
        match arg.as_str() {
            "--once" => flags.once = true,
            "--pane" => flags.pane = true,
            "--json" => flags.json = true,
            "--plain" => flags.plain = true,
            "--folder" => flags.folder = value("--folder"),
            "--server" => flags.server = value("--server"),
            "--token" => flags.token = value("--token"),
            "--help" | "-h" => {
                command.get_or_insert_with(|| "help".into());
            }
            "--version" | "-v" => {
                command.get_or_insert_with(|| "version".into());
            }
            a if !a.starts_with('-') && command.is_none() => command = Some(a.into()),
            a => error = Some(format!("Unknown option: {a}")),
        }
    }
    Parsed { command: command.unwrap_or_else(|| "stream".into()), flags, error }
}

/// Read a secret from the terminal without echoing it. A piped stdin just
/// reads the first line, which is what scripts want.
fn prompt_hidden(question: &str) -> String {
    eprint!("{question}");
    let _ = io::stderr().flush();
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        let mut all = String::new();
        let _ = stdin.lock().read_to_string(&mut all);
        return all.lines().next().unwrap_or("").trim().to_string();
    }

    let _ = crossterm::terminal::enable_raw_mode();
    let mut entered: Vec<u8> = Vec::new();
    let mut byte = [0u8; 1];
    let mut lock = stdin.lock();
    while lock.read(&mut byte).is_ok_and(|n| n == 1) {
        match byte[0] {
            // Ctrl-C during a prompt is still Ctrl-C.
            0x03 => {
                let _ = crossterm::terminal::disable_raw_mode();
                eprintln!();
                std::process::exit(130);
            }
            0x0d | 0x0a => break,
            0x7f | 0x08 => {
                entered.pop();
            }
            b => entered.push(b),
        }
    }
    let _ = crossterm::terminal::disable_raw_mode();
    eprintln!();
    String::from_utf8_lossy(&entered).trim().to_string()
}

fn run_auth(flags: &Flags) -> Result<i32, String> {
    let existing = load_config();
    let server_url = normalize_server_url(
        flags
            .server
            .as_deref()
            .or(existing.as_ref().map(|c| c.server_url.as_str()))
            .unwrap_or(DEFAULT_SERVER),
    )?;

    let mut token = flags.token.as_deref().map(str::trim).unwrap_or("").to_string();
    if token.is_empty() {
        eprintln!("Connecting to {server_url}");
        eprintln!("Create an app token in Birchfeed under Settings, then paste it here.");
        token = prompt_hidden("App token (bf_...): ");
    }
    if token.is_empty() {
        eprintln!("No token entered.");
        return Ok(1);
    }

    // The cheapest bearer-authenticated read the API has. (/v1/me would be the
    // natural choice, but it is session-cookie only.)
    if let Err(err) = Client::new(&server_url, &token).entries(1, None, None) {
        if err.kind == ApiErrorKind::Unauthorized {
            eprintln!("That token was rejected. Check it in Birchfeed Settings and try again.");
        } else {
            eprintln!("{err}");
        }
        return Ok(1);
    }

    let mut config = Config { server_url, ..existing.unwrap_or_default() };
    match store_token(&mut config, &token).map_err(|e| e.to_string())? {
        TokenHome::Keychain => eprintln!("Connected. Token stored in the macOS Keychain."),
        TokenHome::File => {
            eprintln!("Connected. Token stored in {} (readable only by you).", config_path().display())
        }
    }
    Ok(0)
}

fn run_stream_command(flags: &Flags) -> Result<i32, String> {
    let config = load_config();
    // --server on the stream command is an override for this run, not a
    // reconfiguration; auth is what changes the stored server.
    let server_url = normalize_server_url(
        flags
            .server
            .as_deref()
            .or(config.as_ref().map(|c| c.server_url.as_str()))
            .unwrap_or(DEFAULT_SERVER),
    )?;
    let Some(token) = get_token(config.as_ref()) else {
        eprintln!("No account connected. Run `birchfeed auth` first.");
        return Ok(1);
    };
    Ok(crate::stream::run_stream(&server_url, &token, flags))
}

pub fn main(argv: &[String]) -> i32 {
    let Parsed { command, flags, error } = parse_args(argv);
    if let Some(error) = error {
        eprintln!("{error}\nRun `birchfeed help` for usage.");
        return 2;
    }
    let result = match command.as_str() {
        "help" => {
            print!("{}", help_text());
            Ok(0)
        }
        "version" => {
            println!("{VERSION}");
            Ok(0)
        }
        "auth" => run_auth(&flags),
        "stream" => run_stream_command(&flags),
        other => {
            eprintln!("Unknown command: {other}\nRun `birchfeed help` for usage.");
            Ok(2)
        }
    };
    result.unwrap_or_else(|message| {
        eprintln!("{message}");
        1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(a: &[&str]) -> Parsed {
        parse_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn commands_and_flags() {
        let p = parse(&[]);
        assert_eq!((p.command.as_str(), p.error), ("stream", None));

        let p = parse(&["stream", "--once", "--json", "--folder", "3"]);
        assert_eq!(p.command, "stream");
        assert!(p.flags.once && p.flags.json);
        assert_eq!(p.flags.folder.as_deref(), Some("3"));
        assert_eq!(p.error, None);

        let p = parse(&["auth", "--server", "localhost:3000", "--token", "bf_x"]);
        assert_eq!(p.command, "auth");
        assert_eq!(p.flags.server.as_deref(), Some("localhost:3000"));
        assert_eq!(p.flags.token.as_deref(), Some("bf_x"));

        assert_eq!(parse(&["-h"]).command, "help");
        assert_eq!(parse(&["--version"]).command, "version");
    }

    #[test]
    fn bad_input_is_an_error_not_a_crash() {
        assert!(parse(&["--folder"]).error.is_some());
        assert!(parse(&["--nope"]).error.is_some());
    }
}
