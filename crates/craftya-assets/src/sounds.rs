//! Ses dizini indeksi — `assets/sounds/**` (vanilla kaynak paketi düzeni).
//!
//! Kaynak: ücretsiz vanilla-aktif ses aynası (rhgrive3/minecraft-assets-121-mp3,
//! mp3). Dizin yapısı vanilla ile aynı: `step/stone1.mp3` → anahtar `step/stone1`.
//! `assets/sounds.json` olay eşlemesi de paketle birlikte durur.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Default)]
pub struct SoundIndex {
    root: PathBuf,
    /// Uzantısız göreli anahtar → dosya yolu.
    sounds: BTreeMap<String, PathBuf>,
}

impl SoundIndex {
    /// `root/sounds` altındaki tüm .mp3/.ogg/.wav dosyalarını tarar.
    pub fn load(root: impl AsRef<Path>) -> io::Result<Self> {
        let root = root.as_ref().to_path_buf();
        let mut sounds = BTreeMap::new();
        let dir = root.join("sounds");
        if dir.is_dir() {
            walk(&dir, &dir, &mut sounds)?;
        }
        Ok(Self { root, sounds })
    }

    pub fn get(&self, key: &str) -> Option<&Path> {
        self.sounds.get(key).map(|p| p.as_path())
    }

    pub fn len(&self) -> usize {
        self.sounds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sounds.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.sounds.keys().map(|s| s.as_str())
    }

    /// Örneğin `liquid/` ile başlayan anahtarlar.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.sounds
            .keys()
            .filter(move |k| k.starts_with(prefix))
            .map(|s| s.as_str())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Paketteki `sounds.json` (olay → dosya eşlemesi) var mı?
    pub fn sounds_json_path(&self) -> PathBuf {
        self.root.join("sounds.json")
    }
}

fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            walk(base, &path, out)?;
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("mp3") | Some("ogg") | Some("wav")
        ) {
            let rel = path.strip_prefix(base).unwrap_or(&path);
            let key = rel
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(key, path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real_index() -> SoundIndex {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        SoundIndex::load(root).expect("assets yüklenmeli")
    }

    #[test]
    fn indexes_real_sound_pack() {
        let idx = real_index();
        assert!(idx.len() > 100, "yüzlerce ses dosyası bekleniyor: {}", idx.len());
    }

    #[test]
    fn known_keys_resolve() {
        let idx = real_index();
        assert!(idx.get("step/stone1").is_some(), "step/stone1 olmalı");
        assert!(idx.get("random/click").is_some(), "random/click olmalı");
        assert!(idx.get("liquid/splash").is_some(), "liquid/splash olmalı");
        assert!(idx.get("yok/boyle-bir-ses").is_none());
    }

    #[test]
    fn prefix_queries_work() {
        let idx = real_index();
        let liquid: Vec<_> = idx.with_prefix("liquid/").collect();
        assert!(liquid.len() >= 5, "liquid/ en az 5 ses: {}", liquid.len());
        let steps: Vec<_> = idx.with_prefix("step/").collect();
        assert!(steps.len() >= 20, "step/ en az 20 ses: {}", steps.len());
    }

    #[test]
    fn sounds_json_shipped_with_pack() {
        let idx = real_index();
        assert!(idx.sounds_json_path().is_file(), "assets/sounds.json pakette olmalı");
    }

    /// Bir mp3'ün gerçekten çözülebildiğini doğrula (symphonia probe).
    #[test]
    fn mp3_probe_succeeds() {
        use symphonia::core::codecs::CODEC_TYPE_NULL;
        use symphonia::core::formats::FormatOptions;
        use symphonia::core::io::MediaSourceStream;
        use symphonia::core::meta::MetadataOptions;
        use symphonia::core::probe::Hint;

        let idx = real_index();
        let path = idx.get("random/click").expect("random/click");
        let file = std::fs::File::open(path).unwrap();
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let probed = symphonia::default::get_probe()
            .format(&Hint::new(), mss, &FormatOptions::default(), &MetadataOptions::default())
            .expect("mp3 format olarak tanınmalı");
        let track = probed
            .format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .expect("ses izi olmalı");
        assert!(
            track.codec_params.sample_rate.unwrap_or(0) > 0,
            "örnekleme oranı okunmalı"
        );
    }
}
