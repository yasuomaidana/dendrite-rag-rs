//! Step normalization: the identity a step is cached and matched by.

/// Leading Gherkin keywords dropped before matching.
const KEYWORDS: &[&str] = &["given", "when", "then", "and", "but"];

/// Lowercases, collapses whitespace, drops one leading Gherkin keyword and trailing punctuation:
/// `"  Given the user  LOGS in."` is `"the user logs in"`.
pub fn normalize(text: &str) -> String {
    let lower = text.trim_end_matches(['.', '!', '?', ':', ';']).to_lowercase();
    let mut words = lower.split_whitespace().peekable();
    if words.peek().is_some_and(|w| KEYWORDS.contains(w)) {
        words.next();
    }
    words.collect::<Vec<_>>().join(" ")
}

/// The BLAKE3 hash of the normalized step, first 32 hex characters.
pub fn step_hash(text: &str) -> String {
    blake3::hash(normalize(text).as_bytes()).to_hex()[..32].to_string()
}

/// `1 - levenshtein(a, b) / max(len)` over characters: 1 for equal strings, 0 for nothing in common.
pub fn similarity(a: &str, b: &str) -> f32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 1.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitution = diagonal + usize::from(ca != cb);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    1.0 - row[b.len()] as f32 / longest as f32
}
