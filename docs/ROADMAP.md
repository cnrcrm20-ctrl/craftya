# Craftya — Yol Haritası

**Vizyon:** Minecraft Java Edition'ın clean-room Rust yeniden yazımı.
Aynı dünya, aynı protokol, native performans (mobilde 60+ FPS, PC'de 700+ FPS hedefi).

## Durum Panosu

| Milestone | Durum |
|-----------|-------|
| M0 Workspace + core veri yapıları | ✅ Tamamlandı |
| M1 NBT codec | ✅ Tamamlandı |
| M1b Chunk serileştirme (anvil/NBT) | ✅ Tamamlandı |
| M1c Asset sistemi (assets/ okuyucu) | ✅ Tamamlandı |
| M2 Handshake/Status/Login + TCP bağlantı | ✅ Tamamlandı |
| M3 zlib + chunk paketi + canlı sunucu doğrulaması | ⬜ |
| M4 Worldgen parite (seed → birebir chunk) | ⬜ |
| M5 Render (wgpu) + kamera + kontroller | ⬜ |
| M6 Oynanış: kırma, envanter, crafting | ⬜ |
| M7 Multiplayer: hareket, entity, oyuncular | ⬜ |
| M8 Android hedefi + dokunmatik kontroller | ⬜ |
| M9 Microsoft girişi + skin | ⬜ |
| M10 Native mod sistemi | ⬜ |
| M11 LOD (1024 chunk görüş) + performans | ⬜ |

## M0 — Tamamlandı ✅

- **CI**: GitHub Actions ile her push'da `cargo test --workspace` + release build
  (başarısızlıkta hata detayları annotation + check-run çıktısına yazılır)
- Cargo workspace: `craftya-core`, `craftya-worldgen`, `craftya-protocol`
- `PalettedContainer`: vanilla ağ biçiminde bit-paketleme (spanning'siz long'lar,
  4→8 bit büyüme, global palette geçişi) + network roundtrip testleri
- `Chunk`/`Section`: 24 section, Y ∈ [-64, 320), protokol sırasıyla indeksleme
  (`y<<8 | z<<4 | x`)
- `BlockRegistry` iskeleti (state id'leri clean-room doğrulama bekliyor)
- `WorldGenerator` arayüzü + FlatWorld referansı
- Paket registry + handler trait'i (modlanabilir mimari temeli)

## M1 — NBT codec — Tamamlandı ✅

- `craftya-core/src/nbt.rs`: TagType + Value ağacı, big-endian okuyucu/yazıcı
- Tüm etiket türleri: Byte/Short/Int/Long/Float/Double, ByteArray, String,
  List (tür saklar), Compound, IntArray, LongArray
- Testler: elle hazırlanmış baytlar, big-endian doğrulaması, tam tur roundtrip,
  truncation/negatif uzunluk hataları, iç içe compound listeleri

## M1b — Chunk serileştirme — Tamamlandı ✅

- `craftya-core/src/anvil.rs`: `chunk_to_nbt` / `chunk_from_nbt` (1.18+ formatı)
- Kök alanlar: xPos/zPos/yPos/Status/DataVersion/sections
- Section: Y, block_states (palette + opsiyonel data), biomes (tek değerli)
- `to_palette_data`: bits = max(4, ceil(log2(palet))), tek değerli bölümde data yok
- `chunks_blocks_equal` karşılaştırma yardımcısı (palet sırası bağımsız)
- Bilinen sınırlılıklar: Properties yok (default state), biyomlar geçici

## M2 — Handshake/Status/Login — Tamamlandı ✅

- `varint`: VarInt kodlama/çözme + altın bayt testleri (0, 127, 128, 767, -1...)
- `frame`: uzunluk önekli çerçeve + `ByteReader` (string/u16/i64/varint)
- `status`: serde'siz minimal JSON tarayıcı + vanilla-benzeri yanıtı çözer
- `connection`: TCP handshake → status → ping/pong → login start → Login Success
  / Set Compression / Disconnect olayları
- Testler **gerçek TCP** üzerinde mock vanilla sunucuyla koşar (CI'da localhost)
- Handshake baytları protokol dokümanıyla altın testte sabitlendi
- Sınır: sunucu sıkıştırma açarsa (Set Compression) M3'te zlib eklenecek

## Parite Test Stratejisi (M4 için)

1. Offline vanilla test sunucusuna bağlan, belirli seed/chunk'ları kaydet (M3).
2. Aynı chunk'ları kendi worldgen'imizle üret.
3. Blok-blok karşılaştır: `chunk_diff` aracı — %100 eşleşme hedefi.
4. Her uyuşmazlık: protokol/gözlem kaynağına dön, kodu düzelt (kopya yok).

## Notlar

- `PROTOCOL_VERSION` boş — vanilla handshake'i ile doldurulacak (M2).
- State id listesi placeholder — `reports/blocks.json` ile doğrulanacak (M1/M2).
- Doku dosyaları `assets/` klasöründen okunur (M1c); kod doku üretmez.
- index.html mevcut tanıtım sitesidir; launcher/oyun çıktıkça güncellenecek.
