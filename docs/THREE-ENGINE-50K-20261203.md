# Siftwake, Tantivy ve SQLite FTS5 — 50k, 3 Aralık

Önceki: [THREE-ENGINE-50K-20261201.md](THREE-ENGINE-50K-20261201.md). Arada:
sıcak okuyucular eşlenmiş görünümden okuyor
([MMAP-READS-50K-20261202.md](MMAP-READS-50K-20261202.md)).
Siftwake `0d15002` (motor kodu `2629e65` ile aynı), Tantivy 0.27.0, SQLite FTS5.
0.3.0 release'inin sayıları bu ölçümden.

## Düzenek

- 28 Kasım betiği ve analizi; tek fark: Tantivy kolu kendi ikilisinden koşuyor
  ([`three-engine-20261203/run.ps1`](benchmarks/three-engine-20261203/run.ps1),
  `-TantivyBinary`).
  - Bu ikili aynı kaynaktan, `lz4_flex`'in `safe-encode` ve `safe-decode`
    özellikleri kapalı derlendi. Tantivy kendi ayarıyla koşuyor.
  - 1 Aralık'ta Cargo özellik birleşimi yüzünden Tantivy güvenli çözücüyle
    koşuyordu ([SEARCH-REGRESSION-50K-20261202.md](SEARCH-REGRESSION-50K-20261202.md)).
  - Siftwake ve SQLite kolları güvenli özelliklerle derlenen normal ikiliden.
- Corpus: denetlenmiş cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA
  `881756DA…CF12`), özgün gövdeler, commit başına 500 belge.
- Motor başına iki blok; ikinci blokta motor sırası ters. Her blokta:
  - seed ve doğrulama;
  - 6 sıcak açılış ve boşta bellek;
  - 41 sorguluk matris (12 örnek);
  - 2–32 MiB'lık büyük belgeler ve bakımı;
  - büyük belgelerle tekrar matris;
  - 24 tekil commit'lik görünürlük testi.
- Her motorun her sayfası bağımsız modelle karşılaştırıldı; fark çıkmadı.
- Tantivy bir kez seed'de, iki kez görünürlük testinde Windows "Access is
  denied" ile düştü; betik yeniden denedi (`prefix/retries.log`). Daha önce de
  görülen düzenek sorunu.
- Loglar, tablolar: [three-engine-20261203](benchmarks/three-engine-20261203/)
  (`prefix/`, `word/`; her birinde `summary.txt`, `table.txt`).

## Önek eşleşmesi (Siftwake varsayılanı)

Aralıklar iki bloğu gösteriyor. Kalın: en iyi.

| Ölçüm | Siftwake | Siftwake + hafif WAL | Tantivy | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| Yükleme + bakım | **10,3–11,8 s** | 11,8–12,0 s | 11,9–13,0 s | 14,0–14,4 s |
| Yazma kısmı | **6,5–7,8 s** | 7,8–7,9 s | 11,8–13,0 s | 12,9–13,4 s |
| Yükleme CPU | 17,6–19,8 s | 19,8–20,2 s | 21,3–22,3 s | **13,2–13,5 s** |
| Yükleme tepe private commit | 23,2–24,1 MiB | 23,6–24,2 MiB | 44,9–46,8 MiB | **17,8 MiB** |
| Disk | 169,6 MB | 169,6 MB | **127,6–128,4 MB** | 223,3 MB |
| Commit p50 | **66–76 ms** | 77–79 ms | 117–124 ms | 119–123 ms |
| Açılış p50 | 2,9 ms | 3,3 ms | 4,0 ms | **1,7 ms** |
| Açılış → ilk sonuç p50 | **5,4 ms** | 5,9 ms | 6,4 ms | 5,5 ms |
| Boşta | 1,2 MiB | 1,1 MiB | 1,1 MiB | **0,8 MiB** |
| 41 sorgu, ilk sayfa (medyanlar toplamı) | **19,6 ms** | 20,5 ms | 33,4 ms | 65,8 ms |
| Tam sayım + 50 belge | **23,1 ms** | 24,2 ms | 37,8 ms | 100,0 ms |
| Büyük belgelerle ilk sayfa | 257,2 ms | **253,8 ms** | 967,1 ms | 1.182,0 ms |
| 32 MiB commit | **494–587 ms** | 1.062–1.118 ms | 882–892 ms | 1.147–1.215 ms |
| Büyük belgelerden sonra bakım | 983–1.015 ms | 1.049–1.065 ms | **4,4–4,7 ms** | 745–777 ms |
| Büyük belgelerden sonra disk | 223,4 MB | 223,4 MB | **155,5–156,1 MB** | 268,8 MB |
| Tekil güncelleme görünür, p50 | 26,6 ms | 2,4 ms | 44,7 ms | **2,3 ms** |

