# Craftya — Yol Haritası

**Vizyon:** Minecraft Java Edition'ın clean-room Rust yeniden yazımı.
Aynı dünya, aynı protokol, native performans (mobilde 60+ FPS, PC'de 700+ FPS hedefi).

## Durum Panosu

| Milestone | Durum |
|-----------|-------|
| M0 Workspace + core veri yapıları | ✅ Tamamlandı |
| M1 NBT codec | ✅ Tamamlandı |
| M1b Chunk serileştirme (anvil/NBT) | ⬜ |
| M1c Asset sistemi (assets/ okuyucu) | ✅ Tamamlandı |
| M2 Handshake/Login + vanilla sunucuya bağlanma | ⬜ |
| M3 Chunk paketi çözümleme + dünya deposu | ⬜ |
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
