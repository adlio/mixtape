//! Safe printing of text that comes from the model or from tools

/// Escape every character that could change the terminal or hide other text.
///
/// Newlines are kept.
pub(super) fn escape_controls(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for c in text.chars() {
        push_escaped(&mut output, c);
    }
    output
}

/// Like [`escape_controls`], but escapes newlines too, for text that must stay on one line.
pub(super) fn escape_line(text: &str) -> String {
    escape_controls(text).replace('\n', "\\n")
}

/// Like [`escape_controls`], but keeps the color and style sequences that tool
/// formatters add.
pub(super) fn escape_controls_except_style(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let len = style_sequence_len(rest).unwrap_or_else(|| {
            push_escaped(&mut output, c);
            0
        });
        output.push_str(&rest[..len]);
        rest = &rest[len.max(c.len_utf8())..];
    }
    output
}

/// Shorten text to at most `max` characters.
pub(super) fn truncate(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_string(),
    }
}

/// Length of the `ESC [ digits and semicolons m` sequence that `text` starts with.
fn style_sequence_len(text: &str) -> Option<usize> {
    let parameters = text.strip_prefix("\x1b[")?;
    let end = parameters.find(|c: char| !c.is_ascii_digit() && c != ';')?;
    parameters[end..].starts_with('m').then_some(2 + end + 1)
}

fn push_escaped(output: &mut String, c: char) {
    match c {
        '\n' => output.push(c),
        '\t' => output.push_str("    "),
        c if c.is_control() || is_invisible(c) => {
            output.push_str(&format!("\\u{{{:x}}}", c as u32));
        }
        c => output.push(c),
    }
}

/// Characters that print nothing or reorder the text around them.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_controls_and_invisible_characters() {
        assert_eq!(
            escape_controls("a\x1b[2K\rb\x07\u{9b}c\u{202e}d\u{200b}\ne"),
            "a\\u{1b}[2K\\u{d}b\\u{7}\\u{9b}c\\u{202e}d\\u{200b}\ne"
        );
    }

    #[test]
    fn keeps_ordinary_text() {
        assert_eq!(escape_controls("héllo 世界 🛠️"), "héllo 世界 🛠️");
    }

    #[test]
    fn keeps_only_style_sequences() {
        assert_eq!(
            escape_controls_except_style("\x1b[1;31mred\x1b[0m\x1b[2J\x1b]0;x\x07\x1b[1é"),
            "\x1b[1;31mred\x1b[0m\\u{1b}[2J\\u{1b}]0;x\\u{7}\\u{1b}[1é"
        );
        assert_eq!(escape_controls_except_style("\x1b[1"), "\\u{1b}[1");
    }

    #[test]
    fn truncates_on_character_boundaries() {
        assert_eq!(truncate("ééé", 2), "éé...");
        assert_eq!(truncate("ééé", 3), "ééé");
    }
}
