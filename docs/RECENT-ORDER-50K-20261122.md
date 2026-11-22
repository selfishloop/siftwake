# `search_recent`: sıralama önbelleği var ve yok — 50k

22 Kasım.

**Değişiklik:** mtime sıralama önbelleği (SWORD001) artık açılış seçeneği.

- `Options::mtime_order`; bu ölçümden sonra varsayılanı `true` (aşağıda).
- Kapalıyken bakım yalnız sözlüğü kuruyor. `search_recent` aynı sayfayı
  bütün eşleşmeleri sıralayarak veriyor.

Bu ölçüm iki yolun hızını aynı veritabanında karşılaştırıyor.

## Sonuç

| | Önbellek yok | Önbellek var |
| --- | ---: | ---: |
| **41 sorguluk tur, p50 / p95** | 4.976 / 5.045 ms | **594 / 607 ms** (8,4×) |
| Tur CPU'su, p50 | 4.969 ms | 594 ms |
| 41 vakanın p95 toplamı | 5.116,5 ms | 616,5 ms |
| Önbelleğin daha hızlı olduğu vaka | — | **39/41** |
| Önbellek boyutu (3 run) | — | **0,60 MB** |
| Önbellek kurulumu (`maintain_idle` + bekleme) | — | 362–518 ms |
| Tepe private commit (OS, süreç ömrü) | 21,25–22,06 MiB | 17,84–17,88 MiB |
| Açılış | 7,1–7,4 ms | 7,2–7,4 ms |

**Sonuçlar:** sekiz kolun hepsinde 41 vakanın sonuç özetleri aynı (anahtar,
sürüm ve sonuç sayısı). Önbellek sırayı değiştirmiyor, yalnız hızlandırıyor.

**Vaka başı p95** (ms, her etiketin 4 kolunun medyanı):

| Sorgu | Eşleşme (ilk 50) | Yok | Var | Hızlanma |
| --- | ---: | ---: | ---: | ---: |
| `ve` | 50 | 525,47 | 1,33 | 394× |
| `id` | 50 | 621,05 | 1,90 | 327× |
| `olduğu` | 50 | 334,57 | 2,76 | 121× |
| `arasında` | 50 | 443,39 | 5,06 | 88× |
| `birlikte` | 50 | 187,66 | 7,54 | 25× |
| `görenler` | 50 | 32,93 | 5,29 | 6× |
| `üreticisi` | 50 | 8,02 | 2,55 | 3× |
| `kendisine çıkacağını` | 17 | 3,15 | 2,72 | 1,2× |
| `İnternetten hazinem` | 1 | 0,91 | 0,92 | 1,0× |
| **`zx`** | 28 | **232,48** | **491,33** | **0,5×** |

[41 vakanın tamamı ve ham örnekler](benchmarks/recent-order-50k-20261122/) ·
[Analiz](benchmarks/recent-order-50k-20261122/analyze.mjs)

## Değerlendirme

- **Önbellek ucuz:**
  - 0,60 MB disk (sözlük 77,96 MB);
  - yarım saniyelik kurulum.
- **Önbelleği kapatmak ne kazandırır:** neredeyse hiçbir şey. Önceki
  mesajlarda "sözlük + sıralama ~71 MB" diye anılan ek diskin %99'u sözlük.
- **Kazanç büyük:** sık geçen kelimelerde 25–400 kat.
  - Önbelleksiz yol bütün eşleşmeleri bulup sıralıyor: `ve` için 47.523
    belge.
  - Önbellekli yol en yeniden başlayıp ilk 50 eşleşmede duruyor.
- **Nadir kelimeler:** fark küçük (1–3×), çünkü eşleşme zaten az.
- **RAM:** önbellekle tepe ~3,5 MiB daha düşük; önbelleksiz yol sıralama
  için bütün eşleşmeleri bellekte tutuyor.
- **Tek kötüleşme `zx`:** iki harfli terim sözlüğe ve trigram'a girmiyor.
  - Önbellekli yolda belge belge en yeniden doğrulama yapılıyor: 491 ms.
  - Önbelleksiz yol daha hızlı: 232 ms.
  - 20 Kasım ölçümünde de vardı (377 / 99 ms). Kısa terim işinin parçası.

**Karar (22 Kasım, kullanıcı):** bu sonuçla `Options::mtime_order` varsayılanı
`true` yapıldı. Kapatmak isteyen açılışta `mtime_order: false` veriyor; o
zaman bakım yalnız sözlüğü kuruyor ve `search_recent` aynı sayfayı daha yavaş
veriyor.

## Yöntem ve sınırlar

- **Kod:** `8109474` üzerine commit'lenmemiş seçenek değişikliği
  (`engine_dirty`).
- **Profil:** varsayılan (SEG06, sözlük, sıralama derlemede).
- **Corpus:** aynı 50k Türkçe payload. Corpus'ta `mtime` yok. Program her
  belgeye anahtardan türetilmiş, anahtar sırasıyla ilişkisiz bir `mtime`
  veriyor (bir yıla dağılmış saniyeler). Gerçek uygulamada mtime dağılımı
  farklı olabilir.
- **Akış:** bir ingest (500 belge/commit, `maintain_idle`, sözlük), ardından
  8 kol (ABBA + BAAB).
  - "Yok" kolu `.order.idx` dosyalarını silip varsayılan açıyor.
  - "Var" kolu `mtime_order: true` ile açıp önbelleği yeniden kuruyor.
  - Kol başına 41 sorgu × 12 tur, `search_recent`, ilk 50.
- **Ölçülmedi:** soğuk cache, çok run'lı veya churn'lü slot, eşzamanlı
  yazma.
- **RAM:** Windows süreç sayacı.
- **Çalışma alanı:** geçici klasör koşu sonunda silindi; corpus SHA aynı.
