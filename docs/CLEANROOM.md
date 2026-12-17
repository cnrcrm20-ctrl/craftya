# Craftya — Clean Room Kuralları

Craftya, Minecraft Java Edition'ın **clean-room** (sıfırdan yeniden yazma) projesidir.
Aşağıdaki kurallar projenin legal kalmasını sağlayan TEMEL kurallardır. ihlal edilirse proje biter.

## Yapilabilir ✅

1. **Herkese açık protokol dokümanları**: wiki.vg / Minecraft Wiki protokol sayfaları,
   paket isimleri, alan sıraları, state tabloları.
2. **Sunucu gözlemi**: Kendi sunucumuza (Craftya) vanilla bir istemciyle bağlanıp
   trafiği kaydetmek, paketleri incelemek. Bu, davranışın "ne olduğu"nun kaynağıdır.
3. **Herkese açık veri raporları**: Vanilla kurulumunun ürettiği `reports/blocks.json`,
   `reports/biomes.json` gibi **veri dosyaları** (kod değildir, oyunun ürettiği veridir).
4. **Kendi yazdığımız kod**: Her satırı bu depoda sıfırdan yazıyoruz.
5. **Diferansiyel test**: Aynı seed ile vanilla sunucudan aldığımız chunk'ları
   kendi worldgen çıktımızla karşılaştırmak (girdi/çıktı karşılaştırması, kopya kod değil).

## Yapilmaz ❌

1. **Mojang kaynak kodunun decompile/decode edilmesi** — hiçbir kaynak koduna bakmak yok.
2. **Mojang kodunun kopyalanması** — çeviri de dahil, hiçbiri.
3. **Tersine mühendislikle elde edilen kodun depoya konması** — özet, pseudocode
   veya "yardımcı not" bile olsa bakılan kaynaktan gelen kod buraya girmez.
4. **Dokümanların kopyalanması** — protokol sayfalarından davranış çıkarılır,
   metin kopyalanmaz.

## Karar Kuralı

Bir bilgi kaynağından emin değilsen: **kullanma**, sunucu gözlemine veya
kendi yazdığın mantığa düş. Şüphe = temiz kaynak.

## Referans

Bu model, toplulukta bilinen clean-room yaklaşımlarına dayanır.
Projenin adı, logosu, varlıkları Mojang'a aittir; Craftya bağımsız bir
uygulamadır ve Mojang/Microsoft ile bağlantılı DEĞİLDİR.
