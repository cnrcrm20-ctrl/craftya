//! Minimal ZIP okuyucu — Fabric JAR dosyaları için.
//!
//! Yalnızca gerekli olan: son-ek-CD (EOCD) → merkez dizin → yerel başlık →
//! veri. Deflate için `craftya-protocol::inflate` (ham deflate) kullanılır;
//! stored (0) girişleri doğrudan kopyalanır. Dizin girişleri atlanır.

use std::collections::HashMap;

use craftya_protocol::inflate;

#[derive(Debug, PartialEq)]
pub struct ZipError(pub String);

impl std::fmt::Display for ZipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ZIP hatası: {}", self.0)
    }
}
impl std::error::Error for ZipError {}

fn err(msg: &str) -> ZipError {
    ZipError(msg.to_string())
}

/// ZIP dosyasını okur: isim → içerik. İsimler `/` ayraçlı.
pub fn read_zip(data: &[u8]) -> Result<HashMap<String, Vec<u8>>, ZipError> {
    // EOCD ara: imza PK\x05\x06, en fazla 64K+22 son baytta
    let eocd = find_eocd(data).ok_or_else(|| err("EOCD bulunamadı"))?;
    let cd_offset = u32::from_le_bytes(data[eocd + 16..eocd + 20].try_into().unwrap()) as usize;
    let cd_count = u16::from_le_bytes(data[eocd + 10..eocd + 12].try_into().unwrap()) as usize;

    let mut out = HashMap::new();
    let mut p = cd_offset;
    for _ in 0..cd_count {
        if data.get(p..p + 4) != Some(b"PK\x01\x02") {
            return Err(err("merkez dizin girişi bozuk"));
        }
        let method = u16::from_le_bytes(data[p + 10..p + 12].try_into().unwrap());
        let comp_size = u32::from_le_bytes(data[p + 20..p + 24].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(data[p + 28..p + 30].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(data[p + 30..p + 32].try_into().unwrap()) as usize;
        let comment_len = u16::from_le_bytes(data[p + 32..p + 34].try_into().unwrap()) as usize;
        let local_off = u32::from_le_bytes(data[p + 42..p + 46].try_into().unwrap()) as usize;
        let name = std::str::from_utf8(&data[p + 46..p + 46 + name_len])
            .map_err(|_| err("isim utf8 değil"))?
            .to_string();

        if !name.ends_with('/') {
            let content = read_local_entry(data, local_off, method, comp_size)?;
            out.insert(name, content);
        }
        p += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

fn read_local_entry(
    data: &[u8],
    off: usize,
    method: u16,
    comp_size: usize,
) -> Result<Vec<u8>, ZipError> {
    if data.get(off..off + 4) != Some(b"PK\x03\x04") {
        return Err(err("yerel başlık bozuk"));
    }
    let name_len = u16::from_le_bytes(data[off + 26..off + 28].try_into().unwrap()) as usize;
    let extra_len = u16::from_le_bytes(data[off + 28..off + 30].try_into().unwrap()) as usize;
    let start = off + 30 + name_len + extra_len;
    let raw = data
        .get(start..start + comp_size)
        .ok_or_else(|| err("veri aralığı taşma"))?;
    match method {
        0 => Ok(raw.to_vec()),
        8 => inflate(raw).map_err(|e| err(&format!("inflate: {e}"))),
        m => Err(err(&format!("desteklenmeyen sıkıştırma {m}"))),
    }
}

fn find_eocd(data: &[u8]) -> Option<usize> {
    if data.len() < 22 {
        return None;
    }
    let start = data.len().saturating_sub(65_557);
    (start..=data.len() - 22)
        .rev()
        .find(|&i| data[i..i + 4] == *b"PK\x05\x06")
}

/// Test/araç: tek entry'li STORED zip üretir (fabric.mod.json fixture'ları için).
pub fn build_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, content) in entries {
        let name_b = name.as_bytes();
        let offset = out.len();
        // Yerel başlık
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes()); // version
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: stored
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0u16.to_le_bytes()); // date
        out.extend_from_slice(&crc32(content).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(name_b);
        out.extend_from_slice(content);
        // Merkez dizin kaydı
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc32(content).to_le_bytes());
        central.extend_from_slice(&(content.len() as u32).to_le_bytes());
        central.extend_from_slice(&(content.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal
        central.extend_from_slice(&0u32.to_le_bytes()); // external
        central.extend_from_slice(&(offset as u32).to_le_bytes());
        central.extend_from_slice(name_b);
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    let cd_size = out.len() as u32 - cd_offset;
    // EOCD
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    // Basit CRC-32 (ZIP uyumlu) — test fixture'ları için.
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftya_protocol::zlib_compress;

    #[test]
    fn stored_zip_roundtrip() {
        let json = br#"{"id":"test"}"#;
        let zip = build_stored_zip(&[("fabric.mod.json", json.as_slice())]);
        let files = read_zip(&zip).unwrap();
        assert_eq!(files["fabric.mod.json"], json);
    }

    #[test]
    fn multiple_entries_and_dir() {
        let zip = build_stored_zip(&[
            ("fabric.mod.json", br#"{"a":1}"#),
            ("assets/x.txt", b"merhaba"),
            ("data/y.json", b"[]"),
        ]);
        let files = read_zip(&zip).unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(files["assets/x.txt"], b"merhaba");
    }

    #[test]
    fn deflated_entry_reads_back() {
        // zlib_compress ham değil zlib sarar; ZIP için ham deflate gerekir:
        // zlib başlık(2) + adler(4) kırpılır.
        let payload = b"deflate ile sikistirilmis uzun bir icerik ".repeat(20);
        let z = zlib_compress(&payload);
        assert!(z.len() > 4);
        let raw = &z[2..z.len() - 4];

        // Ham veriyi stored zip içine yerine, deflate entry'si olarak yaz:
        let mut zip = Vec::new();
        let name = b"a.txt";
        zip.extend_from_slice(b"PK\x03\x04");
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&8u16.to_le_bytes()); // deflate
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&crc32(&payload).to_le_bytes());
        zip.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(name);
        zip.extend_from_slice(raw);
        let cd_offset = zip.len() as u32;
        zip.extend_from_slice(b"PK\x01\x02");
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&8u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&crc32(&payload).to_le_bytes());
        zip.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes()); // offset 0 (tek entry)
        zip.extend_from_slice(name);
        let cd_size = zip.len() as u32 - cd_offset;
        zip.extend_from_slice(b"PK\x05\x06");
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());

        let files = read_zip(&zip).unwrap();
        assert_eq!(files["a.txt"], payload.as_slice());
    }

    #[test]
    fn rejects_non_zip() {
        assert!(read_zip(b"hello").is_err());
        assert!(read_zip(b"").is_err());
    }
}
