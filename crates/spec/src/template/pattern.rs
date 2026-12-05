//! The launch-option pattern subset every consumer reads the same way (the kit, the build and the core).
//!
//! Stricter than the core's [`crate::args::compile_pattern`], which runs last: literals, classes, `.`, `\d \w \s`
//! escapes, groups `(...)` and `(?:...)`, `|`, and `* + ? {n} {n,} {n,m}` (a lazy `?` allowed). No lookaround,
//! backreferences, named groups, inline flags, possessive quantifiers, `{,n}`, `\A \Z \z \G`, and no repeated group
//! whose body has a quantifier or `|` (catastrophic backtracking). ASCII only; a class holds no unescaped `[` and no
//! `&&`, `--` or `~~`; no count above [`MAX_REPEAT`]. Patterns always match the whole value.

use regex::Regex;
use std::sync::LazyLock;

/// Largest count in a `{n}`, `{n,}` or `{n,m}` quantifier (the same in the kit).
pub const MAX_REPEAT: u64 = 1000;
const NESTED: &str = "nested or ambiguous repetition is not supported";

static BRACE_QUANT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\{(\d+)(?:(,)(\d*))?\}").unwrap());

/// True when the quantifier starting `text` can repeat more than once (`* + {n,} {n,m>1} {n>1}`).
fn repeats_many(text: &str) -> bool {
    if text.starts_with(['*', '+']) {
        return true;
    }
    let Some(m) = BRACE_QUANT.captures(text) else {
        return false;
    };
    let big = |s: &str| s.parse::<u64>().map_or(true, |n| n > 1);
    match (m.get(2), m.get(3).map(|x| x.as_str())) {
        (None, _) => big(&m[1]),
        (Some(_), Some("")) | (Some(_), None) => true,
        (Some(_), Some(high)) => big(high),
    }
}

