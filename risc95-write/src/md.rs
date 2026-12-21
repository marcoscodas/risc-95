//! Markdown for the writer: per-character styles for live display, plain-text and HTML export.

use pulldown_cmark::{html, Event, Options, Parser, Tag, TagEnd};

pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const CODE: u8 = 4;
pub const LINK: u8 = 8;
/// A markup character (the stars, backticks, brackets): shown dimmed.
pub const MARK: u8 = 16;

/// Heading level (1..=6) when the line is an ATX heading, else 0.
pub fn heading_level(line: &[char]) -> u8 {
    let n = line.iter().take_while(|&&c| c == '#').count();
    if (1..=6).contains(&n) && line.get(n) == Some(&' ') {
        n as u8
    } else {
        0
    }
}

/// Length of a list or quote prefix such as "- ", "1. " or "> ".
fn prefix_len(line: &[char]) -> usize {
    let lead = line.iter().take_while(|&&c| c == ' ').count();
    let rest = &line[lead..];
    match rest {
        ['>', ' ', ..] | ['-' | '*' | '+', ' ', ..] => lead + 2,
        _ => {
            let d = rest.iter().take_while(|c| c.is_ascii_digit()).count();
            if d > 0 && d < 8 && matches!(rest.get(d..d + 2), Some(['.', ' '])) {
                lead + d + 2
            } else {
                0
            }
        }
    }
}

pub fn is_fence(line: &[char]) -> bool {
    line.starts_with(&['`', '`', '`']) || line.starts_with(&['~', '~', '~'])
}

/// One style byte per character of a line.
pub fn style_line(line: &[char]) -> Vec<u8> {
    style_line_in(line, false)
}

/// Like `style_line`; `fenced` is true for a line inside a ``` block, which is all code.
pub fn style_line_in(line: &[char], fenced: bool) -> Vec<u8> {
    let mut out = vec![0u8; line.len()];
    if is_fence(line) {
        out.iter_mut().for_each(|s| *s = MARK | CODE);
        return out;
    }
    if fenced {
        out.iter_mut().for_each(|s| *s = CODE);
        return out;
    }
    let start;
    let level = heading_level(line) as usize;
    if level > 0 {
        out[..=level].iter_mut().for_each(|s| *s = MARK);
        start = level + 1;
    } else {
        let p = prefix_len(line);
        out[..p].iter_mut().for_each(|s| *s = MARK);
        start = p;
    }
    inline(line, start, line.len(), 0, &mut out);
    out
}

fn find(line: &[char], from: usize, to: usize, pat: &[char]) -> Option<usize> {
    let n = pat.len();
    (from..to.saturating_sub(n - 1)).find(|&i| line[i..i + n] == *pat)
}

fn inline(line: &[char], from: usize, to: usize, base: u8, out: &mut [u8]) {
    let mut i = from;
    while i < to {
        let c = line[i];
        out[i] |= base;
        if c == '\\' && i + 1 < to {
            out[i + 1] |= base;
            i += 2;
            continue;
        }
        let two = if i + 1 < to { [c, line[i + 1]] } else { ['\0', '\0'] };
        if c == '`' {
            if let Some(e) = find(line, i + 1, to, &['`']) {
                span(out, i, e + 1, base | CODE, 1);
                i = e + 1;
                continue;
            }
        } else if two == ['*', '*'] || two == ['_', '_'] {
            if let Some(e) = find(line, i + 2, to, &two).filter(|&e| e > i + 2) {
                span(out, i, e + 2, base | BOLD, 2);
                inline(line, i + 2, e, base | BOLD, out);
                i = e + 2;
                continue;
            }
        } else if c == '*' || (c == '_' && (i == 0 || !line[i - 1].is_alphanumeric())) {
            let end = find(line, i + 1, to, &[c]).filter(|&e| e > i + 1 && line[e - 1] != ' ');
            if let (Some(e), true) = (end, line.get(i + 1) != Some(&' ')) {
                span(out, i, e + 1, base | ITALIC, 1);
                inline(line, i + 1, e, base | ITALIC, out);
                i = e + 1;
                continue;
            }
        } else if c == '[' {
            if let Some((text_end, url_end)) = link_at(line, i, to) {
                out[i] |= base | MARK;
                span_text(out, i + 1, text_end, base | LINK);
                out[text_end..=url_end].iter_mut().for_each(|s| *s |= base | MARK);
                i = url_end + 1;
                continue;
            }
        }
        i += 1;
    }
}

/// For "[text](url)" starting at i: the index of "]" and of ")".
fn link_at(line: &[char], i: usize, to: usize) -> Option<(usize, usize)> {
    let close = find(line, i + 1, to, &[']'])?;
    if line.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = find(line, close + 2, to, &[')'])?;
    Some((close, end))
}

