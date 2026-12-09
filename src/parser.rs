//! Placeholder scanner (upstream `replacer/CharsReplacer.java`).
//!
//! One left-to-right pass over the input, with no regex and no rescan of substituted text. The
//! identifier is lowercased for lookup; parameters keep their original case. A `None` lookup
//! result restores the literal placeholder, including the original identifier casing.

use crate::Closure;

/// Single-pass upstream `CharsReplacer` equivalent. `on_placeholder` receives the
/// **lowercased** identifier (the original casing is only used for literal restore) and the raw
/// params. Return `None` to restore the literal placeholder.
pub fn resolve_with<F>(text: &str, closure: Closure, mut on_placeholder: F) -> String
where
    F: FnMut(&str, &str) -> Option<String>,
{
    let head = closure.head();
    let tail = closure.tail();
    let head_len = head.len_utf8();
    let tail_len = tail.len_utf8();

    let Some(mut start) = find_char(text, head, 0) else {
        return text.to_string();
    };

    let length = text.len();
    let mut out = String::with_capacity(length + (length >> 3));
    let mut cursor = 0usize;

    loop {
        if start > cursor {
            out.push_str(&text[cursor..start]);
        }

        let Some(end) = find_char(text, tail, start + head_len) else {
            out.push_str(&text[start..]);
            return out;
        };

        let mut underscore = None;
        let mut invalid = false;

        for (offset, current) in text[start + head_len..end].char_indices() {
            let index = start + head_len + offset;

            if current == ' ' && underscore.is_none() {
                invalid = true;
                break;
            }

            if current == '_' && underscore.is_none() {
                underscore = Some(index);
            }
        }

        if invalid {
            // Upstream consumes only the opening delimiter and resumes at `start + 1`.
            out.push(head);
            cursor = start + head_len;

            match find_char(text, head, cursor) {
                Some(next) => start = next,
                None => break,
            }
            continue;
        }

        match underscore {
            Some(index) => {
                let identifier = &text[start + head_len..index];
                let params = &text[index + 1..end];

                match on_placeholder(&identifier.to_ascii_lowercase(), params) {
                    Some(value) => out.push_str(&value),
                    None => {
                        out.push(head);
                        out.push_str(identifier);
                        out.push('_');
                        out.push_str(params);
                        out.push(tail);
                    }
                }

                cursor = end + tail_len;
                match find_char(text, head, cursor) {
                    Some(next) => start = next,
                    None => break,
                }
            }
            None => {
                out.push_str(&text[start..end + tail_len]);
                cursor = end + tail_len;

                match find_char(text, head, cursor) {
                    Some(next) => start = next,
                    None => break,
                }
            }
        }
    }

    if cursor < length {
        out.push_str(&text[cursor..]);
    }

    out
}

/// Cheap presence check: two `%` characters anywhere (upstream `containsPlaceholders`).
pub fn contains_placeholders(text: &str) -> bool {
    match text.find('%') {
        Some(first) => text[first + 1..].contains('%'),
        None => false,
    }
}

/// Cheap presence check: `{` followed by `}` anywhere (upstream `containsBracketPlaceholders`).
pub fn contains_bracket_placeholders(text: &str) -> bool {
    match text.find('{') {
        Some(open) => text[open + 1..].contains('}'),
        None => false,
    }
}

/// One relational placeholder occurrence (`%rel_<identifier>_<params>%`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationalMatch {
    pub start: usize,
    pub end: usize,
    pub identifier: String,
    pub params: String,
}

/// Upstream `%rel_...%` scan; identifier is lowercased, `index <= 0` candidates are skipped.
pub fn scan_relational(text: &str) -> Vec<RelationalMatch> {
    let mut matches = Vec::new();
    let mut search = 0usize;

    while let Some(start) = find_char(text, '%', search) {
        let Some(close) = find_char(text, '%', start + 1) else {
            break;
        };

        let content = &text[start + 1..close];

        if let Some(rest) = content.strip_prefix("rel_")
            && let Some(index) = rest.find('_')
            && index > 0
        {
            matches.push(RelationalMatch {
                start,
                end: close + 1,
                identifier: rest[..index].to_ascii_lowercase(),
                params: rest[index + 1..].to_string(),
            });
        }

        search = close + 1;
    }

    matches
}

