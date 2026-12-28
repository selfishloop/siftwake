# Siftwake 0.4.0, Tantivy ve SQLite FTS5: hız ve RAM, 50k — 27 Aralık

README tablosunun 0.4.0 adayıyla yeniden ölçümü. Önceki:
[THREE-ENGINE-50K-20261225.md](THREE-ENGINE-50K-20261225.md) (beta 2).

## Düzenek

- Makine: Azure, Windows Server 2022, 4 mantıksal işlemci, 16 GB; 25 Aralık'taki
  sanal makine. Motorlar yalnız aynı oturumda kıyaslanır.
- Betik 25 Aralık'takiyle aynı, tam kelime turuna varsayılan kol eklendi
  ([`run.ps1`](benchmarks/three-engine-20261227/run.ps1)).
- Kod: `046b9d68` (beta 3) ve 0.4.0'ın değişiklikleri (ağaç `2f3d5694`). Tantivy
  kolunda `lz4_flex` `safe-encode`/`safe-decode` kapalı.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA `881756DA…CF12`),
  commit başına 500 belge, sıcak cache, sıralama anahtara göre (alaka değil).
- Motor başına iki blok, ikincide sıra ters. Her sayfa bağımsız modelle
  karşılaştırıldı; fark yok. Yeniden deneme olmadı.
- `fdb-layer` 0.4.0'ın varsayılanı (hafif WAL), `fdb` doğrudan commit.

## Sonuç

Yükleme, commit, disk ve bellek önek ile tam kelime turlarının ikisini kapsar.

| Measurement | Siftwake, default (light WAL) | Siftwake, direct commits | Tantivy 0.27.0 | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 queries, first page, sum of medians (p95) | 20.6 (22.1) ms | 19.2 (22.0) ms | 45.3 (55.8) ms | 72.7 (81.2) ms |
| 41 queries, exact count, sum of medians | 21.1 ms | 20.5 ms | 49.2 ms | 107.7 ms |
| Word matching, first page / exact | 16.9 / 17.3 ms | 17.0 / 17.4 ms | 36.9 / 41.2 ms | 42.2 / 48.3 ms |
| With large documents, first page | 454.5 ms | 456.0 ms | 1,492.0 ms | 1,437.6 ms |
| Ingest + maintenance | 11.8–12.5 s | 12.1–12.6 s | 19.9–20.4 s | 20.2–20.5 s |
| Commit of 500 documents, p50 | 106–109 ms | 106–110 ms | 189–199 ms | 180–183 ms |
| Retained disk | 130.1–132.5 MB | 130.1–132.7 MB | 128.4 MB | 223.3 MB |
| Ingest peak private commit | 27.5–31.2 MiB | 25.7–27.6 MiB | 41.6–44.1 MiB | 17.7–17.8 MiB |
| Idle private commit | 1.1–1.3 MiB | 1.1–1.2 MiB | 1.0 MiB | 0.7 MiB |
| After the 41-query run | 45.5–48.1 MiB | 45.4–48.1 MiB | 51.6–53.8 MiB | 46.8–49.3 MiB |
| Open to first result, p50 | 5.6–6.2 ms | 5.3–6.2 ms | 5.8 ms | 4.0–5.5 ms |
| Single update until visible, p50 | 5.6–5.7 ms | 48–55 ms | 101–102 ms | 5.3–5.5 ms |
| 8 MiB document: engine peak share | 13.9–14.6 MiB | 10.7–10.9 MiB | 77–78 MiB | 45–46 MiB |
| 32 MiB document: engine peak share | 17.9–18.5 MiB | 18.0–18.9 MiB | 250 MiB | 141–142 MiB |
| 32 MiB document: commit | 1.03–1.05 s | 0.76–0.83 s | 1.35–1.39 s | 1.52–1.57 s |
| Maintenance after large documents | 515–538 ms | 507–512 ms | 3.8–4.9 ms | 1,115–1,144 ms |

Bellek private commit'tir (toplam proses belleği değil; harness payı dahil).

- Önek: ilk sayfada 41/41 en hızlı. Tam kelime: 40/41, birinde Tantivy ile eşit.
- Beta 2'ye göre (iki ayrı gün): ilk sayfa 20,7 → 20,6 ms; büyük belge sonrası
  bakım 755–767 → 515–538 ms, tepe belleği 9,6 → 7,4–7,9 MiB. Büyük belgeli sayfa 444 →
  455 ms; aynı oturumda Tantivy ve SQLite da %5–11 uzadı.
- Geride: büyük belge sonrası bakım ve disk (Tantivy), yükleme tepe belleği, boşta
  bellek ve açılış (SQLite).

## Ölçülmeyenler

Soğuk cache, eşzamanlı yük, alaka sırası, alt dize kıyası. C ABI bu koşuda yok; DLL
ölçümü [sürüm notlarında](RELEASE-0.4.0.md#c-abi).
