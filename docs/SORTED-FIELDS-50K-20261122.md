# `search_sorted`: alan önbelleği var ve yok — 50k

22 Kasım. Yeni `search_sorted(&q, field, SortOrder)` ve otomatik SWSRT001 alan
önbelleği. Tasarım: [plan](SORTED-FIELDS-PLAN-20261122.md).

## Sonuç

`size` alanına göre, ilk 50, azalan ve artan yönde.

| | Önbellek yok | Önbellek var |
| --- | ---: | ---: |
| **82 çağrılık tur, p50 / p95** | 13.450 / 13.939 ms | **1.580 / 1.807 ms** (8,5×) |
| Tur CPU'su, p50 | 13.063 ms | 1.531 ms |
| p95 toplamı, azalan | 7.635 ms | **949 ms** |
| p95 toplamı, artan | 7.579 ms | **981 ms** |
| Önbelleğin daha hızlı olduğu vaka | — | **azalan 36/41, artan 37/41** |
| Önbellek boyutu (3 run) | — | **0,60 MB** |
| İlk sorgu + kayıt + kurulum | 355–365 ms (yalnız ilk sorgu) | 456–1.010 ms |
| Tepe private commit (OS, süreç ömrü) | 22,21–22,62 MiB | 17,80–18,24 MiB |
| Açılış | 7,7–8,1 ms | 8,2–8,3 ms (bir kolda 19,2) |

**Sonuçlar:** sekiz kolun hepsinde 41 vaka × 2 yönün sonuç özetleri aynı
(anahtar, sürüm ve sonuç sayısı). Önbellek sırayı değiştirmiyor.

**Vaka başı p95** (ms, her etiketin 4 kolunun medyanı):

| Sorgu | Yok, azalan | Var, azalan | Yok, artan | Var, artan |
| --- | ---: | ---: | ---: | ---: |
| `ve` | 809,23 | **2,55** | 777,14 | **2,17** |
| `id` | 1.010,70 | **2,75** | 972,83 | **2,82** |
| `olduğu` | 504,41 | **4,59** | 494,52 | **4,54** |
| `arasında` | 613,66 | 6,87 | 651,53 | 7,37 |
| `birlikte` | 267,61 | 10,83 | 256,12 | 11,00 |
| `üreticisi` | 12,47 | 3,93 | 11,65 | 4,25 |
| `kendisine çıkacağını` | 4,49 | 4,10 | 4,14 | 3,61 |
| **`zx`** | 322,96 | **759,84** | 326,12 | **797,18** |

[Bütün vakalar ve ham örnekler](benchmarks/sorted-field-50k-20261122/) ·
[Analiz](benchmarks/sorted-field-50k-20261122/analyze.mjs)

## Değerlendirme

- **`search_recent` ile aynı tablo, her alan ve her iki yön için.**
  - Sık kelimelerde 25–370×.
  - Nadir kelimelerde 1–3×.
  - Önbellek 0,6 MB, kurulum bir saniyenin altında.
- **Artan yön azalan kadar hızlı.** Önbellek tek listeyi iki yönde de
  kullanıyor.
- **Otomatik kayıt çalışıyor.**
  - İlk sorgu önbelleksiz yoldan doğru cevap veriyor ve alanı kaydediyor.
  - Bir sonraki bakım önbelleği kuruyor.
  - "Var" kollarında ilk sorgu + bakım + kurulum toplamı 0,46–1,01 s.
- **RAM:** önbellekle tepe ~4,4 MiB düşük. Önbelleksiz yol sıralama için
  bütün eşleşmeleri bellekte tutuyor.
- **Tek kötüleşme `zx`:** önbellekle 323 → 760 ms. `search_recent`'teki
  durumla aynı: iki harfli terim sözlüğe ve trigram'a girmiyor, önbellekli
  yol belge belge doğruluyor. Kısa terim işinin parçası.

## Testler

| Profil | Geçti / kaldı / ignored |
| --- | --- |
| Varsayılan (SEG06 + sözlük + sıralama) | **285 / 0 / 22** |
| `bounded-engine` + `sealed-open` (sıralama kodu yok) | **251 / 0 / 18** |
| Aynısı + SEG06 + sözlük (sıralama kodu yok) | **267 / 0 / 19** |
| `--no-default-features` | **113 / 0 / 4** |

**Yeni testler:**

- **Kaba kuvvet eşitliği:** [tests/sorted_fields.rs](../tests/sorted_fields.rs)
  - değerler: negatif, sıfır, eşit, eksik, metin, ondalık, `i64::MAX`;
  - iki yön; önbellekli ve önbelleksiz;
  - silme, üzerine yazma, bellekteki delta, merge, yeniden açılış ve strict
    açılış sonrası.
- **Temizlik:** merge edilen run'ların alan önbellekleri reclaim ile gidiyor.
- **Anlık görüntü:** yazıcı bir değeri değiştirse de eski görüntü kendi
  sırasını koruyor.
- **Alan sınırı:** 8 alan sınırı; 9. alan önbelleksiz doğru çalışıyor.
  `drop_sorted_field` dosyaları siliyor; sonraki sorgu alanı yeniden
  kaydediyor.
- **Hasar:**
  - tek bayt bozma ve kesme;
  - başka bir alanın dosyası yerine konmuş dosya (ad uyuşmazlığı).

  Hiçbirinde yanlış sıra yok; bakım bozuk dosyayı bayt bayt aynı haliyle
  yeniden kuruyor.
- **Süreç sonlandırma:** önbellek yazılırken süreç öldürülünce geçici dosya
  açılışta toplanıyor, sonuçlar doğru, sonraki bakım yeniden kuruyor.
- **Uyumluluk:** sıralama kodu olmayan derleme `.sort-*.idx` içeren
  veritabanını açıyor, yazıyor ve merge ediyor; canlı run'ların dosyalarına
  dokunmuyor, merge edilenlerinkini siliyor.
  [tests/sorted_compat.rs](../tests/sorted_compat.rs)

**Statik kontroller:** `cargo fmt --check`; Clippy `-D warnings` beş profilde
temiz.

**Geliştirme sırasında bulunan hata:** bakım, veri CRC'si bozuk önbelleği
yalnız başlığa bakıp sağlam sayıyordu. Artık sorgu yolundaki gibi tam
doğruluyor.

## Yöntem ve sınırlar

- **Kod:** `8109474` üzerine commit'lenmemiş değişiklikler (`engine_dirty`).
- **Profil:** varsayılan.
- **Corpus:** aynı 50k Türkçe payload; corpus'ta `size` yok. Program her
  belgeye anahtardan türetilmiş, anahtar sırasıyla ilişkisiz bir `size`
  veriyor (0–19.999, çok sayıda eşit değer).
- **Akış:** bir ingest, ardından 8 kol (ABBA + BAAB).
  - "Yok" kolu `.sort-*.idx` dosyalarını silip ölçüyor.
  - "Var" kolu ilk sorguyla kaydedip `maintain_idle` + bekleme ile kuruyor.
  - Kol başına 41 sorgu × 2 yön × 12 tur.
- **Ingest:** 30,7 s, önceki ölçümlerden yavaş. Bu koşuda makine
  yavaştı; ingest süresi ölçümün konusu değil.
- **Ölçülmedi:** soğuk cache, çok run'lı veya churn'lü slot, eşzamanlı
  yazma.
- **RAM:** Windows süreç sayacı.
- **Çalışma alanı:** geçici klasör silindi; corpus SHA aynı.
- **1. sürüm sınırları:**
  - yalnız tam sayı alanlar;
  - en çok 8 alan;
  - C ABI'de karşılık yok.
