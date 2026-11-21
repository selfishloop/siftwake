# FDB ve Tantivy, 50 bin belge — 21 Kasım

Yeni varsayılan profille ikinci tam kıyas:

- mühürlü açılış;
- SEG06 posting;
- sözlük ve sıralama.

Yöntem [16 Kasım kıyası](TANTIVY-COMPARISON-50K-20261116.md) ile aynı: aynı
düzenek, corpus, 41 sorgu ve oracle; Tantivy 0.27.0.

**Özet:**

- **Sorgular:** FDB p95'te ilk sayfada 40/41, exact'te 41/41 vakada daha hızlı.
  Ölçülen sorgu turu Tantivy'den 12 kat kısa.
- **RAM:** ingest tepesi Tantivy'nin yarısı.
- **Tantivy önde:** ingest süresi (1,4×), disk (2,2×), açılış ve ilk sonuç
  (3,3×).
- **16 Kasım'a göre FDB:**
  - ingest 2× hızlı;
  - açılış 8× hızlı;
  - sorgu turu 5× kısa.

## Sonuç

İki blok; değerler blok A / blok B.

| Ölçüm | FDB 21 Kasım | FDB 16 Kasım | Tantivy 21 Kasım |
| --- | ---: | ---: | ---: |
| **50k ingest + bakım** | **20,25 / 20,52 s** | 46,43 / 39,61 s | 14,27 / 14,96 s |
| Yazma (100 commit) | 13,04 / 13,15 s | 40,37 / 34,47 s | 14,27 / 14,96 s |
| Sözlük + sıralama kurulumu | 3,90 / 3,82 s | — | — |
| Süreç CPU | 29,91 / 29,78 s | 47,22 / 39,42 s | 19,05 / 20,52 s |
| Commit p50 / p95 | 125 / 148 ms; 126 / 144 ms | 296 / 1.163 ms; 251 / 980 ms | 138 / 164 ms; 146 / 196 ms |
| **Disk** | **300,85 MB** | 300,84 MB | 137,82 MB |
| Run / segment | 3 | 3 | 9 |
| **Ingest tepe private commit** | **18,50 / 19,46 MiB** | 17,86 / 17,85 MiB | 38,29 / 37,79 MiB |
| Ingest tepe working set | 22,11 / 23,30 MiB | 27,84 / 21,93 MiB | 73,43 / 82,75 MiB |
| Boşta private commit / working set | 2,32 / 6,33 MiB | 2,38 / 7,18 MiB | 1,03 / 5,03 MiB |
| **Okuyucu hazır, p50 / p95** | **24,25 / 26,32 ms** | 203,69 / 215,44 ms | 3,81 / 4,15 ms |
| Açılıştan ilk sonuca, p50 / p95 | 28,20 / 30,49 ms | 206,20 / 217,93 ms | 8,52 / 8,80 ms |
| İlk çağrıda yalnız sorgu, p50 / p95 | 3,93 / 4,34 ms | 2,51 / 4,82 ms | 4,60 / 4,84 ms |
| **82 sorguluk tur, süre p50 / p95** | **1,35 / 1,41 s** | 6,74 / 7,17 s | 16,81 / 17,19 s |
| Aynı turun CPU'su, p50 / p95 | 1,50 / 1,58 s | 7,53 / 8,17 s | 16,73 / 17,05 s |
| Tekli güncelleme commit, p50 / p95 / max (`n=48`) | 40,2 / 53,6 / 57,0 ms | 54,2 / 142,1 / 156,3 ms | 41,8 / 63,5 / 85,7 ms |
| Güncellemeden ilk doğru sonuca, p50 / p95 / max | 41,0 / 55,2 / 58,3 ms | 55,2 / 143,2 / 157,3 ms | 47,2 / 70,6 / 103,2 ms |

**41 sorgu,** her vaka için motor başına 24 örneğin p95'i (ms):

| Sorgu | FDB ilk 50 | Tantivy ilk 50 | FDB exact | Tantivy exact |
| --- | ---: | ---: | ---: | ---: |
| `olduğu` | 1,76 | 4,09 | **2,94** (16 Kasım: 223,36) | 601,70 |
| `üreticisi` | 1,46 | 35,97 | 1,20 (152,53) | 277,68 |
| `kendisine çıkacağını` | 2,82 | 297,20 | 3,02 (147,79) | 256,60 |
| `ve` | 0,64 | 2,47 | 189,92 (193,63) | 1.021,93 |
| `if` | 1,33 | 3,37 | 421,12 (423,37) | 938,50 |
| `zx` | 110,95 | 997,33 | 209,84 (218,13) | 960,96 |
| `qzxkvwnever` | 0,10 | 0,09 | 0,02 | 0,09 |
| **41 vakanın p95 toplamı** | **177,0** (16 Kasım: 924,0) | 2.951,9 | **1.249,0** (16 Kasım: 6.242,6) | 14.413,1 |
| FDB'nin daha hızlı olduğu vaka | **40/41** | | **41/41** | |

**Doğruluk:** her örnek, sonuç sayfası oracle'la birebir aynı değilse ölçümü
durduruyor. Her iki motorda dört kolun tamamında bütün 50.000 belge ve sorgu
sonuçları oracle'a karşı doğrulandı.

