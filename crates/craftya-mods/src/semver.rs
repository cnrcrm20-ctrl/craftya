//! Semantik sürüm karşılaştırma — Fabric bağımlılık aralıkları alt kümesi.
//!
//! Desteklenen biçimler (fabric commonly-used):
//! - `*` / boş — her zaman eşleşir
//! - `1.20.1` — tam eşitlik
//! - `>=1.20 <1.21` — boşlukla AND (virgül de AND)
//! - `^1.2.0` — uyumlu: `>=1.2.0 <2.0.0` (0.x için `>=0.2.0 <0.3.0`)
//! - `1.20.x` / `1.20.*` / `1.*` — kısmi eşitlik

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(Vec<u64>);

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().split(['-', '+']).next().unwrap_or("");
        if s.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        for p in s.split('.') {
            let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                return None;
            }
            parts.push(digits.parse().ok()?);
        }
        Some(Version(parts))
    }
}

fn cmp_at(a: &Version, b: &Version, idx: usize) -> std::cmp::Ordering {
    let x = a.0.get(idx).copied().unwrap_or(0);
    let y = b.0.get(idx).copied().unwrap_or(0);
    x.cmp(&y)
}

fn cmp_ver(a: &Version, b: &Version) -> std::cmp::Ordering {
    let n = a.0.len().max(b.0.len());
    for i in 0..n {
        let c = cmp_at(a, b, i);
        if c != std::cmp::Ordering::Equal {
            return c;
        }
    }
    std::cmp::Ordering::Equal
}

fn caret_upper(v: &Version) -> Version {
    // ^0.2.3 → <0.3.0 ; ^1.2.3 → <2.0.0
    let mut u = v.0.clone();
    while u.len() < 3 {
        u.push(0);
    }
    if u[0] == 0 {
        u[1] += 1;
        u[2] = 0;
        u.truncate(3);
        // ^0.0.x → sadece patch artışı (nadir; ^0.0.3 → <0.0.4)
        if v.0.len() >= 2 && v.0[1] == 0 {
            u[1] = 0;
            u[2] = v.0[2] + 1;
        }
    } else {
        u[0] += 1;
        u[1] = 0;
        u[2] = 0;
        u.truncate(3);
    }
    Version(u)
}

fn satisfies_comparator(ver: &Version, tok: &str) -> bool {
    let tok = tok.trim();
    if tok.is_empty() || tok == "*" || tok == "latest" {
        return true;
    }
    if let Some(rest) = tok.strip_prefix('^') {
        let Some(lower) = Version::parse(rest) else { return false };
        return cmp_ver(ver, &lower) != std::cmp::Ordering::Less
            && cmp_ver(ver, &caret_upper(&lower)) == std::cmp::Ordering::Less;
    }
    for (op, rest) in [(">=", ""), ("<=", ""), (">", ""), ("<", ""), ("=", "")] {
        if let Some(v) = rest.strip_prefix(op) {
            let Some(rhs) = Version::parse(v) else { return false };
            return match op {
                ">=" => cmp_ver(ver, &rhs) != std::cmp::Ordering::Less,
                "<=" => cmp_ver(ver, &rhs) != std::cmp::Ordering::Greater,
                ">" => cmp_ver(ver, &rhs) == std::cmp::Ordering::Greater,
                "<" => cmp_ver(ver, &rhs) == std::cmp::Ordering::Less,
                _ => cmp_ver(ver, &rhs) == std::cmp::Ordering::Equal,
            };
        }
    }
    // Kısıtlı eşitlik: 1.20.x / 1.20.* / 1.*
    if tok.ends_with(['.', '*']) || tok.ends_with(".x") {
        let prefix = tok.trim_end_matches(['*', 'x']).trim_end_matches('.');
        let Some(pv) = Version::parse(prefix) else { return false };
        for i in 0..pv.0.len() {
            if cmp_at(ver, &pv, i) != std::cmp::Ordering::Equal {
                return false;
            }
        }
        return true;
    }
    // Tam eşitlik
    match Version::parse(tok) {
        Some(rhs) => cmp_ver(ver, &rhs) == std::cmp::Ordering::Equal,
        None => false,
    }
}

/// `version`, `range` ile eşleşiyor mu? Tüm aralık token'ları AND.
pub fn satisfies(version: &str, range: &str) -> bool {
    let range = range.trim();
    if range.is_empty() || range == "*" {
        return true;
    }
    let Some(ver) = Version::parse(version) else { return false };
    let tokens: Vec<&str> = range
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return true;
    }
    tokens.iter().all(|t| satisfies_comparator(&ver, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match() {
        assert!(satisfies("1.20.1", "1.20.1"));
        assert!(!satisfies("1.20.2", "1.20.1"));
    }

    #[test]
    fn wildcard_and_empty() {
        assert!(satisfies("9.9.9", "*"));
        assert!(satisfies("9.9.9", ""));
    }

    #[test]
    fn range_and_tokens() {
        assert!(satisfies("1.20.1", ">=1.20 <1.21"));
        assert!(!satisfies("1.21", ">=1.20 <1.21"));
        assert!(satisfies("0.14.21", ">=0.14.0"));
        assert!(satisfies("1.20.1", ">=1.19.2, <1.21.1"));
    }

    #[test]
    fn caret_ranges() {
        assert!(satisfies("1.5.0", "^1.2.0"));
        assert!(!satisfies("2.0.0", "^1.2.0"));
        assert!(satisfies("0.2.9", "^0.2.3"));
        assert!(!satisfies("0.3.0", "^0.2.3"));
    }

    #[test]
    fn partial_wildcards() {
        assert!(satisfies("1.20.5", "1.20.x"));
        assert!(satisfies("1.20.5", "1.20.*"));
        assert!(!satisfies("1.21.0", "1.20.x"));
        assert!(satisfies("1.9.4", "1.*"));
    }

    #[test]
    fn garbage_range_never_matches() {
        assert!(!satisfies("1.0.0", ">=abc"));
        assert!(!satisfies("not-a-version", "1.0.0"));
    }
}