/// Why `src` is outside the subset, or `None` when every consumer accepts it.
pub fn check_text_pattern(src: &str) -> Option<String> {
    if !src.is_ascii() {
        return Some("patterns must be ASCII".into());
    }
    let b = src.as_bytes();
    let n = b.len();
    let (mut i, mut in_class) = (0usize, false);
    // Per open group: (has_quantifier, has_alternation).
    let mut stack: Vec<(bool, bool)> = Vec::new();
    let (mut prev_quant, mut prev_lazy) = (false, false);
    while i < n {
        let c = b[i];
        if c == b'\\' {
            let next = b.get(i + 1).copied();
            if let Some(d) = next {
                if d.is_ascii_digit() && d != b'0' && !in_class {
                    return Some("backreferences are not supported".into());
                }
                if d == b'k' {
                    return Some("backreferences are not supported".into());
                }
                if matches!(d, b'A' | b'Z' | b'z' | b'G') {
                    return Some(format!("\\{} is not supported", d as char));
                }
            }
            i += 2;
            prev_quant = false;
            prev_lazy = false;
            continue;
        }
        if in_class {
            if c == b']' {
                in_class = false;
            } else if c == b'[' {
                return Some("a [ inside a character class must be escaped".into());
            } else if let Some(two @ ("&&" | "--" | "~~")) = src.get(i..i + 2) {
                return Some(format!("{two} inside a character class is not supported"));
            }
            i += 1;
            continue;
        }
        match c {
            b'[' => {
                in_class = true;
                prev_quant = false;
                prev_lazy = false;
                if b.get(i + 1) == Some(&b'^') {
                    i += 1;
                }
                if b.get(i + 1) == Some(&b']') {
                    i += 1; // a leading ] is a literal
                }
                i += 1;
                continue;
            }
            b'(' => {
                if b.get(i + 1) == Some(&b'?') {
                    if b.get(i + 2) != Some(&b':') {
                        return Some(
                            "lookaround, named groups, backreferences and inline flags are not supported".into(),
                        );
                    }
                    i += 2;
                }
                stack.push((false, false));
                i += 1;
                prev_quant = false;
                prev_lazy = false;
                continue;
            }
            b')' => {
                let Some((has_q, has_alt)) = stack.pop() else {
                    return Some("unbalanced parentheses".into());
                };
                let tail = &src[i + 1..];
                if (has_q || has_alt) && repeats_many(tail) {
                    return Some(NESTED.into());
                }
                if let Some(top) = stack.last_mut() {
                    top.0 |= has_q || tail.starts_with(['*', '+', '?', '{']);
                    top.1 |= has_alt;
                }
                i += 1;
                prev_quant = false;
                prev_lazy = false;
                continue;
            }
            b'|' => {
                if let Some(top) = stack.last_mut() {
                    top.1 = true;
                }
                i += 1;
                prev_quant = false;
                prev_lazy = false;
                continue;
            }
            _ => {}
        }
        let mut quant_len = 0;
        if matches!(c, b'*' | b'+' | b'?') {
            quant_len = 1;
        } else if c == b'{' {
            if b.get(i + 1) == Some(&b',') {
                return Some("{,n} quantifiers are not supported".into());
            }
            if let Some(m) = BRACE_QUANT.captures(&src[i..]) {
                let over = |g: Option<regex::Match>| {
                    g.is_some_and(|x| {
                        !x.as_str().is_empty()
                            && x.as_str().parse::<u64>().map_or(true, |v| v > MAX_REPEAT)
                    })
                };
                if over(m.get(1)) || over(m.get(3)) {
                    return Some(format!(
                        "repetition counts above {MAX_REPEAT} are not supported"
                    ));
                }
                quant_len = m.get(0).unwrap().end();
            }
        }
        if quant_len > 0 {
            if prev_quant {
                if c == b'?' && !prev_lazy {
                    prev_lazy = true; // lazy modifier, e.g. `a*?`
                    i += 1;
                    continue;
                }
                return Some("possessive or repeated quantifiers are not supported".into());
            }
            if let Some(top) = stack.last_mut() {
                top.0 = true;
            }
            prev_quant = true;
            prev_lazy = false;
            i += quant_len;
            continue;
        }
        prev_quant = false;
        prev_lazy = false;
        i += 1;
    }
    if !stack.is_empty() || in_class {
        return Some("unbalanced parentheses or brackets".into());
    }
    crate::args::compile_pattern(src)
        .err()
        .map(|e| format!("not a valid regex ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_constructs_rejected() {
        for p in [
            "(?=a)b",
            "(?!a)b",
            "(?<=a)b",
            "(?<!a)b",
            r"(a)\1",
            "(?P<n>a)(?P=n)",
            r"(?<n>a)\k<n>",
            "(?i)a",
            r"\Aa",
        ] {
            assert!(check_text_pattern(p).is_some(), "{p}");
        }
    }

    #[test]
    fn supported_subset_ok() {
        for p in ["[a-z0-9.:-]+", r"\(a\)", "[(?=]", "(?:ab|c)", r"a\\1"] {
            assert_eq!(check_text_pattern(p), None, "{p}");
        }
    }

    #[test]
    fn catastrophic_or_engine_specific_rejected() {
        for p in [
            "(a+)+b",
            "(a|aa)*",
            r"(\w*)*",
            "(?:a+){2,}",
            "a++",
            "a*+",
            "a{2}+",
            "a{,3}",
            "a+)+(?:b",
            "a*)*(?:b",
            "a)(b",
            "(a",
        ] {
            assert!(check_text_pattern(p).is_some(), "{p}");
        }
    }

    #[test]
    fn nested_message() {
        assert!(check_text_pattern("(a+)+b")
            .unwrap()
            .contains("nested or ambiguous repetition"));
    }

    #[test]
    fn safe_shapes_accepted() {
        for p in [
            "a+b*",
            "(ab)+",
            "[a-z]+(-[a-z]+)?",
            "(abc){2}",
            "a*?b",
            "a{2,3}",
        ] {
            assert_eq!(check_text_pattern(p), None, "{p}");
        }
    }

    #[test]
    fn dialect_rejects_what_engines_read_differently() {
        for p in [
            "[[a-z]+",
            "[a-z&&[^q]]+",
            "[a--b]",
            "[a~~b]",
            "a{1,5000}",
            "a{1001}",
            "a{2000,}",
            "é+",
        ] {
            assert!(check_text_pattern(p).is_some(), "{p}");
        }
    }

    #[test]
    fn dialect_accepts() {
        for p in [
            r"[\w.-]{1,253}",
            r"\w{1,500}",
            "a{1,1000}",
            r"[\[\]]+",
            "[]a]+",
            r"\{1,5000\}",
            "[a-]+",
        ] {
            assert_eq!(check_text_pattern(p), None, "{p}");
        }
    }

    #[test]
    fn full_match_and_ascii_classes() {
        let p = crate::args::compile_pattern("abc").unwrap();
        assert!(p.is_match(b"abc"));
        assert!(!p.is_match(b"xxabcxx"));
        assert!(!p.is_match(b"abc\n"));
        let host = crate::args::compile_pattern(r"[\w.-]{1,253}").unwrap();
        assert!(host.is_match("play.example-1.com".as_bytes()));
        assert!(!host.is_match("café.com".as_bytes()));
    }
}
