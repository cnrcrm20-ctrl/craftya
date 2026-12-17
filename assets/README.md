# assets/

Oyunun varlık (asset) dosyalarının kök klasörü. **Bu klasöre dokuları sen koyacaksın** —
kod buradaki dosyaları okur, üretmez, değiştirmez.

## Beklenen yapı (öneri)

```
assets/
├── textures/
│   ├── block/        ← blok dokuları (16x16 PNG önerilir)
│   │   └── stone.png
│   ├── item/         ← eşya dokuları
│   ├── entity/       ← yaratık/oyuncu dokuları
│   └── gui/          ← arayüz dokuları
├── sounds/
│   └── ...
└── lang/
    └── tr_tr.json
```

## Kurallar

- **Asset key = göreli dosya yolu**, `/` ayraçlı:
  `textures/block/stone.png`
- PNG dosyaları geçerli imzaya sahip olmalı (başlık `IHDR` chunk'ı ile
  doğrulanır; boyut/bitiş bilgisi `AssetIndex` tarafından okunur).
- Kod bu klasörü taramakla yükümlüdür: `AssetIndex::load("assets/")`.

## Kod tarafı

```rust
use craftya_assets::AssetIndex;

let assets = AssetIndex::load("assets/")?;
let stone = assets.get("textures/block/stone.png");
let raw = assets.read_bytes("textures/block/stone.png")?;
```

Piksel çözümleme (PNG → RGBA) M5 render aşamasında eklenecek.
