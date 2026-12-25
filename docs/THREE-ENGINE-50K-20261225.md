# Siftwake 0.4.0-beta.2, Tantivy ve SQLite FTS5: hız ve RAM, 50k — 25 Aralık

README tablosunun beta 2 ile yeniden ölçümü. Önceki:
[THREE-ENGINE-50K-20261223.md](THREE-ENGINE-50K-20261223.md) (0.3.6).

## Düzenek

- Makine: Azure, Windows Server 2022, 4 mantıksal işlemci, 16 GB; 23 Aralık'taki
  sanal makine. Motorlar yalnız aynı oturumda kıyaslanır.
- Betik 23 Aralık'takiyle aynı ([`run.ps1`](benchmarks/three-engine-20261225/run.ps1)).
- Kod: `f7954ccd` ve başarısız açılışta kilidi bırakan düzeltme (ölçülen yolda
  değişiklik yok). Tantivy kolunda `lz4_flex` `safe-encode`/`safe-decode` kapalı.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA `881756DA…CF12`),
  commit başına 500 belge, sıcak cache, sıralama anahtara göre (alaka değil).
- Motor başına iki blok, ikincide sıra ters. Her sayfa bağımsız modelle
  karşılaştırıldı; fark yok. Yeniden deneme olmadı.
- 0.4.0'da varsayılan hafif WAL. Betikte `fdb-layer` bu ayar, `fdb` ise doğrudan
  commit. README varsayılanı gösterir.

## Sonuç

| Measurement (prefix matching) | Siftwake, default (light WAL) | Siftwake, direct commits | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 20.7 (23.4) ms | 20.1 (22.1) ms | 47.8 (56.5) ms | 68.2 (80.6) ms |
| 41 queries, exact count, sum of medians | 22.1 ms | 21.8 ms | 50.1 ms | 104.0 ms |
| Word matching, first page / exact | — | 16.5 / 17.8 ms | 39.9 / 43.0 ms | 39.4 / 44.7 ms |
| With large documents, first page | 443.7 ms | 431.5 ms | 1,421.8 ms | 1,297.7 ms |
| Ingest + maintenance | 12.2–12.3 s | 12.0–12.4 s | 19.6 s | 19.4–19.7 s |
| Commit of 500 documents, p50 | 105–108 ms | 105 ms | 187–191 ms | 171 ms |
| Retained disk | 132.7–134.1 MB | 131.1–132.5 MB | 128.4 MB | 223.3 MB |
| Ingest peak private commit | 26.6–29.7 MiB | 27.9–28.9 MiB | 43.0–43.8 MiB | 17.7–17.8 MiB |
| Idle private commit | 1.2–1.3 MiB | 1.2 MiB | 1.0 MiB | 0.7 MiB |
| Open to first result, p50 / p95 | 6.4 / 8.2 ms | 6.3 / 6.8 ms | 5.7 / 7.1 ms | 5.3 / 7.1 ms |
| Single update until visible, p50 / p95 | 5.8 / 7.9 ms | 57.9 / 88.9 ms | 107.3 / 214.5 ms | 5.4 / 11.9 ms |
| 32 MiB document: engine peak share | 18.2–18.3 MiB | 19.2 MiB | 249.8–250.5 MiB | 141.3–142.0 MiB |
| Maintenance after large documents | 755–767 ms | 749–758 ms | 3.7–3.8 ms | 1,089–1,098 ms |
| Maintenance after large documents: peak private | 9.6 MiB | 9.6–9.9 MiB | 3.4–3.5 MiB | 3.4 MiB |

Bellek private commit'tir (toplam proses belleği değil; harness payı dahil).
41 sorgudan sonra: Siftwake 47,5–48,1, Tantivy 52,6–53,8, SQLite 48,7–49,1
MiB. 8 MiB commit, motor payı: 14,3–14,7 / 78,3–78,4 / 45,8–45,9 MiB.

- Siftwake 41/41 önek ve 41/41 kelime sorgusunda ilk sayfada en hızlı ya da
  en hızlıyla eşit (iki sorgu Tantivy ile iki basamakta eşit).
- 0.3.6'ya göre, aynı makine türünde iki ayrı gün: ilk sayfa 23,7 → 20,7 ms, yükleme
  15,2–15,5 → 12,2–12,3 s, 32 MiB belgede motor payı 64–65 → 18 MiB (hafif WAL).
  Kötüleşen: yükleme tepe belleği 23–25 → 27–30 MiB, büyük belge sonrası bakımın
  tepe belleği 5,6 → 9,6 MiB, boşta 1,0–1,1 → 1,2–1,3 MiB.
- Geride: büyük belge sonrası bakım ve disk (Tantivy), yükleme tepe belleği,
  açılış ve tek belgenin görünmesi (SQLite, az farkla).

## Ölçülmeyenler

Soğuk cache, eşzamanlı yük, alt dize kıyası, hafif WAL ile tam kelime. C ABI bu
koşuda yok; DLL ölçümü [sürüm notlarında](RELEASE-0.4.0-beta.2.md#c-abi).