/// Marks delimiters (width chars at both ends) and styles the inside.
fn span(out: &mut [u8], start: usize, end: usize, style: u8, width: usize) {
    for s in &mut out[start..start + width] {
        *s |= MARK | (style & !(BOLD | ITALIC));
    }
    for s in &mut out[end - width..end] {
        *s |= MARK | (style & !(BOLD | ITALIC));
    }
    span_text(out, start + width, end - width, style);
}

fn span_text(out: &mut [u8], from: usize, to: usize, style: u8) {
    for s in &mut out[from..to] {
        *s |= style;
    }
}

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES
}

/// The text without any markup: headings and paragraphs on their own lines.
pub fn to_text(md: &str) -> String {
    let mut out = String::new();
    for ev in Parser::new_ext(md, options()) {
        match ev {
            Event::Text(t) | Event::Code(t) => out.push_str(&t),
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::Start(Tag::Item) => out.push_str("- "),
            Event::End(TagEnd::Item) => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::BlockQuote(_)) => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n');
            }
            Event::Rule => out.push_str("----\n\n"),
            _ => {}
        }
    }
    let mut text = out.trim_end().to_string();
    text.push('\n');
    text
}

const CSS: &str = "body{max-width:42em;margin:3em auto;padding:0 1em;font:18px/1.6 'DejaVu Serif',Georgia,serif;color:#222;background:#fbfaf7}\
h1,h2,h3{line-height:1.25}code,pre{font-family:'DejaVu Sans Mono',monospace;background:#eeeae2}pre{padding:.8em;overflow:auto}\
code{padding:0 .2em}pre code{padding:0}blockquote{margin-left:0;padding-left:1em;border-left:3px solid #c8c4bc;color:#555}a{color:#1f3a68}";

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn to_html(md: &str, title: &str) -> String {
    let mut body = String::new();
    html::push_html(&mut body, Parser::new_ext(md, options()));
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>{CSS}</style>\n</head>\n<body>\n{body}</body>\n</html>\n",
        escape(title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(s: &str) -> Vec<u8> {
        style_line(&s.chars().collect::<Vec<_>>())
    }

    #[test]
    fn fenced_line_is_code() {
        let line: Vec<char> = "let **x** = 1;".chars().collect();
        assert!(style_line_in(&line, true).iter().all(|&b| b == CODE));
        assert!(style_line_in(&line, false).iter().any(|&b| b & BOLD != 0));
    }

    #[test]
    fn heading_marks_hashes() {
        let s = st("## Title");
        assert_eq!(&s[..3], &[MARK, MARK, MARK]);
        assert!(s[3..].iter().all(|&b| b == 0));
        assert_eq!(heading_level(&"## Title".chars().collect::<Vec<_>>()), 2);
        assert_eq!(heading_level(&"##Title".chars().collect::<Vec<_>>()), 0);
    }

    #[test]
    fn bold_italic_code() {
        let s = st("a **b** *c* `d`");
        assert_eq!(s[0], 0);
        assert_eq!(s[2], MARK);
        assert_eq!(s[4], BOLD);
        assert_eq!(s[9], ITALIC);
        assert_eq!(s[10] & MARK, MARK);
        assert_eq!(s[13], CODE);
    }

    #[test]
    fn nested_and_unclosed() {
        let s = st("**a *b* c**");
        assert_eq!(s[5], BOLD | ITALIC);
        let open = st("**oops and *more");
        assert!(open.iter().all(|&b| b == 0));
    }

    #[test]
    fn links_and_lists() {
        let s = st("- see [docs](http://x.y)");
        assert_eq!(&s[..2], &[MARK, MARK]);
        assert_eq!(s[7], LINK);
        assert_eq!(s[11] & MARK, MARK);
        assert_eq!(*s.last().expect("style"), MARK);
        assert_eq!(st("1. one")[0], MARK);
        assert_eq!(st("[not a link] (x)")[1], 0);
    }

    #[test]
    fn export_text_strips_markup() {
        let t = to_text("# Title\n\nSome **bold** and *it* with `code`.\n\n- a\n- b\n");
        assert_eq!(t, "Title\n\nSome bold and it with code.\n\n- a\n- b\n");
    }

    #[test]
    fn export_html_wraps_body() {
        let h = to_html("# Hi & bye\n\ntext **b**", "a<b");
        assert!(h.contains("<title>a&lt;b</title>"));
        assert!(h.contains("<h1>Hi &amp; bye</h1>"));
        assert!(h.contains("<strong>b</strong>"));
        assert!(h.contains("<style>"));
    }
}
