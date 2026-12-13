//! Terminal escape helpers. Colors go through here so every caller degrades to
//! plain text together when stdout is not a TTY (or NO_COLOR is set).
//!
//! Birchfeed's design system has no accent colour, on purpose: hierarchy is
//! carried by ink weight and rules, and colour only ever means something (a
//! star, a confirmation, a warning, an error). Primary ink is the terminal's
//! own default foreground so the user's theme stays in charge; the secondary
//! inks and semantic colours come from the product palette, as truecolor where
//! the terminal speaks it and the nearest xterm-256 index where it does not.

use std::io::IsTerminal;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    Truecolor,
    Xterm256,
    Basic,
}

/// None means no colour at all. Decided once: the environment does not change
/// under a running process, and render paths call this per row.
fn depth() -> Option<Depth> {
    static DEPTH: OnceLock<Option<Depth>> = OnceLock::new();
    *DEPTH.get_or_init(|| {
        // Tests assert on plain text, the way the TS suite set NO_COLOR.
        if cfg!(test) || !std::io::stdout().is_terminal() || std::env::var_os("NO_COLOR").is_some() {
            return None;
        }
        let ct = std::env::var("COLORTERM").unwrap_or_default();
        if ct.contains("truecolor") || ct.contains("24bit") {
            return Some(Depth::Truecolor);
        }
        if std::env::var("TERM").unwrap_or_default().contains("256color") {
            return Some(Depth::Xterm256);
        }
        Some(Depth::Basic)
    })
}

pub fn use_color() -> bool {
    depth().is_some()
}

struct Ink {
    rgb: (u8, u8, u8),
    xterm: u8,
    /// What to fall back to with only the basic eight. None means dim.
    basic: Option<&'static str>,
}

fn fg(ink: &Ink, s: &str) -> String {
    match depth() {
        None => s.to_string(),
        Some(Depth::Truecolor) => {
            let (r, g, b) = ink.rgb;
            format!("\x1b[38;2;{r};{g};{b}m{s}\x1b[39m")
        }
        Some(Depth::Xterm256) => format!("\x1b[38;5;{}m{s}\x1b[39m", ink.xterm),
        Some(Depth::Basic) => match ink.basic {
            None => format!("\x1b[2m{s}\x1b[22m"),
            Some(code) => format!("\x1b[{code}m{s}\x1b[39m"),
        },
    }
}

fn sgr(code: &str, reset: &str, s: &str) -> String {
    if use_color() { format!("\x1b[{code}m{s}\x1b[{reset}m") } else { s.to_string() }
}

pub fn bold(s: &str) -> String {
    sgr("1", "22", s)
}
pub fn reverse(s: &str) -> String {
    sgr("7", "27", s)
}

// The ink ramp: --fg-2 and --fg-3 from the product palette, mid grays chosen
// to read on light and dark terminal themes alike.
pub fn ink2(s: &str) -> String {
    fg(&Ink { rgb: (159, 162, 171), xterm: 247, basic: None }, s)
}
pub fn ink3(s: &str) -> String {
    fg(&Ink { rgb: (110, 113, 122), xterm: 243, basic: None }, s)
}

// The semantic colours (--ok, --warn, --error, --star), each with one meaning.
pub fn ok(s: &str) -> String {
    fg(&Ink { rgb: (91, 208, 126), xterm: 78, basic: Some("32") }, s)
}
pub fn warn(s: &str) -> String {
    fg(&Ink { rgb: (224, 165, 66), xterm: 214, basic: Some("33") }, s)
}
pub fn err(s: &str) -> String {
    fg(&Ink { rgb: (255, 122, 114), xterm: 210, basic: Some("31") }, s)
}
pub fn star(s: &str) -> String {
    fg(&Ink { rgb: (227, 179, 65), xterm: 179, basic: Some("33") }, s)
}

pub const ALT_SCREEN_ON: &str = "\x1b[?1049h\x1b[?25l";
pub const ALT_SCREEN_OFF: &str = "\x1b[?25h\x1b[?1049l";
pub const HOME: &str = "\x1b[H";
/// Rows end with CLEAR_LINE instead of clearing the whole screen first, so a
/// repaint never shows a blank frame.
pub const CLEAR_LINE: &str = "\x1b[K";
pub const CLEAR_BELOW: &str = "\x1b[J";

/// The wide ranges that matter in practice: CJK, Hangul, full-width forms, and
/// most emoji. Not exhaustive Unicode; a rare miss costs one column of drift.
fn is_wide(cp: u32) -> bool {
    matches!(cp,
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff |
        0xfe30..=0xfe4f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1faff |
        0x20000..=0x3fffd)
}

pub fn char_width(ch: char) -> usize {
    let cp = ch as u32;
    // Control characters render as nothing (and should never be in a title,
    // but a feed can put anything in one).
    if cp < 0x20 || (0x7f..0xa0).contains(&cp) {
        0
    } else if is_wide(cp) {
        2
    } else {
        1
    }
}

/// Cells a string occupies in the terminal, not code points: CJK and emoji
/// take two columns, and a truncation that miscounts them walks rows off the edge.
pub fn string_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

/// Cut to `max` columns, with an ellipsis when something was lost.
pub fn truncate(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if string_width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut width = 0;
    for ch in s.chars() {
        let w = char_width(ch);
        if width + w > max - 1 {
            break;
        }
        out.push(ch);
        width += w;
    }
    out.push('…');
    out
}

/// Pad with spaces on the right to exactly `width` columns (truncating if over).
pub fn pad_end(s: &str, width: usize) -> String {
    let cut = truncate(s, width);
    let pad = width.saturating_sub(string_width(&cut));
    format!("{cut}{}", " ".repeat(pad))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_truncation_and_padding() {
        assert_eq!(string_width("abc"), 3);
        assert_eq!(string_width("日本"), 4);
        assert_eq!(string_width("a\u{7}b"), 2);
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 3), "abc");
        assert_eq!(truncate("abc", 0), "");
        assert_eq!(truncate("日本語", 4), "日…");
        assert_eq!(pad_end("ab", 4), "ab  ");
        assert_eq!(pad_end("abcdef", 4), "abc…");
        assert_eq!(bold("x"), "x", "tests run without colour");
    }
}
