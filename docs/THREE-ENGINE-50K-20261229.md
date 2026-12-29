# Siftwake 0.4.1, Tantivy ve SQLite FTS5: hız ve RAM, 50k — 29 Aralık

README tablosunun 0.4.1 adayıyla yeniden ölçümü. Önceki:
[THREE-ENGINE-50K-20261227.md](THREE-ENGINE-50K-20261227.md) (0.4.0).

## Düzenek

- Makine: Azure, Windows Server 2022, 4 mantıksal işlemci, 16 GB; 27 Aralık'taki
  sanal makine. Motorlar yalnız aynı oturumda kıyaslanır.
- Betik 27 Aralık'taki, kaldırılan eski yazma modunun kolu olmadan
  ([`run.ps1`](benchmarks/three-engine-20261229/run.ps1)).
- Kod: 0.4.1 adayı (ağaç `16aac8ea`). Tantivy kolunda `lz4_flex`
  `safe-encode`/`safe-decode` kapalı.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA `881756DA…CF12`),
  commit başına 500 belge, sıcak cache, sıralama anahtara göre (alaka değil).
- Motor başına iki blok, ikincide sıra ters. Her sayfa bağımsız modelle
  karşılaştırıldı; fark yok.

## Sonuç

Yükleme, commit, disk ve bellek önek ile tam kelime turlarının ikisini kapsar.

| Measurement | Siftwake 0.4.1 | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 21.6 (23.7) ms | 44.5 (55.5) ms | 75.4 (84.0) ms |
| 41 queries, exact count, sum of medians | 21.1 ms | 48.8 ms | 114.6 ms |
| Word matching, first page / exact | 17.6 / 17.2 ms | 36.9 / 40.5 ms | 40.8 / 46.8 ms |
| With large documents, first page | 453 ms | 1,496 ms | 1,362 ms |
| Ingest + maintenance | 12.5–15.0 s | 21.6–25.8 s | 21.1–21.3 s |
| Commit of 500 documents, p50 | 114–140 ms | 209–247 ms | 185–190 ms |
| Retained disk | 120.7–124.8 MB | 128.4 MB | 223.3 MB |
| Ingest peak private commit | 28.9–29.9 MiB | 41.9–43.0 MiB | 17.7–17.8 MiB |
| Idle private commit | 1.0–1.1 MiB | 0.9–1.0 MiB | 0.7 MiB |
| After the 41-query run | 45.4–48.2 MiB | 52.2–53.5 MiB | 46.9–49.1 MiB |
| Open to first result, p50 | 5.5–6.6 ms | 5.8–6.0 ms | 3.8–6.1 ms |
| Single update until visible, p50 | 5.9–6.1 ms | 117–123 ms | 5.8–6.2 ms |
| 8 MiB document: engine peak share | 13.4–14.3 MiB | 77–78 MiB | 45–46 MiB |
| 32 MiB document: engine peak share | 17.9–19.1 MiB | 250 MiB | 141–142 MiB |
| 32 MiB document: commit | 1.08–1.21 s | 1.34–1.43 s | 1.46–1.56 s |
| Maintenance after large documents | 580–648 ms | 4–5 ms | 1,180–1,261 ms |

Bellek private commit'tir (toplam proses belleği değil; harness payı dahil).

- İlk sayfada iki eşleşme türünde de 41/41 en hızlı.
- 0.4.0'a göre (iki ayrı gün, makine o gün daha yavaştı: Tantivy yüklemesi
  19,9–20,4 → 21,6–25,8 s): disk 130–133 → 121–125 MB, Tantivy'nin altında. İlk
  sayfa 20,6 → 21,6 ms, tam kelime 16,9 → 17,6 ms; Tantivy aynı günlerde 45,3 →
  44,5 ve aynı kaldı, yani %4–5'lik küçük bir yavaşlama olası.
- Geride: büyük belge sonrası bakım (Tantivy), yükleme tepe belleği, boşta bellek ve
  açılış (SQLite).

## Ölçülmeyenler

Soğuk cache, eşzamanlı yük, alaka sırası, alt dize kıyası. C ABI bu koşuda yok; DLL
ölçümü [sürüm notlarında](RELEASE-0.4.1.md#c-abi).
