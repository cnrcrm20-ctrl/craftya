//! `assets/` klasörünü tarayan varlık (asset) dizini.
//!
//! Bu crate doku ÜRETMEZ ve piksel DECODE ETMEZ. Görevi:
//! - `assets/` kökünü özyinelemeli tarar, dosyaları key'e çevirir
//!   (`textures/block/stone.png` gibi, `/` ayraçlı)
//! - PNG dosyalarının başlığını okur (boyut, bit derinliği, renk tipi)
//! - İstenen dosyanın baytlarını okumak için tek çağrı sunar
//!
//! Gerçek piksel çözümleme `png` modülünde (kendi inflate'imizle).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub mod png;
pub mod sounds;

pub use png::{decode_png, resample_nearest, PngError, PngImage};
pub use sounds::SoundIndex;

/// PNG imzası (8 bayt).
pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];

/// PNG başlığından okunan bilgi (IHDR).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PngInfo {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: u8,
}

/// Baytların geçerli bir PNG başlığına sahip olup olmadığını okur.
/// CRC doğrulaması YAPMAZ — sadece imza + ilk chunk'ın IHDR olduğunu kontrol eder.
pub fn read_png_info(bytes: &[u8]) -> Option<PngInfo> {
    if bytes.len() < 29 {
        return None;
    }
    let sig: [u8; 8] = bytes.get(..8)?.try_into().ok()?;
    if sig != PNG_SIGNATURE {
        return None;
    }
    let chunk_len: [u8; 4] = bytes.get(8..12)?.try_into().ok()?;
    if chunk_len != 13u32.to_be_bytes() {
        return None; // IHDR verisi her zaman 13 bayt
    }
    let chunk_type: [u8; 4] = bytes.get(12..16)?.try_into().ok()?;
    if chunk_type != *b"IHDR" {
        return None;
    }
    Some(PngInfo {
        width: u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?),
        height: u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?),
        bit_depth: *bytes.get(24)?,
        color_type: *bytes.get(25)?,
    })
}

/// Dizin içindeki bir dosya.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetEntry {
    /// Köke göre göreli yol, `/` ayraçlı. Örn: `textures/block/stone.png`
    pub key: String,
    /// Diskteki tam yol.
    pub path: PathBuf,
    /// Dosya boyutu (bayt).
    pub len: u64,
    /// `.png` ise başlıktan okunan bilgi; okunamazsa None.
    pub png: Option<PngInfo>,
}

/// `assets/` kökündeki tüm dosyaların indeksi.
#[derive(Clone, Debug)]
pub struct AssetIndex {
    root: PathBuf,
    entries: BTreeMap<String, AssetEntry>,
}

impl AssetIndex {
    /// Kök klasörü tarar. Kök yoksa hata vermez — boş dizin döner
    /// (doku klasörü henüz hazırlanmamış olabilir).
    pub fn load(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        let mut index = Self {
            root: root.clone(),
            entries: BTreeMap::new(),
        };
        index.reload()?;
        Ok(index)
    }

    /// Diskteki değişiklikleri yeniden tarar.
    pub fn reload(&mut self) -> io::Result<()> {
        self.entries.clear();
        if !self.root.is_dir() {
            return Ok(());
        }
        let root = self.root.clone();
        scan_dir(&root, &root, &mut self.entries)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn get(&self, key: &str) -> Option<&AssetEntry> {
        self.entries.get(key)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Tüm anahtarlar (alfabetik, BTreeMap sırası).
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(|s| s.as_str())
    }

    /// Sadece geçerli PNG başlığına sahip dosyalar.
    pub fn textures(&self) -> impl Iterator<Item = &AssetEntry> {
        self.entries.values().filter(|e| e.png.is_some())
    }

    /// Bir dosyanın baytlarını diskten okur.
    pub fn read_bytes(&self, key: &str) -> io::Result<Vec<u8>> {
        let entry = self.get(key).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, format!("asset bulunamadı: {key}"))
        })?;
        fs::read(&entry.path)
    }
}

