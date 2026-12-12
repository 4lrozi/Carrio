/// Case-insensitive fuzzy scorer prioritizing exact, prefix, word-boundary,
/// contiguous substring, and ordered subsequence matches.
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    let q_trimmed = query.trim();
    if q_trimmed.is_empty() {
        return None;
    }

    let q_lower = q_trimmed.to_lowercase();
    let c_lower = candidate.to_lowercase();

    if q_lower == c_lower {
        return Some(10_000);
    }

    let q_chars: Vec<char> = q_lower.chars().collect();
    let c_chars: Vec<char> = c_lower.chars().collect();
    if q_chars.len() > c_chars.len() {
        return None;
    }

    let len_diff = (c_chars.len() - q_chars.len()) as i32;

    if c_chars.starts_with(&q_chars) {
        return Some(5_000 - len_diff);
    }

    if let Some(wb_pos) = find_word_boundary_match(&q_chars, &c_chars) {
        return Some(3_000 - (wb_pos as i32) * 10 - len_diff);
    }

    if let Some(sub_pos) = find_substring_match(&q_chars, &c_chars) {
        return Some(2_000 - (sub_pos as i32) * 10 - len_diff);
    }

    score_subsequence(&q_chars, &c_chars)
}

fn is_separator(ch: char) -> bool {
    matches!(ch, ' ' | '-' | '_' | '.' | '/' | '\\')
}

fn find_word_boundary_match(q: &[char], c: &[char]) -> Option<usize> {
    if q.is_empty() || q.len() > c.len() {
        return None;
    }
    for i in 1..=(c.len() - q.len()) {
        if is_separator(c[i - 1]) && c[i..i + q.len()] == *q {
            return Some(i);
        }
    }
    None
}

fn find_substring_match(q: &[char], c: &[char]) -> Option<usize> {
    if q.is_empty() || q.len() > c.len() {
        return None;
    }
    (0..=(c.len() - q.len())).find(|&i| c[i..i + q.len()] == *q)
}

fn score_subsequence(q: &[char], c: &[char]) -> Option<i32> {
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
    use super::score;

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
}
