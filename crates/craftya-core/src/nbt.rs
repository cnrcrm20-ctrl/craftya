//! NBT (Named Binary Tag) kodlayıcı/çözücü.
//!
//! Java big-endian bayt sırası, herkese açık NBT/protokol bilgisine göre
//! sıfırdan yazıldı (clean-room). Minecraft'ta chunk/anvil ve bir çok
//! paket bu biçimde veri taşır.
//!
//! Not: Java "modified UTF-8" ile standart UTF-8 arasında uç durumlarda
//! (U+0000, supplementary karakterler) fark var. İlk sürüm standart UTF-8
//! kabul eder; protokol testlerinde sorun çıkarsa M3'te genişletilir.

use std::collections::BTreeMap;
use std::fmt;

/// NBT etiket türü kimliği.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum TagType {
    End = 0,
    Byte = 1,
    Short = 2,
    Int = 3,
    Long = 4,
    Float = 5,
    Double = 6,
    ByteArray = 7,
    String = 8,
    List = 9,
    Compound = 10,
    IntArray = 11,
    LongArray = 12,
}

impl TagType {
    pub fn from_u8(v: u8) -> Result<Self, NbtError> {
        Ok(match v {
            0 => TagType::End,
            1 => TagType::Byte,
            2 => TagType::Short,
            3 => TagType::Int,
            4 => TagType::Long,
            5 => TagType::Float,
            6 => TagType::Double,
            7 => TagType::ByteArray,
            8 => TagType::String,
            9 => TagType::List,
            10 => TagType::Compound,
            11 => TagType::IntArray,
            12 => TagType::LongArray,
            other => return Err(NbtError::BadTag(other)),
        })
    }
}

