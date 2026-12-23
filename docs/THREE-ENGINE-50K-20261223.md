# Siftwake 0.3.6, Tantivy ve SQLite FTS5: hız ve RAM, 50k — 23 Aralık

0.3.6 için README tablosunun yeniden ölçümü. Önceki:
[THREE-ENGINE-50K-20261218.md](THREE-ENGINE-50K-20261218.md) (0.3.3).

## Düzenek

- Makine: Azure, Windows Server 2022, Xeon Platinum 8573C, 4 mantıksal
  işlemci, 16 GB. Önceki oturumlar başka bir PC'deydi; **süreler onlarla
  kıyaslanamaz**, yalnız aynı oturumdaki motorlar kıyaslanır.
- Betik: 18 Aralık'takinin kopyası
  ([`run.ps1`](benchmarks/three-engine-20261223/run.ps1)); yollar değişti,
  Windows PowerShell 5 için iki satır düzeltildi (çıkış kodu, boş argüman).
- İkililer `v0.3.6` etiketinden makinede derlendi. Tantivy kolunda `lz4_flex`
  `safe-encode`/`safe-decode` kapalı.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA `881756DA…CF12`),
  commit başına 500 belge, sıcak cache.
- Motor başına iki blok, ikincide sıra ters. Her sayfa bağımsız modelle
  karşılaştırıldı; fark yok. Yeniden deneme olmadı.
- Betik ilk iki denemede 1. blokta durdu (yukarıdaki iki satır). O koşuların
  verisi kullanılmadı.

## Sonuç

| Measurement (prefix matching) | Siftwake 0.3.6 | Siftwake + light WAL | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 23.5 (26.6) ms | 23.7 (27.0) ms | 47.2 (57.9) ms | 78.7 (97.1) ms |
| 41 queries, exact count, sum of medians | 27.9 ms | 28.2 ms | 51.6 ms | 117.1 ms |
| Word matching, first page / exact | 18.5 / 20.5 ms | — | 39.2 / 42.4 ms | 39.9 / 46.6 ms |
| With large documents, first page | 461.2 ms | 464.8 ms | 1,549.4 ms | 1,366.5 ms |
| Ingest + maintenance | 15.3–15.8 s | 15.2–15.5 s | 19.3–20.2 s | 20.3–20.9 s |
| Commit of 500 documents, p50 | 107–110 ms | 105–122 ms | 182–192 ms | 175–176 ms |
| Retained disk | 134.0 MB | 133.5–134.0 MB | 128.4 MB | 223.3 MB |
| Ingest peak private commit | 24.1–24.3 MiB | 23.4–25.0 MiB | 41.3–42.3 MiB | 17.7 MiB |
| Idle private commit | 1.0 MiB | 1.0–1.1 MiB | 1.0 MiB | 0.7 MiB |
| Reader ready to first result, p50 / p95 | 5.5 / 6.5 ms | 5.7 / 7.1 ms | 5.8 / 6.1 ms | 5.7 / 7.4 ms |
| Single update until visible, p50 / p95 | 59.9 / 101.7 ms | 6.4 / 10.2 ms | 112.8 / 237.7 ms | 5.2 / 14.0 ms |
| 32 MiB document: engine peak share | 18.2–18.6 MiB | 64.1–65.1 MiB | 250.0–250.5 MiB | 141.4 MiB |
| Maintenance after large documents | 978–979 ms | 1,001–1,004 ms | 3.9–4.0 ms | 1,155–1,205 ms |
| Maintenance after large documents: peak private | 6.0 MiB | 5.6 MiB | 3.4–3.5 MiB | 3.4 MiB |

Bellek private commit'tir (toplam proses belleği değil; harness payı dahil).
41 sorgudan sonra: Siftwake 47,5–47,6, Tantivy 53,4–53,5, SQLite 48,9–49,3
MiB. 8 MiB commit, motor payı: 10,3 / 77,2–77,3 / 45,4–45,8 MiB.

- Siftwake 41/41 önek ve 41/41 kelime sorgusunda en hızlı ilk sayfa
  ("İnternetten hazinem" Tantivy ile neredeyse eşit).
- Geride: tek belgenin görünür olması (SQLite 5,2 ms, Siftwake 59,9; hafif WAL
  ile 6,4), büyük belge sonrası bakım ve disk (Tantivy), yükleme tepe belleği
  (SQLite).

## Ölçülmeyenler

Soğuk cache, eşzamanlı yük, alt dize kıyası. C ABI bu koşuda yok.
