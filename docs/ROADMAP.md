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
| M3 zlib + chunk paketi | ✅ Tamamlandı (canlı doğrulama M4b'ye erteli) |
| M4 Worldgen: M4a noise ✅ / M4b parite ⬜ | 🟡 Devam |
| M5 Render (wgpu) + kamera + kontroller | ✅ Tamamlandı (M5b: animasyon/şeffaflık/ışık açık) |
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

## M3 — DEFLATE/zlib + chunk paketi — Tamamlandı ✅ (16.12)

- `craftya-protocol/src/deflate.rs`: kendi inflate'imiz — puff tarzı Huffman
  (sabit/dinamik kodlar), `zlib_compress` (stored-only yazıcı, header/adler)
- `connection.rs`: `read/write_logical_frame` — `data_len` HER ZAMAN
  sıkıştırılmamış boyut; yazıcıda payload ≥ `compression_threshold` → zlib
- `chunk_packet.rs`: PlayState — length → chunkX/Z → ground-heightmaps (NBT)
  → 24 section (yönlü bit uzunluğu + palet + data) → ışık atlanır
- Python `zlib` vektörleriyle byte-roundtrip testleri (stored + dinamik Huffman)
- **CI yeşil** — `49884640194`. Canlı vanilla login/chunk doğrulaması M4b'ye erteli

## M4a — Seed'li overworld noise — Tamamlandı ✅ (16.12)

- `craftya-worldgen/src/noise.rs`: SplitMix64 + Perlin2 (seed'li perm, fBm)
- `overworld.rs`: `Overworld{continent,hills,detail}` → yükseklik → katmanlar
  (bedrock/stone/dirt/grass/sand/water) + deterministik ağaç (meşe)
- BlockRegistry'ye placeholder state id'leri: water 9999, sand 9998,
  oak_log 9997, oak_leaves 9996 (clean-room canlı dump'ıyla değiştirilecek)
- 15 test (determinism, katmanlar, deniz, ağaç, perlin) — **CI yeşil**
- **M4b (vanilla byte-paritesi) AÇIK**: aşağıdaki parite stratejisi uygulanacak

## M5 — PNG + mesh + kamera + wgpu pencere — Tamamlandı ✅ (16.12)

- `craftya-assets/src/png.rs`: kendi inflate'imizle PNG IDAT çözme
  (filtre 0–4, paeth; tipler 0/2/3/4/6; non-interlaced), nearest resize
- `craftya-render`: texture atlası (animasyon şeridinden ilk kare, half-texel
  UV), chunk mesh + yüz culling (su→sadece hava, katı→hava|su), uçuş kamerası
  (WASD+Space/Shift, fare bakış), wgpu 0.19 + winit 0.29 pencere
  (`cargo run -p craftya-render`); WGSL: alpha-discard (yaprak), depth32
- `assets/` paketi repoda (4156 dosya, `0b61a67`) — CI atlas testi gerçek doku ile
- ~25 test — **CI yeşil** — `49887590236`
- **M5b (açık)**: kare kare su animasyonu, şeffaf bloklar (cam), ışık/AO
  yayılımı, mobil/FPS ölçümü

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