/// NBT değeri. Listeler türünü saklar (boş listeler için de gerekli).
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(TagType, Vec<Value>),
    Compound(BTreeMap<String, Value>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Value {
    pub fn tag_type(&self) -> TagType {
        match self {
            Value::Byte(_) => TagType::Byte,
            Value::Short(_) => TagType::Short,
            Value::Int(_) => TagType::Int,
            Value::Long(_) => TagType::Long,
            Value::Float(_) => TagType::Float,
            Value::Double(_) => TagType::Double,
            Value::ByteArray(_) => TagType::ByteArray,
            Value::String(_) => TagType::String,
            Value::List(_, _) => TagType::List,
            Value::Compound(_) => TagType::Compound,
            Value::IntArray(_) => TagType::IntArray,
            Value::LongArray(_) => TagType::LongArray,
        }
    }

    pub fn as_compound(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Compound(m) => Some(m),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_compound()?.get(key)
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Value::Int(v) => Some(*v),
            Value::Short(v) => Some(*v as i32),
            Value::Byte(v) => Some(*v as i32),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Long(v) => Some(*v),
            Value::Int(v) => Some(*v as i64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(_, items) => Some(items),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NbtError {
    UnexpectedEof(usize),
    BadTag(u8),
    BadLength(i32),
    BadUtf8,
    NotCompound(u8),
}

impl fmt::Display for NbtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NbtError::UnexpectedEof(pos) => write!(f, "beklenmeyen dosya sonu @ {pos}"),
            NbtError::BadTag(t) => write!(f, "bilinmeyen etiket türü {t}"),
            NbtError::BadLength(n) => write!(f, "geçersiz uzunluk {n}"),
            NbtError::BadUtf8 => write!(f, "geçersiz UTF-8 string"),
            NbtError::NotCompound(t) => write!(f, "kök etiket compound değil (t={t})"),
        }
    }
}

impl std::error::Error for NbtError {}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn need(&self, n: usize) -> Result<(), NbtError> {
        if self.pos + n > self.buf.len() {
            Err(NbtError::UnexpectedEof(self.pos))
        } else {
            Ok(())
        }
    }

    fn u8(&mut self) -> Result<u8, NbtError> {
        self.need(1)?;
        let v = self.buf[self.pos];
        self.pos += 1;
        Ok(v)
    }

    fn i8(&mut self) -> Result<i8, NbtError> {
        Ok(self.u8()? as i8)
    }

    fn u16(&mut self) -> Result<u16, NbtError> {
        self.need(2)?;
        let v = u16::from_be_bytes([self.buf[self.pos], self.buf[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    fn i16(&mut self) -> Result<i16, NbtError> {
        Ok(self.u16()? as i16)
    }

    fn i32(&mut self) -> Result<i32, NbtError> {
        self.need(4)?;
        let v = i32::from_be_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }

    fn i64(&mut self) -> Result<i64, NbtError> {
        self.need(8)?;
        let v = i64::from_be_bytes(self.buf[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        Ok(v)
    }

    fn f32(&mut self) -> Result<f32, NbtError> {
        Ok(f32::from_bits(self.i32()? as u32))
    }

    fn f64(&mut self) -> Result<f64, NbtError> {
        Ok(f64::from_bits(self.i64()? as u64))
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], NbtError> {
        self.need(n)?;
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn i32_len(&mut self) -> Result<usize, NbtError> {
        let n = self.i32()?;
        if n < 0 {
            return Err(NbtError::BadLength(n));
        }
        Ok(n as usize)
    }

    fn string(&mut self) -> Result<String, NbtError> {
        let len = self.u16()? as usize;
        let raw = self.bytes(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| NbtError::BadUtf8)
    }
}

fn read_value(ty: TagType, cur: &mut Cursor) -> Result<Value, NbtError> {
    Ok(match ty {
        TagType::End => return Err(NbtError::BadTag(0)),
        TagType::Byte => Value::Byte(cur.i8()?),
        TagType::Short => Value::Short(cur.i16()?),
        TagType::Int => Value::Int(cur.i32()?),
        TagType::Long => Value::Long(cur.i64()?),
        TagType::Float => Value::Float(cur.f32()?),
        TagType::Double => Value::Double(cur.f64()?),
        TagType::ByteArray => {
            let n = cur.i32_len()?;
            let raw = cur.bytes(n)?;
            Value::ByteArray(raw.iter().map(|&b| b as i8).collect())
        }
        TagType::String => Value::String(cur.string()?),
        TagType::List => {
            let elem = TagType::from_u8(cur.u8()?)?;
            let n = cur.i32_len()?;
            if n == 0 {
                // Boş liste: element türü herhangi olabilir (End dahil).
                Value::List(elem, Vec::new())
            } else {
                if elem == TagType::End {
                    return Err(NbtError::BadTag(0));
                }
                let mut items = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    items.push(read_value(elem, cur)?);
                }
                Value::List(elem, items)
            }
        }
        TagType::Compound => {
            let mut map = BTreeMap::new();
            loop {
                let id = cur.u8()?;
                if id == 0 {
                    break; // End
                }
                let t = TagType::from_u8(id)?;
                let name = cur.string()?;
                map.insert(name, read_value(t, cur)?);
            }
            Value::Compound(map)
        }
        TagType::IntArray => {
            let n = cur.i32_len()?;
            let mut out = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                out.push(cur.i32()?);
            }
            Value::IntArray(out)
        }
        TagType::LongArray => {
            let n = cur.i32_len()?;
            let mut out = Vec::with_capacity(n.min(4096));
            for _ in 0..n {
                out.push(cur.i64()?);
            }
            Value::LongArray(out)
        }
    })
}

/// Kök compound'u adıyla çözer + tüketilen bayt sayısı.
pub fn parse_full(data: &[u8]) -> Result<(String, Value, usize), NbtError> {
    parse_inner(data, true)
}

/// Tam NBT belgesini çözer: kök etiket adı + compound değer.
pub fn parse(data: &[u8]) -> Result<(String, Value), NbtError> {
    let (name, value, _) = parse_full(data)?;
    Ok((name, value))
}

/// Ağ (network) NBT: 1.20.2+ köksüzsüz kök — ad yok, doğrudan payload.
/// Tespit: adlı kökte ad uzunluğu 00 00 olur; köksüzsüzde ilk alan etiketi gelir
/// (etiket id 0 olamaz → ayrıştırma güvenilir).
/// Tüketilen bayt sayısını döndürür (paket akışında ilerlemek için).
pub fn parse_network(data: &[u8]) -> Result<(Value, usize), NbtError> {
    if data.first().copied() != Some(TagType::Compound as u8) {
        return Err(NbtError::NotCompound(data.first().copied().unwrap_or(0)));
    }
    if data.len() >= 3 && data[1] == 0 && data[2] == 0 {
        let (_, value, consumed) = parse_inner(data, true)?;
        Ok((value, consumed))
    } else {
        let (_, value, consumed) = parse_inner(data, false)?;
        Ok((value, consumed))
    }
}

fn parse_inner(data: &[u8], named: bool) -> Result<(String, Value, usize), NbtError> {
    let mut cur = Cursor::new(data);
    let id = cur.u8()?;
    if id != TagType::Compound as u8 {
        return Err(NbtError::NotCompound(id));
    }
    let name = if named {
        cur.string()?
    } else {
        String::new()
    };
    let value = read_value(TagType::Compound, &mut cur)?;
    Ok((name, value, cur.pos))
}

/// Kök compound'u yazar: `tag(10) + ad + payload`.
pub fn write(root_name: &str, root: &Value) -> Vec<u8> {
    assert_eq!(
        root.tag_type(),
        TagType::Compound,
        "kök NBT compound olmalı"
    );
    let mut out = Vec::with_capacity(64);
    out.push(TagType::Compound as u8);
    write_string(&mut out, root_name);
    write_payload(TagType::Compound, root, &mut out);
    out
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    assert!(bytes.len() <= u16::MAX as usize, "NBT string çok uzun");
    out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn write_i32_len(out: &mut Vec<u8>, n: usize) {
    assert!(n <= i32::MAX as usize, "NBT dizi çok uzun");
    out.extend_from_slice(&(n as i32).to_be_bytes());
}

fn write_payload(ty: TagType, value: &Value, out: &mut Vec<u8>) {
    debug_assert_eq!(ty, value.tag_type(), "etiket türü ile değer uyumsuz");
    match value {
        Value::Byte(v) => out.push(*v as u8),
        Value::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Value::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Value::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Value::Float(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Value::Double(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Value::ByteArray(a) => {
            write_i32_len(out, a.len());
            out.extend(a.iter().map(|&b| b as u8));
        }
        Value::String(s) => write_string(out, s),
        Value::List(elem, items) => {
            out.push(*elem as u8);
            write_i32_len(out, items.len());
            for it in items {
                write_payload(*elem, it, out);
            }
        }
        Value::Compound(map) => {
            for (k, v) in map {
                out.push(v.tag_type() as u8);
                write_string(out, k);
                write_payload(v.tag_type(), v, out);
            }
            out.push(0); // End
        }
        Value::IntArray(a) => {
            write_i32_len(out, a.len());
            for v in a {
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
        Value::LongArray(a) => {
            write_i32_len(out, a.len());
            for v in a {
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compound(entries: Vec<(&str, Value)>) -> Value {
        Value::Compound(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }

    #[test]
    fn parses_hand_built_int() {
        // {"" : {"a": 42}} — elle hazırlanmış baytlar
        let bytes = [
            0x0A, // compound
            0x00, 0x00, // kök ad: ""
            0x03, // Int etiketi
            0x00, 0x01, b'a', // alan adı
            0x00, 0x00, 0x00, 0x2A, // 42 big-endian
            0x00, // End
        ];
        let (name, root) = parse(&bytes).unwrap();
        assert_eq!(name, "");
        assert_eq!(root.get("a"), Some(&Value::Int(42)));
    }

    #[test]
    fn int_is_big_endian() {
        let bytes = [
            0x0A, 0x00, 0x00, // compound + ad
            0x03, 0x00, 0x01, b'x', // int "x"
            0x01, 0x02, 0x03, 0x04, // 0x01020304
            0x00,
        ];
        let (_, root) = parse(&bytes).unwrap();
        assert_eq!(root.get("x"), Some(&Value::Int(0x0102_0304)));
    }

    #[test]
    fn roundtrip_all_types() {
        let root = compound(vec![
            ("byte", Value::Byte(-5)),
            ("short", Value::Short(-300)),
            ("int", Value::Int(70_000)),
            ("long", Value::Long(i64::MIN)),
            ("float", Value::Float(3.5)),
            ("double", Value::Double(-2.25)),
            ("bytes", Value::ByteArray(vec![1, -2, 3])),
            ("str", Value::String("merhaba dünya".into())),
            (
                "list",
                Value::List(TagType::Int, vec![Value::Int(1), Value::Int(2)]),
            ),
            (
                "empty_list",
                Value::List(TagType::End, Vec::new()),
            ),
            (
                "nested",
                compound(vec![("inner", Value::Long(99)), ("s", Value::String("v".into()))]),
            ),
            ("ints", Value::IntArray(vec![1, -1, i32::MAX])),
            ("longs", Value::LongArray(vec![i64::MIN, 0, i64::MAX])),
        ]);

        let bytes = write("root", &root);
        let (name, parsed) = parse(&bytes).unwrap();
        assert_eq!(name, "root");
        assert_eq!(parsed, root);
    }

    #[test]
    fn truncated_data_errors() {
        let bytes = [
            0x0A, 0x00, 0x00, 0x03, 0x00, 0x01, b'a', 0x00, 0x00, // yarım int
        ];
        assert!(matches!(parse(&bytes), Err(NbtError::UnexpectedEof(_))));
    }

    #[test]
    fn non_compound_root_errors() {
        assert!(matches!(parse(&[0x03, 0x00, 0x00]), Err(NbtError::NotCompound(3))));
    }

    #[test]
    fn negative_length_errors() {
        // compound, ad "", list etiketi, ad "l", elem int, count = -1
        let bytes = [
            0x0A, 0x00, 0x00, 0x09, 0x00, 0x01, b'l', 0x03, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
        ];
        assert!(matches!(parse(&bytes), Err(NbtError::BadLength(-1))));
    }

    #[test]
    fn list_of_compounds_roundtrip() {
        let inner = || {
            compound(vec![("id", Value::String("minecraft:stone".into()))])
        };
        let root = compound(vec![(
            "items",
            Value::List(TagType::Compound, vec![inner(), inner()]),
        )]);
        let bytes = write("", &root);
        let (_, parsed) = parse(&bytes).unwrap();
        assert_eq!(parsed, root);
        let list = parsed.get("items").unwrap().as_list().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].get("id").unwrap().as_str(), Some("minecraft:stone"));
    }

    #[test]
    fn helper_accessors() {
        let root = compound(vec![
            ("hp", Value::Byte(20)),
            ("name", Value::String("Steve".into())),
            ("x", Value::Long(123)),
        ]);
        assert_eq!(root.get("hp").unwrap().as_i32(), Some(20));
        assert_eq!(root.get("name").unwrap().as_str(), Some("Steve"));
        assert_eq!(root.get("x").unwrap().as_i64(), Some(123));
        assert!(root.get("yok").is_none());
    }
}
