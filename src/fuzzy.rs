use std::cmp::Ordering;

/// Zero-allocation case-insensitive string comparison for sorting.
pub fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        a.bytes()
            .map(|x| x.to_ascii_lowercase())
            .cmp(b.bytes().map(|x| x.to_ascii_lowercase()))
    } else {
        a.chars()
            .flat_map(char::to_lowercase)
            .cmp(b.chars().flat_map(char::to_lowercase))
    }
}

/// Pre-normalized query for zero-allocation matching across thousands of candidates.
pub enum PreparedQuery {
    Ascii(Vec<u8>),
    Unicode(Vec<char>),
}

impl PreparedQuery {
    pub fn new(query: &str) -> Option<Self> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.is_ascii() {
            Some(Self::Ascii(
                trimmed.bytes().map(|b| b.to_ascii_lowercase()).collect(),
            ))
        } else {
            Some(Self::Unicode(
                trimmed.chars().flat_map(char::to_lowercase).collect(),
            ))
        }
    }

    pub fn score(&self, candidate: &str) -> Option<i32> {
        match self {
            Self::Ascii(q) if candidate.is_ascii() => score_ascii(q, candidate.as_bytes()),
            Self::Ascii(q) => {
                let q_chars: Vec<char> = q.iter().map(|&b| b as char).collect();
                let c_chars: Vec<char> = candidate.chars().flat_map(char::to_lowercase).collect();
                score_chars(&q_chars, &c_chars)
            }
            Self::Unicode(q_chars) => {
                let c_chars: Vec<char> = candidate.chars().flat_map(char::to_lowercase).collect();
                score_chars(q_chars, &c_chars)
            }
        }
    }
}

/// Case-insensitive fuzzy scorer prioritizing exact, prefix, word-boundary,
/// contiguous substring, and ordered subsequence matches.
#[cfg(test)]
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    PreparedQuery::new(query)?.score(candidate)
}

#[inline]
fn is_separator_byte(b: u8) -> bool {
    matches!(b, b' ' | b'-' | b'_' | b'.' | b'/' | b'\\')
}

#[inline]
fn is_separator(ch: char) -> bool {
    matches!(ch, ' ' | '-' | '_' | '.' | '/' | '\\')
}

#[inline]
fn eq_ascii_lower(slice: &[u8], q_lower: &[u8]) -> bool {
    slice.len() == q_lower.len()
        && slice
            .iter()
            .zip(q_lower)
            .all(|(&c, &q)| c.to_ascii_lowercase() == q)
}

fn score_ascii(q_lower: &[u8], c: &[u8]) -> Option<i32> {
    if q_lower.is_empty() || q_lower.len() > c.len() {
        return None;
    }

    if c.len() == q_lower.len() && eq_ascii_lower(c, q_lower) {
        return Some(10_000);
    }

    let len_diff = (c.len() - q_lower.len()) as i32;

    if eq_ascii_lower(&c[..q_lower.len()], q_lower) {
        return Some(5_000 - len_diff);
    }

    for i in 1..=(c.len() - q_lower.len()) {
        if is_separator_byte(c[i - 1]) && eq_ascii_lower(&c[i..i + q_lower.len()], q_lower) {
            return Some(3_000 - (i as i32) * 10 - len_diff);
        }
    }

    for i in 0..=(c.len() - q_lower.len()) {
        if eq_ascii_lower(&c[i..i + q_lower.len()], q_lower) {
            return Some(2_000 - (i as i32) * 10 - len_diff);
        }
    }

    let mut qi = 0usize;
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;

    for (ci, &b) in c.iter().enumerate() {
        if qi < q_lower.len() && b.to_ascii_lowercase() == q_lower[qi] {
            if ci == 0 {
                score += 60;
            } else if is_separator_byte(c[ci - 1]) {
                score += 50;
            }
            if let Some(prev) = prev_match {
                if ci == prev + 1 {
                    score += 40;
                } else {
                    score -= ((ci - prev - 1) as i32) * 2;
                }
            }
            prev_match = Some(ci);
            qi += 1;
        }
    }

    if qi == q_lower.len() {
        score -= c.len() as i32;
        Some(score.min(1_000))
    } else {
        None
    }
}

fn score_chars(q: &[char], c: &[char]) -> Option<i32> {
    if q.is_empty() || q.len() > c.len() {
        return None;
    }

    if q == c {
        return Some(10_000);
    }

    let len_diff = (c.len() - q.len()) as i32;

    if c.starts_with(q) {
        return Some(5_000 - len_diff);
    }

    for i in 1..=(c.len() - q.len()) {
        if is_separator(c[i - 1]) && c[i..i + q.len()] == *q {
            return Some(3_000 - (i as i32) * 10 - len_diff);
        }
    }

    for i in 0..=(c.len() - q.len()) {
        if c[i..i + q.len()] == *q {
            return Some(2_000 - (i as i32) * 10 - len_diff);
        }
    }

    let mut qi = 0usize;
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;

    for (ci, &ch) in c.iter().enumerate() {
        if qi < q.len() && ch == q[qi] {
            if ci == 0 {
                score += 60;
            } else if is_separator(c[ci - 1]) {
                score += 50;
            }
            if let Some(prev) = prev_match {
                if ci == prev + 1 {
                    score += 40;
                } else {
                    score -= ((ci - prev - 1) as i32) * 2;
                }
            }
            prev_match = Some(ci);
            qi += 1;
        }
    }

    if qi == q.len() {
        score -= c.len() as i32;
        Some(score.min(1_000))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{cmp_ignore_case, score, PreparedQuery};
    use std::cmp::Ordering;

    #[test]
    fn empty_query_returns_none() {
        assert_eq!(score("", "Notepad"), None);
        assert_eq!(score("   ", "Notepad"), None);
    }

    #[test]
    fn ranking_tiers_preserve_expected_order() {
        let exact = score("code", "Code").unwrap();
        let prefix = score("code", "Code Insider").unwrap();
        let boundary = score("code", "Visual Studio Code").unwrap();
        let substr = score("code", "Mycodeapp").unwrap();
        let subseq = score("vsc", "Visual Studio Code").unwrap();

        assert!(exact > prefix);
        assert!(prefix > boundary);
        assert!(boundary > substr);
        assert!(substr > subseq);
    }

    #[test]
    fn non_matching_returns_none() {
        assert_eq!(score("xyz", "Notepad"), None);
        assert_eq!(score("notepadplus", "Notepad"), None);
    }

    #[test]
    fn case_insensitive_subsequence() {
        assert!(score("wt", "Windows Terminal").is_some());
        assert!(score("PS", "Windows PowerShell").is_some());
    }

    #[test]
    fn prepared_query_and_cmp_ignore_case_work_for_ascii_and_unicode() {
        let pq = PreparedQuery::new("  code  ").unwrap();
        assert_eq!(pq.score("Code"), Some(10_000));
        assert_eq!(pq.score("VS Code"), score("code", "VS Code"));

        let uq = PreparedQuery::new("café").unwrap();
        assert_eq!(uq.score("CAFÉ"), Some(10_000));
        assert_eq!(cmp_ignore_case("alpha", "Beta"), Ordering::Less);
        assert_eq!(cmp_ignore_case("Gamma", "gamma"), Ordering::Equal);
    }
}
