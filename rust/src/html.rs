//! Entry content arrives as sanitized HTML (the server caps it at 512 KB). The
//! pane needs plain paragraphs, so this converts just enough HTML for article
//! prose: block elements become paragraph breaks, <br> a line break, list items
//! get a bullet, entities are decoded, everything else is dropped. Not a
//! general HTML parser, and it does not need to be: the input has already been
//! through sanitize-html on the server.

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::ansi::{char_width, string_width};

static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>").unwrap());
static LIST_ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<li(?:\s[^>]*)?>").unwrap());
// Elements whose end means "paragraph break here".
static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)</(?:p|div|section|article|h[1-6]|blockquote|pre|table|tr|ul|ol|figure|figcaption)\s*>").unwrap()
});
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#[xX]?[0-9a-fA-F]+|[a-zA-Z]+);").unwrap());
static PARAGRAPH_GAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n(?: *\n)+").unwrap());

fn named(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "rsquo" => "’",
        "lsquo" => "‘",
        "rdquo" => "”",
        "ldquo" => "“",
        "copy" => "©",
        "trade" => "™",
        "reg" => "®",
        _ => return None,
    })
}

fn decode_entities(s: &str) -> String {
    ENTITY
        .replace_all(s, |c: &Captures<'_>| {
            let whole = &c[0];
            let body = &c[1];
            let numeric = if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
                Some(u32::from_str_radix(hex, 16).ok())
            } else if let Some(dec) = body.strip_prefix('#') {
                Some(dec.parse::<u32>().ok())
            } else {
                None
            };
            match numeric {
                Some(cp) => cp.and_then(char::from_u32).map(String::from).unwrap_or_else(|| whole.to_string()),
                None => named(&body.to_lowercase()).map(String::from).unwrap_or_else(|| whole.to_string()),
            }
        })
        .into_owned()
}

/// HTML to readable plain text: paragraphs separated by one blank line, list
/// items bulleted, all inline markup flattened away.
pub fn html_to_text(html: &str) -> String {
    // Raw whitespace in HTML source is just word spacing, so it collapses
    // FIRST; the only newlines that survive are the ones put in on purpose.
    let s = WHITESPACE.replace_all(html, " ");
    let s = BREAK.replace_all(&s, "\n");
    let s = LIST_ITEM.replace_all(&s, "\n• ");
    let s = BLOCK.replace_all(&s, "\n\n");
    let s = TAG.replace_all(&s, "");
    let s = decode_entities(&s);
    PARAGRAPH_GAP
        .split(&s)
        .map(|p| p.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Greedy word wrap to `width` columns, paragraph breaks preserved. A word
/// longer than the width is broken rather than overflowing the pane.
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    if width == 0 {
        return out;
    }
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut line = String::new();
        let mut line_width = 0;
        for word in paragraph.split(' ') {
            let mut w = word;
            // Break words that could never fit on a line of their own.
            while string_width(w) > width {
                if !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                    line_width = 0;
                }
                let mut head_end = 0;
                let mut head_width = 0;
                for (i, ch) in w.char_indices() {
                    let cw = char_width(ch);
                    if head_width + cw > width {
                        break;
                    }
                    head_width += cw;
                    head_end = i + ch.len_utf8();
                }
                out.push(w[..head_end].to_string());
                w = &w[head_end..];
            }
            if w.is_empty() {
                continue;
            }
            let needed = string_width(w) + usize::from(!line.is_empty());
            if line_width + needed > width && !line.is_empty() {
                out.push(std::mem::replace(&mut line, w.to_string()));
                line_width = string_width(w);
            } else {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(w);
                line_width += needed;
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_become_paragraph_breaks() {
        assert_eq!(html_to_text("<h1>Title</h1><p>One.</p><p>Two.</p>"), "Title\n\nOne.\n\nTwo.");
    }

    #[test]
    fn inline_markup_flattens_and_entities_decode() {
        let text = html_to_text(
            "<p>Ben &amp; Jerry say <em>hi</em> &mdash; &quot;really&quot; &#8217;s &#x27;quoted&#x27;</p>",
        );
        assert_eq!(text, "Ben & Jerry say hi — \"really\" ’s 'quoted'");
    }

    #[test]
    fn breaks_lists_whitespace_and_chrome() {
        assert_eq!(html_to_text("<p>a<br>b</p>"), "a\nb");
        assert_eq!(html_to_text("<ul><li>First</li><li>Second</li></ul>"), "• First\n• Second");
        assert_eq!(html_to_text("<p>a\n   b\t\tc</p>"), "a b c");
        assert_eq!(
            html_to_text(r#"<p><a href="https://x.test">the link text</a> <img src="x.jpg" alt="ignored"></p>"#),
            "the link text"
        );
    }

    #[test]
    fn wrapping() {
        assert_eq!(wrap_text("one two three four five\n\nsix", 10), ["one two", "three four", "five", "", "six"]);
        let long = wrap_text("supercalifragilistic", 8);
        assert!(long.iter().all(|l| l.len() <= 8));
        assert_eq!(long.concat(), "supercalifragilistic");
        for l in wrap_text("日本語のテキスト", 8) {
            assert!(string_width(&l) <= 8);
        }
    }
}