- İlk sayfada 41 sorgunun 40'ında Siftwake en hızlı; Tantivy'nin önde olduğu
  tek sorguda fark 0,02 ms.
- Tantivy'ye oran ilk sayfada 0,59 (1 Aralık 0,76; Tantivy o gün güvenli
  çözücüyle koşuyordu).

## Kelime eşleşmesi

| Ölçüm | Siftwake | Tantivy | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| Yükleme + bakım | **8,9–10,1 s** | 12,1–15,1 s | 13,3–14,8 s |
| Yükleme tepe private commit | 23,4–23,6 MiB | 42,9–43,8 MiB | **17,8 MiB** |
| Açılış → ilk sonuç p50 | 5,3 ms | 7,0 ms | **3,7 ms** |
| 41 sorgu, ilk sayfa | **16,6 ms** | 30,0 ms | 35,2 ms |
| Tam sayım + 50 belge | **18,2 ms** | 33,5 ms | 41,0 ms |
| Büyük belgelerle ilk sayfa | **264,2 ms** | 964,9 ms | 1.129,8 ms |
| Büyük belgelerden sonra bakım | 988–1.061 ms | **4,2–4,5 ms** | 733–748 ms |
| Tekil güncelleme görünür, p50 | 32,6 ms | 45,9 ms | **2,2 ms** |

- İlk sayfada 40/41 sorguda en hızlı; geri olunan tek sorguda fark 0,01 ms.

## 1 Aralık'a göre

| | 1 Aralık | 3 Aralık |
| --- | ---: | ---: |
| Önek, ilk sayfa | 28,2 ms | **19,6 ms** |
| Kelime, ilk sayfa | 26,0 ms | **16,6 ms** |
| Önek, büyük belgelerle | 350,5 ms | **257,2 ms** |
| Önek, Tantivy'nin önde olduğu sorgu | 7/41 | 1/41 |
| Açılış → ilk sonuç (önek) | 5,3 ms | 5,4 ms |

- Kazanç eşlenmiş okumadan. Yazma, disk, bakım ve görünürlük aynı düzeyde.
- Tantivy'nin ilk sayfası 37,0 → 33,4 ms (kendi çözücüsü ve oturum farkı;
  ayrı ölçümde çözücünün payı %3'tü).

## Matristen sonra bellek

Bench aracı matristen sonra süreci ölçüyor (`matrix-memory`): corpus
okuyucusu ve oracle dahil, motorun payı ayrılmadı. Büyük belgelerden sonra
harness 2–32 MiB'lık belgeleri ve modelini tuttuğu için değerler ~940 MiB;
motorlar arası fark orada görünmüyor.

| | Siftwake | Tantivy | SQLite |
| --- | ---: | ---: | ---: |
| Private commit, önek | 47,7–47,8 MiB | 53,6 MiB | 48,7–49,0 MiB |
| Working set, önek | 77,0–77,2 MiB | 76,5–76,9 MiB | 53,0–53,2 MiB |
| Private commit, kelime | 45,4–45,6 MiB | 52,9 MiB | 46,8–47,1 MiB |

- Working set'teki fark eşlenmiş dosya sayfaları (temiz, dosya destekli).

## Geride kalanlar

- **Büyük belgelerden sonra bakım:** ~1 s, Tantivy 4–5 ms.
- **Disk:** Tantivy'nin 1,33 katı
  ([döküm](DISK-BREAKDOWN-50K-20261202.md)).
- **Görünürlük:** 27–33 ms, SQLite 2,2–2,3 ms (hafif WAL ile 2,4 ms).
- **Yükleme belleği ve açılış:** SQLite daha düşük (17,8 / 23–24 MiB;
  1,7 / 2,9 ms).

## Ölçülmeyenler

- soğuk cache; eşzamanlı yük; Linux (eşlenmiş okuma yalnız Windows'ta);
  50k üstü; alt dize eşleşmesi.
