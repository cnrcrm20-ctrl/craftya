//! Paket çerçeveleme (uzunluk önekli) ve paket gövdesi okuyucu.

use std::io::{self, Read, Write};

use crate::varint::read_varint;
use crate::varint::write_varint;

/// Tek çerçeve için üst sınır (8 MiB) — sunucudan gelen şişkin paketleri reddet.
pub const MAX_FRAME: usize = 8 * 1024 * 1024;

fn eof() -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, "paket beklenenden kısa")
}

/// VarInt uzunluk + tam payload okur.
pub fn read_frame(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let len = read_varint(r)?;
    if len < 0 || len as usize > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "geçersiz çerçeve uzunluğu",
        ));
    }
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

/// VarInt uzunluk + payload yazar ve flush eder.
pub fn write_frame(w: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let mut header = Vec::with_capacity(5);
    write_varint(&mut header, payload.len() as i32);
    w.write_all(&header)?;
    w.write_all(payload)?;
    w.flush()
}

/// Paket gövdesi üzerinde ilerleyen okuyucu.
pub struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    /// Okuyucunun kaldığı yerden kalan baytlar.
    pub fn rest(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    pub fn varint(&mut self) -> io::Result<i32> {
        let mut result = 0u32;
        let mut shift = 0;
        loop {
            let b = *self.data.get(self.pos).ok_or_else(eof)?;
            self.pos += 1;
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

    pub fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.pos + n > self.data.len() {
            return Err(eof());
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> io::Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn i32(&mut self) -> io::Result<i32> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// `n` bayt atla.
    pub fn skip(&mut self, n: usize) -> io::Result<()> {
        self.take(n)?;
        Ok(())
    }

    pub fn i64(&mut self) -> io::Result<i64> {
        let b = self.take(8)?;
        Ok(i64::from_be_bytes(b.try_into().unwrap()))
    }

    pub fn string(&mut self) -> io::Result<String> {
        let len = self.varint()?;
        if len < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "negatif string"));
        }
        let bytes = self.take(len as usize)?;
        String::from_utf8(bytes.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "geçersiz UTF-8"))
    }

    pub fn i8(&mut self) -> io::Result<i8> {
        Ok(self.u8()? as i8)
    }

    pub fn i16(&mut self) -> io::Result<i16> {
        let b = self.take(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    pub fn f32(&mut self) -> io::Result<f32> {
        let b = self.take(4)?;
        Ok(f32::from_be_bytes(b.try_into().unwrap()))
    }

    pub fn f64(&mut self) -> io::Result<f64> {
        let b = self.take(8)?;
        Ok(f64::from_be_bytes(b.try_into().unwrap()))
    }

    pub fn bool(&mut self) -> io::Result<bool> {
        Ok(self.u8()? != 0)
    }

    /// 1.14+ BlockPos: 64-bit paketli koordinat → (x, y, z).
    /// Düzen: x (26 bit, üstte) | z (26 bit, orta) | y (12 bit, altta).
    pub fn position(&mut self) -> io::Result<(i32, i32, i32)> {
        let v = self.i64()?;
        let x = (v >> 38) as i32;
        let y = ((v << 52) >> 52) as i32;
        let z = ((v << 26) >> 38) as i32;
        Ok((x, y, z))
    }
}

/// Paket gövdesi yazıcı — serverbound paketleri kurmak için.
#[derive(Default)]
pub struct ByteWriter {
    data: Vec<u8>,
}

impl ByteWriter {
    pub fn new() -> Self {
        Self { data: Vec::new() }
    }

    pub fn u8(&mut self, v: u8) {
        self.data.push(v);
    }

    pub fn i8(&mut self, v: i8) {
        self.data.push(v as u8);
    }

    pub fn u16(&mut self, v: u16) {
        self.data.extend_from_slice(&v.to_be_bytes());
    }

    pub fn i16(&mut self, v: i16) {
        self.data.extend_from_slice(&v.to_be_bytes());
    }

    pub fn i32(&mut self, v: i32) {
        self.data.extend_from_slice(&v.to_be_bytes());
    }

    pub fn i64(&mut self, v: i64) {
        self.data.extend_from_slice(&v.to_be_bytes());
    }

    pub fn f32(&mut self, v: f32) {
        self.data.extend_from_slice(&v.to_be_bytes());
    }

    pub fn f64(&mut self, v: f64) {
        self.data.extend_from_slice(&v.to_be_bytes());
    }

    pub fn bool(&mut self, v: bool) {
        self.data.push(v as u8);
    }

    pub fn varint(&mut self, v: i32) {
        write_varint(&mut self.data, v);
    }

    pub fn string(&mut self, s: &str) {
        crate::varint::write_string(&mut self.data, s);
    }

    pub fn bytes(&mut self, b: &[u8]) {
        self.data.extend_from_slice(b);
    }

    pub fn uuid(&mut self, u: &[u8; 16]) {
        self.data.extend_from_slice(u);
    }

    /// BlockPos paketleme — `ByteReader::position` ile ters işlem.
    pub fn position(&mut self, x: i32, y: i32, z: i32) {
        let v = ((x as i64 & 0x3FFFFFF) << 38)
            | ((z as i64 & 0x3FFFFFF) << 12)
            | (y as i64 & 0xFFF);
        self.i64(v);
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.data
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.data
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn frame_roundtrip() {
        let payload = b"merhaba paket";
        let mut buf = Vec::new();
        write_frame(&mut buf, payload).unwrap();
        let mut cur = Cursor::new(buf);
        let back = read_frame(&mut cur).unwrap();
        assert_eq!(back, payload);
    }

    #[test]
    fn empty_frame_roundtrip() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"").unwrap();
        let mut cur = Cursor::new(buf);
        assert_eq!(read_frame(&mut cur).unwrap(), b"");
    }

    #[test]
    fn oversized_frame_rejected() {
        // VarInt ile MAX_FRAME+1 uzunluk bildir → reddedilmeli
        let mut buf = Vec::new();
        write_varint(&mut buf, (MAX_FRAME + 1) as i32);
        let mut cur = Cursor::new(buf);
        assert!(read_frame(&mut cur).is_err());
    }

    #[test]
    fn truncated_frame_errors() {
        // uzunluk 10 diyoruz ama 3 bayt var
        let mut buf = Vec::new();
        write_varint(&mut buf, 10);
        buf.extend_from_slice(b"abc");
        let mut cur = Cursor::new(buf);
        assert!(read_frame(&mut cur).is_err());
    }

    #[test]
    fn bytereader_reads_all_types() {
        let mut body = Vec::new();
        write_varint(&mut body, 767);
        crate::varint::write_string(&mut body, "Steve");
        body.extend_from_slice(&25565u16.to_be_bytes());
        body.extend_from_slice(&(-42i64).to_be_bytes());

        let mut r = ByteReader::new(&body);
        assert_eq!(r.varint().unwrap(), 767);
        assert_eq!(r.string().unwrap(), "Steve");
        assert_eq!(r.u16().unwrap(), 25565);
        assert_eq!(r.i64().unwrap(), -42);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn bytereader_short_packet_errors() {
        let mut r = ByteReader::new(&[0x05]);
        assert!(r.string().is_err()); // uzunluk 5 ama bayt yok
    }

    #[test]
    fn bytereader_rest_returns_tail() {
        let mut r = ByteReader::new(&[0x01, 0xAA, 0xBB]);
        assert_eq!(r.varint().unwrap(), 1);
        assert_eq!(r.rest(), &[0xAA, 0xBB]);
    }
}
