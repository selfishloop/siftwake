# SEG06 varsayılan — 8 kol, 50k ingest + 41 sorgu

21 Kasım. `experimental-compressed-postings` varsayılan özelliklere alındı
(kullanıcı onayı). Bu ölçüm, yeni varsayılanı bayraksız derlemeyle
karşılaştırıyor. İki ikili de `27d26f8` kodundan derlendi:

- **SEG05:** `--no-default-features --features bounded-engine,experimental-sealed-open`.
- **SEG06:** yeni varsayılanla aynı özellikler.

Her kolda iki adım:

1. Boş geçici klasöre 50k akışlı ingest (500 belge/commit, `maintain_idle`).
2. Aynı veritabanında 41 katalog sorgusu, 8 tur, ilk sayfa ve exact.

Kollar ABBA + BAAB; klasör her koldan sonra silindi. Değerler 4 kolun
medyanı.

Önceki adımlar:

- [Testler, sürüm ve geri dönüş](COMPRESSED-POSTINGS-TESTS-20261121.md)
- [SEG05 ve blok yazımlı SEG06, yalnız ingest](COMPRESSED-POSTINGS-SEG05-VS-BLOCKWRITE-50K-20261121.md)

## Sonuç

| Ölçüm | SEG05 | SEG06 |
| --- | ---: | ---: |
| **Disk** | 308,34 MB | **229,50 MB** (−%25,6) |
| İndeks (`.idx`) | 133,34 MB | **54,51 MB** (−%59,1) |
| Toplam ingest | 16,53 s | 16,76 s (+%1,4) |
| Yazma, 100 commit | 12,90 s | 12,86 s |
| Bakım | 3,63 s | 3,90 s (+%7) |
| Süreç CPU | 20,82 s | 20,78 s |
| Commit p50 / p95 / max | 126 / 144 / 257 ms | 126 / 141 / 252 ms |
| Tepe private commit, ingest (OS, süreç ömrü) | 17,79 MiB | 17,78 MiB |
| Tepe private commit, 41 sorgu (OS) | 10,05 MiB | 10,10 MiB |
| Açılış / açılış + ilk sorgu | 7,3 / 28,8 ms | 7,2 / 28,1 ms |
| Nadir AND ilk 50 | 72,8 ms | 77,7 ms (+%7) |

**Yan yana çiftler,** SEG06 − SEG05:

| Çift | Toplam | CPU | Commit p95 |
| --- | ---: | ---: | ---: |
| 1 | −1.323 ms | −1.047 ms | −20 ms |
| 2 | +186 ms | +250 ms | −2 ms |
| 3 | **+3.023 ms** | **+4.266 ms** | +30 ms |
| 4 | +107 ms | −141 ms | −2 ms |

Üçüncü çiftteki SEG06 kolu (blok 4) bütün ölçümlerde ötekilerden yavaş; CPU'su
da 25,2 s'ye çıktı (öteki yedi kol 20,6–21,6 s). İş miktarı aynı olduğu
için bunu makinenin o anki durumuna bağlıyorum. Medyanlar bu koldan
etkilenmiyor. Bakımdaki +%7 de büyük ölçüde bu koldan geliyor; öteki üç SEG06
kolu 3,68–3,95 s.

**41 sorgu** (her vaka için kol başına 8 turun p95'i, sonra 4 kolun medyanı):

| | SEG05 | SEG06 |
| --- | ---: | ---: |
| İlk sayfa p95 toplamı | 880,5 ms | 891,3 ms (+%1,2) |
| Exact p95 toplamı | 5.915,8 ms | 6.002,9 ms (+%1,5) |
| SEG06'nın daha hızlı olduğu vaka | — | ilk sayfa 17/41, exact 7/41 |
| 1,2× ve 1 ms'den fazla yavaşlayan vaka | — | **0** |

- **Sonuçlar:** sekiz kolun hepsinde 41 vakanın ilk sayfa ve exact özetleri
  aynı.
- **En büyük exact farkları:**

  | Vaka | SEG05 | SEG06 | Fark |
  | --- | ---: | ---: | ---: |
  | `kendisine çıkacağını` | 146,1 ms | 157,4 ms | +%8 |
  | `çalışmalarıyla` | 210,9 ms | 218,3 ms | +%4 |
  | `ilçesine köyleri` | 57,9 ms | 63,0 ms | +%9 |

[Ham ingest](benchmarks/compressed-postings-default-50k-20261121/ingest.jsonl) ·
[Ham sorgular](benchmarks/compressed-postings-default-50k-20261121/queries.jsonl) ·
[Vaka başı p95](benchmarks/compressed-postings-default-50k-20261121/per-case-p95.json) ·
[Koşu kimliği](benchmarks/compressed-postings-default-50k-20261121/status.json) ·
[Script](benchmarks/compressed-postings-default-50k-20261121/run.ps1) ·
[Analiz](benchmarks/compressed-postings-default-50k-20261121/analyze.ps1)

## Değerlendirme

- **Disk:** indeks %59, toplam %26 küçük. Tantivy (16 Kasım, 137,8 MB) ile
  fark 2,24× → 1,67×.
- **Ingest:** yazma süresi, CPU, commit gecikmesi ve RAM aynı. Toplam
  süredeki +%1,4 bir yavaş koldan geliyor.
- **Sorgu:** toplamlarda +%1–1,5. Nadir AND ve bazı exact vakaları +%5–9.
  Eşiği aşan vaka yok. Exact'te SEG06 41 vakanın yalnız 7'sinde hızlı;
  küçük ama tutarlı bir okuma bedeli var. Bunun kaynağı uzun listelerin
  çözülmesi.
- **Önceki ölçümle tutarlı:** ilk 8 kollu ölçümde ilk sayfa +%0,8, exact
  +%3 idi.

## Ölçüm sınırları

- Sıcak cache; soğuk açılış ölçülmedi.
- Sözlük ve sıralama kapalı.
- 4R, churn ve küçük commit yükü ölçülmedi.
- Geri dönüş yalnız bu kodun bayraksız derlemesiyle test edildi; daha önce
  yayımlanmış bir sürümle denenmedi.
- RAM değerleri harness süreçlerinin Windows private commit sayacı.
