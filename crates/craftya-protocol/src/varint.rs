//! VarInt / VarLong ve string kodlama — Minecraft protokolünün temel tipleri.
//!
//! Herkese açık protokol dokümanındaki tanıma göre sıfırdan yazıldı:
//! 7 bit veri + en yüksek bit "devam" bayrağı; big-endian byte sırası.

use std::io::{self, Read, Write};

pub fn write_varint(out: &mut Vec<u8>, value: i32) {
    let mut v = value as u32;
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

pub fn write_varint_to(w: &mut impl Write, value: i32) -> io::Result<()> {
    let mut buf = Vec::with_capacity(5);
    write_varint(&mut buf, value);
    w.write_all(&buf)
}

pub fn read_varint(r: &mut impl Read) -> io::Result<i32> {
    let mut result = 0u32;
    let mut shift = 0;
    loop {
        let mut byte = [0u8; 1];
        r.read_exact(&mut byte)?;
        let b = byte[0];
        result |= ((b & 0x7F) as u32) << shift;
        if b & 0x80 == 0 {
            return Ok(result as i32);
        }
        shift += 7;
        if shift >= 35 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "VarInt 5 baytı aşıyor",
            ));
        }
    }
}

/// VarInt uzunluğu (gönderim için).
pub fn varint_len(value: i32) -> usize {
    let mut v = value as u32;
    let mut len = 1;
    while v & !0x7F != 0 {
        v >>= 7;
        len += 1;
    }
    len
}

/// Protokol string'i: VarInt uzunluk + UTF-8 baytlar.
pub fn write_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    write_varint(out, bytes.len() as i32);
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn varint_known_encodings() {
        let cases: &[(i32, &[u8])] = &[
            (0, &[0x00]),
            (1, &[0x01]),
            (127, &[0x7F]),
            (128, &[0x80, 0x01]),
            (255, &[0xFF, 0x01]),
            (300, &[0xAC, 0x02]),
            (767, &[0xFF, 0x05]),
            (-1, &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
        ];
        for &(value, expected) in cases {
            let mut buf = Vec::new();
            write_varint(&mut buf, value);
            assert_eq!(buf, expected, "varint({value})");
        }
    }

    #[test]
    fn varint_roundtrip() {
        let values = [
            0,
            1,
            -1,
            127,
            128,
            255,
            300,
            i32::MAX,
            i32::MIN,
            767,
            -2147483647,
        ];
        for &v in &values {
            let mut buf = Vec::new();
            write_varint(&mut buf, v);
            let mut cur = Cursor::new(buf);
            assert_eq!(read_varint(&mut cur).unwrap(), v, "roundtrip {v}");
        }
    }

    #[test]
    fn varint_byte_lengths() {
        assert_eq!(varint_len(0), 1);
        assert_eq!(varint_len(127), 1);
        assert_eq!(varint_len(128), 2);
        assert_eq!(varint_len(-1), 5);
        let mut buf = Vec::new();
        write_varint(&mut buf, -1);
        assert_eq!(buf.len(), varint_len(-1));
    }

    #[test]
    fn varint_too_long_errors() {
        let mut bad = vec![0x80u8, 0x80, 0x80, 0x80, 0x80, 0x01];
        let mut cur = Cursor::new(bad.drain(..).collect::<Vec<u8>>());
        assert!(read_varint(&mut cur).is_err());
    }

    #[test]
    fn string_roundtrip() {
        let mut buf = Vec::new();
        write_string(&mut buf, "localhost");
        assert_eq!(buf[0], 9); // uzunluk VarInt
        assert_eq!(&buf[1..], b"localhost");
    }

    #[test]
    fn varint_to_writer_matches() {
        let mut via_vec = Vec::new();
        write_varint(&mut via_vec, 300);
        let mut via_writer = Vec::new();
        write_varint_to(&mut via_writer, 300).unwrap();
        assert_eq!(via_vec, via_writer);
    }
}