fn find_char(text: &str, needle: char, from: usize) -> Option<usize> {
    guard_index(text, from)?;
    text[from..].find(needle).map(|offset| from + offset)
}

fn guard_index(text: &str, index: usize) -> Option<()> {
    if index <= text.len() && text.is_char_boundary(index) {
        Some(())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(text: &str) -> String {
        resolve_with(text, Closure::Percent, |identifier, params| {
            match (identifier, params) {
                ("player", "name") => Some("Steve".to_string()),
                ("player", "display name") => Some("Display Name".to_string()),
                ("empty", "x") => Some(String::new()),
                ("echo", params) => Some(params.to_ascii_uppercase()),
                ("dup", "x") => Some("%dup_x%".to_string()),
                _ => None,
            }
        })
    }

    #[test]
    fn percent_basics() {
        assert_eq!(resolve("Hello %player_name%!"), "Hello Steve!");
        assert_eq!(resolve("%player_display name%"), "Display Name");
        assert_eq!(resolve("%PLAYER_name%"), "Steve");
        assert_eq!(resolve("%echo_MiXeD%"), "MIXED");
        assert_eq!(resolve("%empty_x%"), "");
    }

    #[test]
    fn literal_passthrough() {
        assert_eq!(resolve("%player%"), "%player%");
        assert_eq!(resolve("%%"), "%%");
        assert_eq!(resolve("%unknown_x%"), "%unknown_x%");
        assert_eq!(resolve("%Unknown_x%"), "%Unknown_x%");
        assert_eq!(resolve("%_x%"), "%_x%");
        assert_eq!(resolve("abc%def"), "abc%def");
    }

    #[test]
    fn space_invalidation() {
        assert_eq!(resolve("%a b_c%"), "%a b_c%");
        assert_eq!(resolve("x %a b_c% y"), "x %a b_c% y");
        assert_eq!(resolve("%player_display name%"), "Display Name");
    }

    #[test]
    fn replacements_are_not_rescanned() {
        assert_eq!(resolve("%dup_x%"), "%dup_x%");
    }

    #[test]
    fn bracket_closure() {
        let bracket = |identifier: &str, params: &str| match (identifier, params) {
            ("player", "name") => Some("Steve".to_string()),
            _ => None,
        };
        assert_eq!(
            resolve_with("Hi {PLAYER_name} {x_y}", Closure::Bracket, bracket),
            "Hi Steve {x_y}"
        );
        assert_eq!(
            resolve_with("{player_name", Closure::Bracket, bracket),
            "{player_name"
        );
    }

    #[test]
    fn contains_checks() {
        assert!(contains_placeholders("%a_b%"));
        assert!(contains_placeholders("50% off, 20% more"));
        assert!(!contains_placeholders("50% off"));
        assert!(contains_bracket_placeholders("{a_b}"));
        assert!(!contains_bracket_placeholders("{a_b"));
        assert!(!contains_bracket_placeholders("a_b}"));
    }

    #[test]
    fn relational_scan() {
        assert_eq!(scan_relational("%rel_foo%"), Vec::new());
        assert_eq!(scan_relational("%rel__bar%"), Vec::new());
        assert_eq!(
            scan_relational("%rel_Foo_Bar%"),
            vec![RelationalMatch {
                start: 0,
                end: 13,
                identifier: "foo".to_string(),
                params: "Bar".to_string(),
            }]
        );
        assert_eq!(scan_relational("%REL_foo_bar%"), Vec::new());
        assert_eq!(scan_relational("%rel_foo_bar% %rel_foo_bar%").len(), 2);
    }
}
