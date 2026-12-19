# Siftwake 0.3.3, Tantivy ve SQLite FTS5: hız ve RAM, 50k — 18 Aralık

0.3.3 için README tablosunun yeniden ölçümü. Önceki:
[THREE-ENGINE-50K-20261215.md](THREE-ENGINE-50K-20261215.md) (0.3.2).

## Düzenek

- Betik ve analiz: 15 Aralık'takilerin değişmemiş kopyası
  ([`three-engine-20261218/run.ps1`](benchmarks/three-engine-20261218/run.ps1)).
- İkililer: motor kaynağı `651764f`, sürüm numarası 0.3.3.
  - Siftwake ve SQLite kolu: normal bench ikilisi (`06715201…`).
  - Tantivy kolu: aynı kaynak, `lz4_flex` `safe-encode`/`safe-decode`
    kapalı (`AC04456A…`); depo dışında bir kopyada derlendi.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA `881756DA…CF12`),
  özgün gövdeler, commit başına 500 belge, sıcak cache.
- Motor başına iki blok, ikincide sıra ters; önek turunda light WAL kolu da
  var. Her motorun her sayfası bağımsız modelle karşılaştırıldı; fark yok.
  Tantivy'de yeniden deneme olmadı.
- Loglar: `prefix/`, `word/`. Veritabanı kopyası tutulmadı.

## Sonuç

| Measurement (prefix matching) | Siftwake 0.3.3 | Siftwake + light WAL | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 19.5 (23.4) ms | 19.1 (22.2) ms | 36.4 (49.1) ms | 63.8 (72.9) ms |
| 41 queries, exact count, sum of medians | 23.0 ms | 22.6 ms | 41.4 ms | 97.6 ms |
| Word matching, first page / exact | 15.2 / 16.7 ms | — | 28.7 / 32.6 ms | 33.4 / 39.7 ms |
| With large documents, first page | 213.8 ms | 209.3 ms | 815.8 ms | 960.0 ms |
| Ingest + maintenance | 8.1–12.1 s | 8.2–8.3 s | 8.5–9.1 s | 10.4–10.5 s |
| Retained disk | 134.0 MB | 134.0 MB | 127.6–128.4 MB | 223.3 MB |
| Ingest peak private commit | 25.5–27.8 MiB | 26.0–27.8 MiB | 43.6–47.5 MiB | 17.9 MiB |
| Idle private commit | 1.3–1.4 MiB | 1.3–1.4 MiB | 1.1 MiB | 0.8 MiB |
| Reader ready to first result, p50 | 5.4–5.8 ms | 5.4 ms | 7.5–7.6 ms | 3.2–4.9 ms |
| Single update until visible, p50 / p95 | 17.4–18.7 / 25.7–27.1 ms | 1.5 / 3.2 ms | 34.4–35.9 / 55.2–56.5 ms | 1.6–2.0 / 5.4–8.0 ms |
| 32 MiB document: engine peak share | 17.7–18.9 MiB | 64.8–64.9 MiB | 250.0–250.3 MiB | 141.0–141.6 MiB |
| Maintenance after large documents | 762–793 ms | 758–764 ms | 5.0–5.5 ms | 680–687 ms |
| Maintenance after large documents: peak private | 6.0–6.2 MiB | 5.8–5.9 MiB | 3.5 MiB | 3.5 MiB |

Bellek private commit'tir (toplam proses belleği değil; harness payı dahil).
41 sorgudan sonra: Siftwake 46,1–48,1, Tantivy 52,5–54,2, SQLite 47,0–49,2
MiB. 8 MiB commit, motor payı: 10,3–10,6 / 77,0–77,7 / 45,5–45,9 MiB.

- Siftwake 41/41 önek ve 41/41 kelime sorgusunda en hızlı ilk sayfa.
- Üç motor da 15 Aralık oturumundan hızlı (önek ilk sayfa: Siftwake 28,3 →
  19,5, Tantivy 52,4 → 36,4, SQLite 86,9 → 63,8 ms). Fark çoğunlukla makine;
  Tantivy/Siftwake oranı 1,85 → 1,87, yani aynı.
- Yükleme tepesi 22,0–25,2 → 25,5–27,8 MiB: merge gram listelerini kopyalarken
  topluyor ([neden](RELEASE-CHECK-0.3.3-20261217.md)).
- Siftwake'in ilk yüklemesi 12,1 s, kalan üçü 8,1–8,5 s. Oturumun ilk koşusu;
  nedeni ayrıca incelenmedi.
- SQLite açılış → ilk sonuçta, boşta bellekte ve yükleme tepesinde önde;
  Tantivy diskte (%5) ve büyük belge sonrası bakımda önde.

## Ölçülmeyenler

Soğuk cache, Linux, 50k üstü, öbür motorlarla eşzamanlı yük ve alt dize
kıyası. C ABI bu koşuda yok.
