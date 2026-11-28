# Siftwake ve Tantivy: Prefix, Word ve büyük belgeler, 50 bin belge — 28 Kasım

[Plan](LARGE-COMPARISON-PLAN-20261128.md). Loglar:
[large-comparison-20261128](benchmarks/large-comparison-20261128/).

## Sonuç

| Ölçüm | Siftwake | Tantivy | Siftwake + hafif WAL |
| --- | ---: | ---: | ---: |
| 50k yükleme + bakım | 23,47 / 22,38 s | 10,80 / 10,84 s | 22,28 / 22,36 s |
| Yükleme süreç CPU | 37,1 / 35,1 s | 18,9 / 18,9 s | 35,6 / 35,0 s |
| **Disk** | **300,85 MB** | **128,43 MB** | 300,85 MB |
| **Yükleme tepe private commit** | **19,2 / 20,1 MiB** | 43,0 / 43,2 MiB | 18,5 / 19,6 MiB |
| Okuyucu hazır, p50 / p95 | 24,3 / 27,0 ms | 3,9 / 4,7 ms | 24,8 / 26,4 ms |
| Boşta private commit | 2,4 MiB | 1,1 MiB | 2,4 MiB |
| **Tekli güncelleme, görünür olana kadar p50 / p95 / max** (`n=48`) | 40,0 / 64,9 / 86,3 ms | 46,0 / 64,9 / 80,4 ms | **1,7 / 3,2 / 3,5 ms** |

Prefix turu. Yükleme ve tekli güncelleme Word turunda da aynı.

**Arama, 41 sorgu × ilk sayfa ve tam sayım, sorgu başına medyanların toplamı (p95'lerin toplamı):**

| Tur | Siftwake ilk sayfa | Tantivy ilk sayfa | Siftwake tam sayım | Tantivy tam sayım |
| --- | ---: | ---: | ---: | ---: |
| **Prefix** (varsayılan) | 59,1 (67,7) ms | **33,2 (41,0) ms** | 67,5 (77,4) ms | **36,7 (45,8) ms** |
| **Word** | 57,7 (66,5) ms | **26,7 (36,3) ms** | 65,4 (72,3) ms | **30,4 (38,9) ms** |
| Prefix, büyük belgelerle | **323,7 (346,6) ms** | 791,8 (921,2) ms | **333,0 (355,4) ms** | 795,5 (953,6) ms |
| Word, büyük belgelerle | **321,2 (356,3) ms** | 783,5 (919,0) ms | **327,8 (367,9) ms** | 786,3 (927,9) ms |

Siftwake'in daha hızlı olduğu vaka: Prefix'te 82 vakanın 6'sı, Word'de 2'si.

**Büyük belgeler** (her biri ayrı süreç ve commit; 2 blok, iki değer de aynı aralıkta):

| Belge | Siftwake commit | Tantivy commit | Siftwake tepe / motorun payı | Tantivy tepe / motorun payı | Siftwake disk | Tantivy disk |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 2 MiB | 94 ms | 108 ms | 17,9 / 12,5 MiB | 39,4 / 33,5 MiB | +2,75 MB | +1,65 MB |
| 8 MiB | 226 ms | 259 ms (+626 ms merge) | 24,0 / 12,0 MiB | 89,5 / 77,2 MiB | +9,74 MB | +3,93 MB |
| 32 MiB − 64 KiB | 731 ms | 820 ms | **75,0 / 37,3 MiB** | **287,7 / 250,3 MiB** | +36,10 MB | +22,13 MB |

"Motorun payı": tepe private commit eksi belge kurulduktan sonraki private
commit. Çağıranın belge kopyası bunun dışında.

Siftwake bakımı (merge, mühür, türetilmiş önbellekler) büyük belgelerden sonra
3,8 s sürüyor; disk 349,4 MB'tan 366,1 MB'a çıkıyor (sözlükler ve sıralama
önbelleği). Tantivy'de ek merge yok, disk 156,1 MB.

## Değerlendirme

- **Kelime ve önek aramasında Tantivy önde, yaklaşık 2 kat.** 21 Kasım'daki
  alt dize ölçümünde Siftwake 41 vakanın 40'ında öndeydi. Tantivy orada her
  adayı belge metniyle doğruluyordu. Burada iki motor da yalnız kelime
  sözlüğünü kullanıyor; Tantivy'nin posting listeleri daha hızlı.
  - **İki kelimeli sorgular:** "kısım dişli" Word'de 2,14 ms'ye karşı
    0,08 ms, "ilçesine köyleri" 2,27'ye karşı 0,42 ms. Tantivy kesişimi atlama
    listeleriyle yapıyor; Siftwake'in iki terimli sorguda ~2 ms tabanı var.
  - **Çok sık kelimede tam sayım:** "ve" Word'de 8,28 ms'ye karşı 1,68 ms,
    "id" 4,15'e karşı 1,12 ms.
  - Nadir tek kelimelerde iki motor yakın (0,02–1 ms).
- **Büyük belgeler sayfaya girince Siftwake 2,4 kat hızlı.** Büyük belge
  içeren bir sayfa Siftwake'te ~24 ms, Tantivy'de ~72 ms ("chicago studio",
  "külliyatı", "protest" gibi vakalar; Tantivy belgeyi sıkıştırılmış doküman
  deposundan açıyor).
- **Büyük belge yazarken RAM: Siftwake'in motor payı 32 MiB'lık belgede
  37 MiB, Tantivy'nin 250 MiB.** Commit süreleri yakın, Siftwake biraz önde.
- **Disk açığı sürüyor:** 50k'da 301 MB'a karşı 128 MB (2,3 kat). Büyük
  belgelerde de Siftwake ~1,6 kat fazla yazıyor.
- **Yükleme 2 kat yavaş.** 21 Kasım'da 20,3'e karşı 14,3 s'ydi; bu koşuda
  Tantivy'nin şeması daha küçük (trigram yerine kelime alanı), bu yüzden fark
  büyüdü.
- **Karar 4 için:** hafif WAL katmanı tekli güncellemeyi görünür olana kadar
  40 ms'den **1,7 ms'ye** indiriyor; arama ve yükleme aynı. Bedeli: 8 MiB'lık
  belge katmana girdikten sonra flush'ta 233 ms ve 37,7 MiB tepe; 32 MiB'lık
  belgede commit 731 ms yerine 1.239 ms ve tepe 75'e karşı 135 MiB (katmandaki
  8 MiB'lık belge önce run'a dökülüyor).