[41 sorgunun tamamı](benchmarks/tantivy-comparison-50k-20261121/query-matrix.md) ·
[Ham özet](benchmarks/tantivy-comparison-50k-20261121/summary.json) ·
[Karşılaştırma script'i](benchmarks/tantivy-comparison-50k-20261121/compare.mjs)

## Değerlendirme

- **Sorgu: FDB açık ara önde.**
  - Sözlük kelime aramalarında exact sayımı tarama olmadan veriyor:
    `olduğu` exact 223 → 2,9 ms.
  - 41 vakanın exact p95 toplamı 6,2 s'den 1,25 s'ye indi (Tantivy 14,4 s).
  - Kalan pahalı vakalar sözlüğe girmeyen kısa terimler: `ve`, `if`, `id`
    exact 190–420 ms ve `zx` 110 / 210 ms. Bunlarda da FDB Tantivy'nin 2–9 kat
    önünde.
- **Ingest: Tantivy önde, fark kapandı.**
  - Yazma süresi artık Tantivy'den kısa: 13,1 s, Tantivy 14,3–15,0 s.
  - Fark bakımda: merge, bütünlük kontrolü, mühür ve 3,9 s sözlük/sıralama.
  - Commit p95 Tantivy'den düşük.
  - CPU 1,5 kat fazla.
- **Disk: Tantivy önde, 2,2×.**
  - SEG06 indeksi 79 MB küçülttü, ama sözlük ve sıralama dosyaları
    yaklaşık 71 MB ekledi. Toplam 16 Kasım'la neredeyse aynı (300,85 MB).
    Bu dağılım, aynı commit'te sözlüksüz SEG06'nın 229,50 MB yazmasından
    çıkarıldı; bu koşuda dosya türüne göre ayrılmadı.
  - Kalan farkın büyük kısmı sıkıştırmasız kaynak (172 MB). Tantivy saklanan
    içeriği LZ4 ile sıkıştırıyor.
- **RAM: FDB önde.** Ingest tepe private commit 18,5–19,5 MiB, Tantivy
  37,8–38,3 MiB. Sözlükle +0,6–1,6 MiB arttı. Boşta Tantivy 1,3 MiB az.
- **Açılış: Tantivy önde, 3,3×.** Mühürlü açılış 204 ms'yi 24 ms'ye indirdi.
  Tantivy 3,8 ms.
- **Güncelleme görünürlüğü: FDB önde.** p95 55 ms, Tantivy 71 ms.

## Kesintiler

Tantivy tarafında Windows OS 5 (`Access is denied`) hatası:

- **Seed denemeleri:** 10 denemenin 2'si tamamlandı.
  - İlk koşu, blok 0: 2 hata.
  - İkinci koşu, blok 0: ilk denemede tamam.
  - İkinci koşu, blok 1: 6 hata; devam koşusunda tamam.
- **Hatanın görüldüğü yer:** her seferinde yeni bir segment dosyası (`.fast`,
  `.pos`, `.fieldnorm`, `.store.temp`) yazmak için açılırken, birkaç bin
  belgeden sonra.
- **Görünürlük:** blok 1'in ilk denemesi aynı hatayla durdu, ikinci deneme
  tamamlandı.
- **Kaynak:** 16 Kasım'da da aynı hata vardı (6 seed'in 2'si). Hatayı hangi
  Windows bileşeninin verdiği bilinmiyor.
  - FDB'de buna benzer bir şey var: yeni yazılıp kapatılan dosyanın
    açılışı bekletiliyor. Spill yeniden kurulumunda 130 ms bekleme
    görüldü ve bugün düzeltildi.
  - FDB'de hata oluşmadı.
- **Etkisi:** başarısız denemeler süre tablosuna girmedi. Her deneme boş
  slottan başladı.

**Koşu adımları:**

1. İlk koşu blok 0'ın Tantivy seed'inde durdu. Logları ayrı klasörde.
2. İkinci koşu blok 0'ı tamamladı, blok 1 Tantivy seed'inde durdu.
3. `-ResumeSecondSeed` blok 1 Tantivy'yi tamamladı, görünürlükte durdu.
4. [`finish.ps1`](benchmarks/tantivy-comparison-50k-20261121/finish.ps1) aynı
   ikiliyle blok 1 Tantivy görünürlüğünü ve FDB blok 1'in bütün adımlarını
   `run.ps1` ile aynı sırada koştu.

[İlk koşu](benchmarks/tantivy-comparison-50k-20261121-attempt1/) ·
[Hata logları](benchmarks/tantivy-comparison-50k-20261121/) ·
[Kapanış kaydı](benchmarks/tantivy-comparison-50k-20261121/complete.json)

## Yöntem ve sınırlar

- **Sürümler:** motor `311e2a2` (yeni varsayılan profil), düzenek `2df025e`.
  `run.ps1` yeniden deneme eklemesi ve `finish.ps1` commit'lenmemiş, bu
  raporla birlikte geliyor.
- **Corpus:** SHA `881756DA…CF12`, koşu sonunda değişmedi.
- **Sıra:** FDB → Tantivy → Tantivy → FDB. Blok 1'de FDB, Tantivy'nin
  tekrarlanan seed'lerinden sonra koştu.
- **FDB seed:**
  - `commit_streamed`, 500 belge/commit;
  - `maintain_idle()` ve `wait_for_derived_indexes()`, ikisi de bakım
    süresinde.
- **Tantivy seed:** 1 indeksleme işçisi, 32 MB arena,
  `wait_merging_threads()`.
- **Açılış:** FDB normal açılış, yani mühürlü açılış. 16 Kasım'da strict
  açılıştı.
- **Gecikme istatistiği:** p50 / p95 en yakın sıra. Açılış örneği `n=12`,
  yani p95 maksimum.
- **RAM:** Windows süreç sayaçları. Motorun tahsis sayacı veya makinenin
  toplam RAM'i değil.
- **Ölçülmedi:** sıcak cache dışı (gerçek soğuk) açılış, uzun churn ve
  eşzamanlı yazma altında sorgu.
- **Çalışma alanı:** geçici FDB klasörü kaldırıldı. Tantivy slotunda son
  indeks (137,07 MB) tutuluyor; 16 Kasım koşusundan kalan indeks bu koşudan
  önce silindi.
