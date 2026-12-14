# Siftwake 0.3.2, Tantivy ve SQLite FTS5: hız ve RAM, 50k — 15 Aralık

0.3.2 sürümü için README tablosunun yeniden ölçümü. Önceki:
[THREE-ENGINE-RAM-50K-20261203.md](THREE-ENGINE-RAM-50K-20261203.md) (0.3.0).

## Düzenek

- Betik: 3 Aralık betiğinin değişmemiş kopyası
  ([`three-engine-20261215/run.ps1`](benchmarks/three-engine-20261215/run.ps1)).
  Analiz: aynı `analyze.mjs`, `table.mjs`, `ram.mjs`; sorgu başına tablo için
  yeni `perquery.mjs`.
- İkililer, `c7862bd` kaynağından:
  - Siftwake ve SQLite kolu: normal bench ikilisi (`lz4_flex` güvenli
    özelliklerle).
  - Tantivy kolu: aynı kaynak, `lz4_flex` `safe-encode`/`safe-decode`
    kapalı; Tantivy kendi ayarıyla. Derleme sonrası `Cargo.toml`
    dosyaları geri alındı.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA `881756DA…CF12`),
  özgün gövdeler, commit başına 500 belge, sıcak cache.
- Motor başına iki blok, ikincide sıra ters. Önek turunda light WAL kolu da
  var. Her blokta: seed + doğrulama, 6 sıcak açılış, boşta bellek, 41 sorguluk
  matris (12 örnek), 2/8/32 MiB belgeler + bakım, büyük belgelerle matris,
  24 tekil commit'lik görünürlük.
- Her motorun her sayfası bağımsız modelle karşılaştırıldı; fark yok. Tantivy
  bu koşuda "Access is denied" ile hiç düşmedi.
- Loglar: `prefix/`, `word/`; her birinde `summary.txt`, `table.txt`,
  `ram.txt`, `per-query.txt`. Veritabanı kopyası tutulmadı.

## Sonuç

| | Siftwake 0.3.2 | Light WAL | Tantivy | SQLite |
| --- | ---: | ---: | ---: | ---: |
| Önek, ilk sayfa, medyan toplamı (p95) | **28,3 (43,0) ms** | 26,7 (39,3) | 52,4 (71,8) | 86,9 (117,5) |
| Önek, kesin sayım | **33,9 ms** | 31,5 | 57,2 | 131,2 |
| Kelime, ilk sayfa / kesin sayım | **20,8 / 22,8 ms** | — | 42,1 / 47,6 | 40,7 / 46,8 |
| Büyük belgeler sonuçta, ilk sayfa | **306 ms** | 268 | 1.081 | 1.238 |
| Yükleme + bakım (4 koşu) | 12,0–13,6 s | 12,1–12,4 | 12,8–13,4 | 10,8–15,7 |
| Commit p50 | **72–86 ms** | 74–77 | 123–129 | 89–136 |
| Disk | 134,0 MB | 134,0 | **127,6–128,4** | 223,3 |
| Açılış → ilk sonuç p50 | 7,8–8,6 ms | 8,7 | 12,1 | **4,0–7,5** |
| Tek güncelleme görünür p50 | 27,7–30,4 ms | 2,4 | 43,3–47,4 | **2,2–2,7** |
| Büyük belgelerden sonra bakım | 1.356–1.465 ms | 1.360–1.395 | **7,8–8,1** | 681–1.037 |

Bellek, private commit (toplam proses belleği değil; harness payı dahil), MiB:

| | Siftwake | Light WAL | Tantivy | SQLite |
| --- | ---: | ---: | ---: | ---: |
| 50k yükleme + bakım tepesi | 22,0–25,2 | 22,6–23,9 | 45,8–48,1 | **17,8–17,9** |
| Boşta | 1,2–1,4 | 1,3 | 1,0 | **0,8** |
| 41 sorgudan sonra | **45,9–47,9** | 47,8 | 52,3–53,1 | 47,0–48,9 |
| 8 MiB commit, motor payı | **10,5–10,7** | 16,7 | 77,1–78,2 | 45,7–45,8 |
| 32 MiB commit, motor payı | **17,7–18,6** | 64,6–64,8 | 250,0–250,2 | 140,9–141,4 |
| Büyük belgelerden sonra bakım tepesi | 5,1–5,3 | 5,3 | 3,5 | **3,4–3,5** |

- Siftwake 41/41 önek ve 41/41 kelime sorgusunda en hızlı ilk sayfa.
- **Makine bu oturumda yavaş:** üç motor da 3 Aralık'a göre 1,1–1,5× yavaş
  (önek ilk sayfa Siftwake 19,4 → 28,3, Tantivy 34,6 → 52,4, SQLite 64,9 →
  86,9 ms). Oranlar korunmuş: Tantivy/Siftwake 1,78 → 1,85. Motorlar aynı
  oturum içinde karşılaştırılmalı.
- 0.3.0'a göre: disk 169,6 → 134,0 MB; 32 MiB commit payı 33,0 → 18 MiB;
  büyük belgelerden sonra bakım tepesi 66,5 → 5,3 MiB (34,8 MiB 0.3.0
  düzeltmesinden sonra).
- Açılış → ilk sonuçta SQLite bu koşuda önde (0.3.0 koşusunda 5,3 / 5,5 ms
  ile Siftwake öndeydi). Ayrıca incelenmedi.
- Büyük belgelerden sonra bakım 984–1.011 → 1.356–1.465 ms. Makine
  yavaşlığından fazla (×1,4); sözlüklü yeniden yazım payı olası, ayrıca
  ölçülmedi.
- Light WAL kolunda 32 MiB commit payı hâlâ 65 MiB: parçalı büyük belge yolu
  WAL katmanını kapsamıyor.
- SQLite kelime turunda iki blok arasında yükleme 15,7 / 10,8 s; gürültü.

## Ölçülmeyenler

Soğuk cache, eşzamanlı yük, Linux, 50k üstü, bu oturumda alt dize kıyası
(Tantivy trigram şemasıyla son kıyas 0.3.1: [CAPI-50K-20261205.md](CAPI-50K-20261205.md)).
C ABI bu koşuda yok; C ABI ölçümleri:
[WORD-BLOCKS-50K-20261214.md](WORD-BLOCKS-50K-20261214.md).
