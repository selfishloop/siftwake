# Sıkıştırılmış posting (SEG06) — 8 kollu ölçüm, 50k

21 Kasım. `56c81cb` kodu, bayrak kapalı (SEG05) ve `experimental-compressed-
postings` açık (SEG06).

Her kolda iki adım:

1. Boş geçici klasöre 50k akışlı ingest (500 belge/commit, `maintain_idle`).
2. Aynı veritabanında 41 katalog sorgusu, 8 tur, ilk sayfa ve exact.

Kollar ABBA + BAAB; klasör her koldan sonra silindi. Değerler 4 kolun
medyanı.

Önceki adım: [2. aşama ve blok önbelleği](COMPRESSED-POSTINGS-STAGE2-20261121.md).

## Sonuç

| Ölçüm | SEG05 | SEG06 |
| --- | ---: | ---: |
| **Disk** | 308,34 MB | **229,50 MB** (−%25,6) |
| İndeks (`.idx`) | 133,34 MB | **54,51 MB** (−%59,1) |
| Toplam ingest | 21,95 s | 23,35 s (+%6,4) |
| Yazma, 100 commit | 16,61 s | 17,97 s |
| Bakım | 5,26 s | 5,37 s |
| Süreç CPU | 27,85 s | 30,76 s (+%10) |
| Commit p50 / p95 / max | 161 / 212 / 348 ms | 183 / 213 / 360 ms |
| Tepe private commit (ingest) | 16,59 MiB | 16,93 MiB |
| Tepe private commit (41 sorgu) | 9,79 MiB | 10,81 MiB |
| Açılış / açılış + ilk sorgu | 7,3 / 28,6 ms | 7,9 / 29,5 ms |

**Ingest:** toplam süre dört yan yana çiftin dördünde arttı: +2,62, +1,01,
+1,77, +0,51 s. Commit p95 farkı iki yönde: −18, +28, −5, +6 ms.

**41 sorgu** (her vaka için 8 turun p95'i):

| | SEG05 | SEG06 |
| --- | ---: | ---: |
| İlk sayfa p95 toplamı | 1.339,6 ms | 1.350,2 ms (+%0,8) |
| Exact p95 toplamı | 8.765,2 ms | 9.032,7 ms (+%3,1) |
| SEG06'nın daha hızlı olduğu vaka | — | ilk sayfa 21/41, exact 16/41 |
| 1,2× ve 1 ms'den fazla yavaşlayan vaka | — | **0** |

**Sonuçlar:** sekiz kolun hepsinde 41 vakanın ilk sayfa ve exact özetleri
aynı.

[Ham ingest](benchmarks/compressed-postings-abba-50k-20261121/ingest.jsonl) ·
[Ham sorgular](benchmarks/compressed-postings-abba-50k-20261121/queries.jsonl) ·
[Vaka başı p95](benchmarks/compressed-postings-abba-50k-20261121/per-case-p95.json) ·
[Koşu kimliği](benchmarks/compressed-postings-abba-50k-20261121/status.json) ·
[Script](benchmarks/compressed-postings-abba-50k-20261121/run.ps1)

## Değerlendirme

- **Disk hedefi tuttu.**
  - İndeks %59, toplam %26 küçüldü.
  - Tantivy'ye (16 Kasım, 137,8 MB) göre fark 2,24× → 1,67×.
  - Kalan farkın çoğu sıkıştırmasız kaynak (172,2 MB).
- **Sorgular:** gerileme yok sayılabilecek düzeyde; ilk sayfa +%0,8, exact
  +%3. Hiçbir vaka eşiği aşmıyor.
- **Ingest:** +%6 süre, +%10 CPU, commit p50 +22 ms. Bedel kodlamada:
  - her id için bir varint üretiliyor;
  - her id için ayrı bir `write_all` çağrısı yapılıyor.

  İkincisi blok başına toplu yazıma çevrilebilir. Varsayılana almadan önce
  denenecek.
- **RAM:** ingest +0,3 MiB, sorgu sırasında +1,0 MiB. Blok önbelleği aynı
  bütçe içinde. Sorgu tepe farkının kaynağı ayrıştırılmadı.

## Ölçüm sınırları

- Yalnız sıcak cache. Soğuk açılış ölçülmedi.
- Sözlük ve sıralama kapalı.
- 4R, churn ve küçük commit yükü ölçülmedi.
- Karışık sürüm (SEG05 run'lar üzerine SEG06 merge) ölçülmedi; yalnız
  testlerde var.
- RAM değerleri harness süreçlerinin Windows private commit sayacıdır.

## Açık işler

1. Kodlayıcıda blok başına toplu yazım; ingest maliyetini tekrar ölçmek.
2. Karışık sürüm testleri: SEG05 dizinli bir veritabanında bayrak açıkken
   ingest ve merge.
3. Varsayılana alma kararı.
