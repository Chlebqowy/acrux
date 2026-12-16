//! Comment selected lines as one edit. Block delimiters must be paired on the same line.

/// The line-comment prefix (and suffix) of a filetype as `detect_filetype` names it.
pub(super) fn comment_of(filetype: &str) -> (&'static str, &'static str) {
    match filetype.to_ascii_lowercase().as_str() {
        "python" | "ruby" | "perl" | "toml" | "yaml" | "makefile" | "dockerfile" | "r"
        | "powershell" => ("#", ""),
        name if name.contains("shell") || name.contains("bash") || name.contains("fish") => {
            ("#", "")
        }
        "lua" | "sql" | "haskell" => ("--", ""),
        "lisp" | "clojure" => (";", ""),
        "html" | "xml" | "markdown" => ("<!--", "-->"),
        "css" => ("/*", "*/"),
        "plain text" => ("#", ""),
        _ => ("//", ""),
    }
}

/// Byte ranges exclude indentation and trailing whitespace. Targets are sorted,
/// unique, one-based cursor lines.
fn line_bodies(text: &str, targets: &[usize]) -> Vec<std::ops::Range<usize>> {
    let mut selected = targets.iter().copied().peekable();
    let mut ranges = Vec::new();
    let mut offset = 0;
    for (index, row) in text.split_inclusive('\n').enumerate() {
        if selected.peek().is_none() {
            break;
        }
        let end = offset + row.len();
        if selected.next_if_eq(&(index + 1)).is_some() {
            let body = row.trim();
            if !body.is_empty() {
                let start = end - row.trim_start().len();
                ranges.push(start..start + body.len());
            }
        }
        offset = end;
    }

    ranges
}

/// Remove only the padding inserted by the editor. Reject an incomplete block
/// or adjacent blocks instead of stripping a delimiter from unrelated code.
fn uncomment<'a>(body: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let inner = body.strip_prefix(open)?.strip_suffix(close)?;
    let inner = inner.strip_prefix(' ').unwrap_or(inner);
    if close.is_empty() {
        return Some(inner);
    }
    if inner.contains(close) || inner.contains(open) {
        return None;
    }
    Some(inner.strip_suffix(' ').unwrap_or(inner))
}

pub(super) fn toggle(text: &str, targets: &[usize], filetype: &str) -> String {
    let (open, close) = comment_of(filetype);
    let ranges = line_bodies(text, targets);
    let remove = ranges
        .iter()
        .all(|range| text[range.clone()].starts_with(open));
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for range in ranges {
        let body = &text[range.clone()];
        out.push_str(&text[copied..range.start]);
        copied = range.end;
        if remove {
            let Some(inner) = uncomment(body, open, close) else {
                return text.to_owned();
            };
            out.push_str(inner);
        } else if close.is_empty() {
            out.push_str(open);
            out.push(' ');
            out.push_str(body);
        } else if body.contains(open) || body.contains(close) {
            return text.to_owned();
        } else {
            out.push_str(&format!("{open} {body} {close}"));
        }
    }
    out.push_str(&text[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_follow_the_filetype_and_toggle_back() {
        for (filetype, plain, commented) in [
            ("Rust", "    let a;", "    // let a;"),
            ("Python", "x = 1", "# x = 1"),
            ("HTML", "<p>", "<!-- <p> -->"),
        ] {
            assert_eq!(toggle(plain, &[1], filetype), commented);
            assert_eq!(toggle(commented, &[1], filetype), plain);
        }
        assert_eq!(toggle("", &[1], "Rust"), "");
    }

    #[test]
    fn block_comments_preserve_indentation_blank_lines_and_trailing_space() {
        let original = "\t<p>🪐</p>  \n  \n<b>\t\n";
        let commented = toggle(original, &[1, 2, 3], "HTML");
        assert_eq!(commented, "\t<!-- <p>🪐</p> -->  \n  \n<!-- <b> -->\t\n");
        assert_eq!(toggle(&commented, &[1, 2, 3], "HTML"), original);
        assert_eq!(toggle("a {}  ", &[1], "CSS"), "/* a {} */  ");
    }

    #[test]
    fn incomplete_block_comments_are_not_stripped_or_nested() {
        for line in [
            "<!-- start",
            "end -->",
            "<!-- x --> y",
            "x <!-- y -->",
            "<!-- x --> <!-- y -->",
        ] {
            assert_eq!(toggle(line, &[1], "HTML"), line);
        }
    }
}
