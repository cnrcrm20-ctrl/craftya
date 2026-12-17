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
| M4 Worldgen: M4a noise ✅ / M4b diff aracı ✅ | 🟡 Canlı vanilla capture açık |
| M5 Render (wgpu) + kamera + kontroller | ✅ Tamamlandı (M5b su animasyonu + cam + FPS ✅; ışık/AO açık) |
| M6 Oynanış: kırma, envanter, crafting | ✅ Tamamlandı (çekirdek; UI + ses çıkışı açık) |
| M7 Multiplayer: hareket, entity, oyuncular | ✅ Tamamlandı (protokol + entity store; canlı sunucu doğrulama açık) |
| Ses paketi (vanilla-aktif mp3) | ✅ 595 dosya + sounds.json (1608 olay) |
| M8 Android hedefi + dokunmatik kontroller | ✅ Tamamlandı (NativeActivity APK CI artifact; touch joystick/butonlar, gomulu HUD + splash) |
| M9 Microsoft girişi + skin | ✅ Tamamlandı (device-code → XBL → XSTS → MC; offline mock tam akış) |
| M10 Native mod sistemi | ✅ Tamamlandı (Fabric json/zip/semver + otomatik SDK adaptasyonu + dlopen ABI) |
| M11 LOD (1024 chunk görüş) + performans | ✅ Tamamlandı (ChunkManager akış r=16 → 1089 chunk, frame bütçesi, Far→su atla; FPS ölçümü M8'de) |
| M12 Oyuncu fiziği + arayüz + protokol 763 doğrulama | ✅ Yürüme/yerçekimi/çarpışma/zıplama, düşme hasarı + ölüm/respawn, kalpler, nişangâh, basılı tutma kırma + ilerleme, blok seçim çerçevesi, hotbar eşya ikonları, gün/gece + saat, keep-alive, paket ID'leri resmî 763 tablosuyla düzeltildi |
| Android 13 emülatör testi (CI) | 🟡 API 33 AVD APK/x86_64 native lib'i ve proses açılışını doğruladı; `Resumed` sonrası GPU kurulumu eklendi. Gerçek ilk-kare testi WGSL'de desteklenmeyen `mod()` builtin'ini yakaladı; shader remainder ifadesi düzeltildi, yeşil AVD doğrulaması bekleniyor |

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
- **M5b durumu**: su animasyonu ✅, cam ✅, FPS başlığı ✅ — açık: ışık/AO,
  mobil/FPS ölçümü (aşağıda M5b bölümünde)

## M4b — Parite diff aracı — Tamamlandı ✅ (16.12)

- `craftya-core/src/chunk_diff.rs`: `diff_chunks` (98K blok/tur), `diff_report`
  (ilk 64 kayıt + toplam), pozisyon uyuşmazlık işareti — 5 test
- Canlı vanilla capture aracı AÇIK (sandbox'ta java/sunucu yok) —
  kayıt alındığında aynı diff ile %100 hedefi

## M5b — Su animasyonu + cam + FPS — Tamamlandı ✅ (16.12)

- Su kendi32 karelik şerit dokusunda (water_still 32×1024), shader'da
  zamana göre kare kaydırma; harmanlanmış, derinlik yazmayan ikinci geçiş
- Cam (9994) opak geçişte alpha-discard ile; tezgah (9995) dokuları
- FPS + slot başlıkta 0.5 sn'de bir güncellenir
- `craftya-render` artık workspace üyesi (önce CI'a hiç girmiyordu!) —
  wgpu/winit kodu ilk kez CI'da derleniyor

## M6 — Oynanış çekirdeği — Tamamlandı ✅ (16.12)

- `raycast.rs`: DDA voxel raycast (su/airet saydam, chunk sınırı güvenli) — 7 test
- `inventory.rs`: 36 slot, 64'lük yığın, hotbar seçim/tekerlek — 7 test
- `crafting.rs`: şekil eşleşmeli tarifler + vanilla 2×2 çekirdek (kalas,
  çubuk, tezgah, meşale) — 7 test
- Uygulama: sol tık kır / sağ tık koy (mesh yeniden üretimli), 1-9 tuşları
- Açık: crafting UI, kırma animasyonu/sesi, ses çıkışı (cpal/ALSA)

## M7 — Multiplayer paketleri — Tamamlandı ✅ (16.12)

- `craftya-protocol/src/play.rs`: clientbound parse (Add Entity, Update
  Position(+Rotation), Teleport Entity, Remove Entities, Sync Player
  Position) + serverbound yaz (Confirm Teleport, Player Position/Rotation,
  On Ground, Player Action) — 12 test
- `frame.rs`: ByteReader'e f32/f64/bool/position + ByteWriter
- `craftya-core/src/entity.rs`: EntityStore (spawn/move/despawn, lerp,
  teleport senkronu + confirm) — 5 test
- ID'ler 1.20.1 dokümanından; TODO(clean-room): canlı doğrulama

## Ses paketi — Tamamlandı ✅ (16.12)

- Kaynak: ücretsiz vanilla-aktif mp3 aynası (GitHub rhgrive3/minecraft-assets-121-mp3)
- `assets/sounds/`: 595 mp3 — step/dig/liquid/random/entity/mob/ui/ambient…
  (vanilla dizin düzeni) + `assets/sounds.json` (1608 olay eşlemesi)
- `craftya-assets/src/sounds.rs`: SoundIndex (anahtar = uzantısız yol),
  prefix sorgu, symphonia ile mp3 probe testi — 5 test
- Açık: ses çıkışı (oynatma), olay→çalma entegrasyonu

## M8 — Android hedefi + dokunmatik — Tamamlandı ✅ (16.12)

- `android/`: NativeActivity (hasCode=false, landscape fullscreen, minSdk 26),
  Gradle 8.6 + AGP 8.4.2, `lib_name=craftya_render`; wrapper yok (CI pinned)
- render: `crate-type=["cdylib","rlib"]`, `#[no_mangle] android_main` →
  `EventLoopBuilder::with_android_app`; `run_with_event_loop` ortak gövde
- CI `android APK` job: NDK r26d + cargo-ndk (arm64-v8a, --lib, --release) +
  `gradle assembleDebug` → `craftya-debug-apk` artifact; Maven flake retry
- Dokunmatik (çok parmak): sol alt yüzen joystick (WASD), sağ kenar
  JUMP/BREAK/PLACE butonları, kalan alan bakış sürükleme; klavye ile birleşik
- Gömülü HUD (`hud.rs`): renkli dikdörtgen pipeline + ascii.png metin +
  hotbar/seçim sprite; özel açılış ekranı (3 sn fade + CRAFTYA + ipucu),
  FPS+chunk durum satırı, mobilde 2× hotbar; arayüz pencere başlığına bağlı değil

## M9 — Microsoft girişi + skin — Tamamlandı ✅ (16.12)

- `craftya-auth`: HttpClient trait + ureq; device-code → token poll
  (Pending/Success/Denied) → Xbox Live authenticate → XSTS authorize (XErr→Denied)
  → Minecraft login → profile/skin; `validate_skin_png` (64×64 | 64×32)
- MockHttp ile offline tam akış testi (10 test); MS_CLIENT_ID canlı doğrulama açık

## M10 — Native mod sistemi — Tamamlandı ✅ (16.12)

- `craftya-mods`: json/zip(stored+deflate)/semver(range subset)/fabric metadata
  keşfi; `bootstrap(mods_dir, Env) → ModReport`; Java entrypoint → RequiresJvm,
  yanlış yan → Skipped, çift SDK (jar+native) → Paired otomatik uyarlama,
  fabric-api → builtin katman
- `native.rs`: libloading dlopen, ABI v1 HostApi (user_data + log/register_tick),
  abi mismatch → init -2; `hello-native-mod` örnek .so + CI'da `cargo build`
  adımıyla üretilip test ediliyor (34+2 test)

## M11 — LOD + akış — Tamamlandı ✅ (16.12)

- `craftya-core/lod.rs`: `LodLevel{Full,Far}`, `lod_level_for_distance` (12 chunk
  eşiği), 16×16→8×8 downsample (yükseklik maks, biyom mod) — testli
- `craftya-core/manager.rs`: ChunkManager — istenen `(2r+1)²` küme, bütçeli
  `pending()` (en yakın önce), `set_center` evict; r=16 → **1089 chunk** (1024+)
- app: chunk başına GPU tamponu + tek tek draw (tüm dünya tek mesh değil),
  `stream_chunks` frame başına 6 chunk bütçesi, açılışta 49 senkron chunk,
  Far chunk'larda su geçişi atlanır (LOD); kır/koy sadece değişen chunk'ı
  yeniden mesh'ler; başlıkta `chunk n/m` sayacı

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