## Doğruluk

- Her sorgu sayfası (82 vaka × 24 tur × her kol), ısınmada ve her örnekte,
  corpus'u kelime kelime tarayan bağımsız modele karşı birebir kontrol edildi:
  toplam, anahtarlar ve belge içerikleri.
- **Ölçüm düzeneğinde bulunan iki şey:**
  - Tantivy'nin tek terimli önek sorgusu varsayılan olarak en fazla 50 kelime
    türevine genişliyor ve gerisini sessizce atıyor ("büyük": 15.293 yerine
    13.869 sonuç). Düzenekte sınır kaldırıldı (`set_max_expansions(u32::MAX)`).
  - Modelin ilk hâli büyük belgede iki kelimenin aynı alt belgeden gelmesini
    istiyordu; düzeltildi.

## Yöntem ve sınırlar

- **Sürümler:** motor `b76df84`; düzenek `tools/native_tantivy` (bu raporla
  birlikte commit'leniyor), Tantivy 0.27.0. İkili SHA `plan.json` içinde.
- **Corpus:** SHA `881756DA…CF12`, ilk 50.000 belge, özgün gövdeler. Büyük
  belgeler aynı corpus'un ilk gövdeleri `\n` ile birleştirilerek kuruldu
  (2 MiB: gövde 0–…, 8 MiB ve 32 MiB devamı); yeni corpus yok.
- **Sorgular:** 21 Kasım'daki 41 vaka; her biri ilk sayfa (offset 0, limit 50)
  ve tam sayım. Tantivy'de skor yok, anahtar sırası (hızlı alanla).
- **Tantivy ayarları:** 1 işçi, 32 MB arena; kelime alanı Türkçe katlanmış
  metin, `SimpleTokenizer` + `LowerCaser`, konum ve alan normu yok.
- **Sıra:** Prefix bloğu 0: Siftwake → Tantivy → katmanlı; blok 1 ters. Word:
  Siftwake → Tantivy, sonra ters. Her blok kendi seed'iyle.
- **Önbellek:** açılış ve sorgu öncesi dosyalar okunarak ısıtıldı (sıcak
  cache). Soğuk açılış ölçülmedi.
- **RAM:** Windows süreç private commit'i (yaşam boyu tepe). Makinenin toplam
  belleği değil.
- **Tekrarlar:** Tantivy'de Windows "Access is denied" hatası iki kez çıktı
  (Prefix blok 1 tekli güncelleme, Word blok 1 seed); 16 ve 21 Kasım'da da
  görülmüştü. Seed boş slotla yeniden başladı, tekli güncelleme kaldığı yerden
  sürdü; ikisi de kayıtlı:
  [prefix](benchmarks/large-comparison-20261128/prefix/retries.log),
  [word](benchmarks/large-comparison-20261128/word/retries.log).
- **Ölçülmedi:** SQLite (bu tur kapsam dışı), alt dize turu (21 Kasım geçerli),
  soğuk cache, eşzamanlı yazma altında arama, uzun churn.
- **Çalışma alanı:** `data/benchmark-work/fdb/large-comparison` ve
  `data/benchmark-work/tantivy` her kol sonunda boşaltıldı; 21 Kasım'dan kalan
  Tantivy indeksi de bu koşuda silindi.