fn scan_dir(base: &Path, dir: &Path, out: &mut BTreeMap<String, AssetEntry>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            scan_dir(base, &path, out)?;
        } else if file_type.is_file() {
            let rel = path.strip_prefix(base).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidInput, e.to_string())
            })?;
            let key = rel.to_string_lossy().replace('\\', "/");
            let meta = fs::metadata(&path)?;
            let png = if key.to_ascii_lowercase().ends_with(".png") {
                fs::read(&path).ok().and_then(|b| read_png_info(&b))
            } else {
                None
            };
            out.insert(
                key.clone(),
                AssetEntry {
                    key,
                    path,
                    len: meta.len(),
                    png,
                },
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("craftya-assets-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    /// Geçerli (başlık olarak) PNG baytları üretir — CRC dummy.
    fn fake_png(width: u32, height: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&PNG_SIGNATURE);
        b.extend_from_slice(&13u32.to_be_bytes()); // IHDR uzunluğu
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&height.to_be_bytes());
        b.push(8); // bit depth
        b.push(6); // color type: RGBA
        b.push(0); // compression
        b.push(0); // filter
        b.push(0); // interlace
        b.extend_from_slice(&[0, 0, 0, 0]); // CRC (dummy)
        b
    }

    #[test]
    fn png_info_reads_header() {
        let info = read_png_info(&fake_png(16, 32)).unwrap();
        assert_eq!(info.width, 16);
        assert_eq!(info.height, 32);
        assert_eq!(info.bit_depth, 8);
        assert_eq!(info.color_type, 6);
    }

    #[test]
    fn png_info_rejects_garbage() {
        assert!(read_png_info(b"bu png degil, uzun bir metin dosyasi olsun").is_none());
        assert!(read_png_info(&[]).is_none());
        // İmza doğru ama ilk chunk IHDR değil
        let mut b = PNG_SIGNATURE.to_vec();
        b.extend_from_slice(&13u32.to_be_bytes());
        b.extend_from_slice(b"IDAT");
        b.extend_from_slice(&[0u8; 20]);
        assert!(read_png_info(&b).is_none());
    }

    #[test]
    fn loads_nested_files_with_forward_slash_keys() {
        let root = temp_dir("nested");
        fs::create_dir_all(root.join("textures/block")).unwrap();
        fs::create_dir_all(root.join("sounds")).unwrap();
        fs::write(root.join("textures/block/stone.png"), fake_png(16, 16)).unwrap();
        fs::write(root.join("sounds/hit.txt"), b"ding").unwrap();

        let idx = AssetIndex::load(&root).unwrap();
        assert_eq!(idx.len(), 2);

        let stone = idx.get("textures/block/stone.png").expect("stone kayıtlı");
        assert_eq!(stone.png.unwrap().width, 16);
        assert_eq!(stone.len, 33); // fake_png uzunluğu: 8+4+4+13+4

        let hit = idx.get("sounds/hit.txt").expect("hit kayıtlı");
        assert!(hit.png.is_none());
        assert_eq!(hit.len, 4);
    }

    #[test]
    fn missing_root_gives_empty_index() {
        let idx = AssetIndex::load("/tmp/craftya-assets-yok-9999").unwrap();
        assert!(idx.is_empty());
        assert!(idx.get("x.png").is_none());
    }

    #[test]
    fn invalid_png_in_folder_has_no_png_info() {
        let root = temp_dir("invalidpng");
        fs::write(root.join("kotu.png"), b"gercek png degil").unwrap();
        let idx = AssetIndex::load(&root).unwrap();
        let e = idx.get("kotu.png").unwrap();
        assert!(e.png.is_none(), "geçersiz PNG başlığı None olmalı");
        assert_eq!(idx.textures().count(), 0);
    }

    #[test]
    fn textures_iterator_filters_pngs() {
        let root = temp_dir("textures");
        fs::write(root.join("a.png"), fake_png(8, 8)).unwrap();
        fs::write(root.join("b.png"), fake_png(8, 8)).unwrap();
        fs::write(root.join("c.txt"), b"x").unwrap();
        let idx = AssetIndex::load(&root).unwrap();
        assert_eq!(idx.textures().count(), 2);
    }

    #[test]
    fn read_bytes_roundtrip() {
        let root = temp_dir("readbytes");
        fs::write(root.join("veri.txt"), b"selam craftya").unwrap();
        let idx = AssetIndex::load(&root).unwrap();
        assert_eq!(idx.read_bytes("veri.txt").unwrap(), b"selam craftya");
        assert!(idx.read_bytes("yok.txt").is_err());
    }

    #[test]
    fn reload_picks_up_new_files() {
        let root = temp_dir("reload");
        let mut idx = AssetIndex::load(&root).unwrap();
        assert!(idx.is_empty());
        fs::write(root.join("yeni.png"), fake_png(4, 4)).unwrap();
        idx.reload().unwrap();
        assert_eq!(idx.len(), 1);
        assert!(idx.contains("yeni.png"));
    }

    #[test]
    fn keys_are_sorted() {
        let root = temp_dir("keys");
        fs::write(root.join("z.txt"), b"1").unwrap();
        fs::write(root.join("a.txt"), b"2").unwrap();
        let idx = AssetIndex::load(&root).unwrap();
        let keys: Vec<&str> = idx.keys().collect();
        assert_eq!(keys, vec!["a.txt", "z.txt"]);
    }
}
