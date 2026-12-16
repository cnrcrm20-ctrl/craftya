//! Status state yanıtı (server list ping) çözümleyicisi.
//!
//! Vanilla status yanıtı JSON'dur. Seri kütüphane (serde) kullanmadan,
//! protokoldeki düz anahtar/değer çiftlerini tarayan minimal bir okuyucu.
//! Kural: hedef anahtar ilk "anahtar": değeri olarak bulunur (vanilla
//! JSON sıralamasında "version" en baştadır).

/// Server list ping sonucu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusResponse {
    pub protocol: i32,
    pub version_name: String,
    pub players_online: i32,
    pub players_max: i32,
}

/// JSON içinde `key` için değerin başladığı yeri bulur (tırnak dışı, kaçışlı).
fn find_value<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let b = json.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'"' {
            i += 1;
            continue;
        }
        // String anahtar oku
        let start = i + 1;
        let mut j = start;
        let mut escaped = false;
        while j < b.len() {
            if escaped {
                escaped = false;
            } else if b[j] == b'\\' {
                escaped = true;
            } else if b[j] == b'"' {
                break;
            }
            j += 1;
        }
        if j >= b.len() {
            return None;
        }
        // Kapatıştan sonra `:` varsa bu bir anahtar
        let mut k = j + 1;
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k < b.len() && b[k] == b':' {
            if &json[start..j] == key {
                k += 1;
                while k < b.len() && b[k].is_ascii_whitespace() {
                    k += 1;
                }
                return Some(&json[k..]);
            }
            i = k + 1;
        } else {
            i = j + 1;
        }
    }
    None
}

fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'b' => out.push('\u{0008}'),
            'f' => out.push('\u{000C}'),
            'u' => {
                let hex: String = chars.by_ref().take(4).collect();
                if hex.len() != 4 {
                    return None;
                }
                let code = u32::from_str_radix(&hex, 16).ok()?;
                out.push(char::from_u32(code)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Değer metninden i64 okur.
pub fn json_i64(json: &str, key: &str) -> Option<i64> {
    let text = find_value(json, key)?;
    let t = text.trim_start();
    let end = t
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(t.len());
    if end == 0 {
        return None;
    }
    t[..end].parse().ok()
}

/// Değer metninden string okur (escape'ler çözülür).
pub fn json_string(json: &str, key: &str) -> Option<String> {
    let text = find_value(json, key)?.trim_start();
    if !text.starts_with('"') {
        return None;
    }
    let b = text.as_bytes();
    let mut j = 1;
    let mut escaped = false;
    while j < b.len() {
        if escaped {
            escaped = false;
        } else if b[j] == b'\\' {
            escaped = true;
        } else if b[j] == b'"' {
            break;
        }
        j += 1;
    }
    if j >= b.len() {
        return None;
    }
    unescape(&text[1..j])
}

/// Vanilla status JSON'unu çözer.
pub fn parse_status(json: &str) -> Option<StatusResponse> {
    Some(StatusResponse {
        protocol: json_i64(json, "protocol")? as i32,
        version_name: json_string(json, "name")?,
        players_online: json_i64(json, "online")? as i32,
        players_max: json_i64(json, "max")? as i32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"version":{"name":"1.21.4","protocol":769},"players":{"max":20,"online":3},"description":{"text":"Bir \u00a7aCraft sunucusu"},"favicon":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==" }"#;

    #[test]
    fn parses_vanilla_like_status() {
        let st = parse_status(SAMPLE).unwrap();
        assert_eq!(st.protocol, 769);
        assert_eq!(st.version_name, "1.21.4");
        assert_eq!(st.players_online, 3);
        assert_eq!(st.players_max, 20);
    }

    #[test]
    fn missing_field_returns_none() {
        assert!(parse_status(r#"{"version":{"name":"1.21"}}"#).is_none());
        assert!(json_i64(SAMPLE, "yok").is_none());
    }

    #[test]
    fn description_text_does_not_confuse_keys() {
        // "text" anahtarının string değeri içindeki tırnaklar tarayıcıyı bozmamalı
        let st = parse_status(SAMPLE).unwrap();
        assert_eq!(st.protocol, 769);
        // kaçışlı string değeri okunabiliyor
        assert_eq!(
            json_string(SAMPLE, "text").as_deref(),
            Some("Bir §aCraft sunucusu")
        );
    }

    #[test]
    fn negative_numbers_parse() {
        assert_eq!(json_i64(r#"{"a":-5}"#, "a"), Some(-5));
        assert_eq!(json_i64(r#"{ "a" : 42 }"#, "a"), Some(42));
    }

    #[test]
    fn basic_escapes_work() {
        assert_eq!(
            json_string(r#"{"s":"a\"b\\c\nd"}"#, "s").as_deref(),
            Some("a\"b\\c\nd")
        );
    }
}
