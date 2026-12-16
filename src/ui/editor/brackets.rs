//! Line-based bracket navigation. The last bracket on the active line is the anchor.

pub fn matching_bracket_line(text: &str, line: usize) -> Option<(char, usize)> {
    let start = match line {
        0 => return None,
        1 => 0,
        _ => text.match_indices('\n').nth(line - 2)?.0 + 1,
    };
    let row = text[start..].split('\n').next()?;
    let offset = start + row.rfind(['(', ')', '[', ']', '{', '}'])?;
    let anchor = text.as_bytes()[offset];
    let (mate, forward) = match anchor {
        b'(' => (b')', true),
        b'[' => (b']', true),
        b'{' => (b'}', true),
        b')' => (b'(', false),
        b']' => (b'[', false),
        b'}' => (b'{', false),
        _ => unreachable!("only ASCII brackets are selected"),
    };
    let distance = if forward {
        scan(text[offset + 1..].bytes(), anchor, mate)?
    } else {
        scan(text[..offset].bytes().rev(), anchor, mate)?
    };
    // Same-line pairs need no line jump or secondary highlight.
    if distance == 0 {
        return None;
    }
    Some((char::from(mate), if forward { line + distance } else { line - distance }))
}

fn scan(bytes: impl Iterator<Item = u8>, anchor: u8, mate: u8) -> Option<usize> {
    let mut depth = 1;
    let mut lines = 0;
    for byte in bytes {
        if byte == b'\n' {
            lines += 1;
        } else if byte == anchor {
            depth += 1;
        } else if byte == mate {
            depth -= 1;
            if depth == 0 {
                return Some(lines);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_bracket_anchors_the_scan() {
        let text = "if a {\n} else {\n    nested {\n    }\n}";
        assert_eq!(matching_bracket_line(text, 2), Some(('}', 5)));
        assert_eq!(matching_bracket_line(text, 5), Some(('{', 2)));
        assert_eq!(matching_bracket_line("🪐 f(g(\nx)\n)", 1), Some((')', 2)));
        assert_eq!(matching_bracket_line("[[\n]\n]", 1), Some((']', 2)));
    }

    #[test]
    fn no_jump_for_inline_missing_or_invalid_targets() {
        for (text, line) in [("()", 1), ("[", 1), ("}", 1), ("x", 1), ("", 0), ("[\n]", 3)] {
            assert_eq!(matching_bracket_line(text, line), None);
        }
    }
}
