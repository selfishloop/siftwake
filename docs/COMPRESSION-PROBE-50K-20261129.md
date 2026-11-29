# Kaynak sıkıştırma ölçümü (LZ4), 50k — 29 Kasım

Loglar: [compression-probe-20261129](benchmarks/compression-probe-20261129/).
Kıyas aracında ayrı bir mod (`compress-probe`); motora dokunulmadı.
`lz4_flex` 0.14.2 (`safe-encode`, `safe-decode`, `alloc`). Girdi: 50k
belgenin JSON kodlaması (175,0 MB; kaynakta saklanan biçime yakın, birebir
değil). Sayfa: 200 farklı başlangıçtan 50'şer belge; bir belgeyi okumak,
içinde bulunduğu bloğu açmak demek. 2 tur, sonuçlar aynı.

| Düzen | Boyut | Oran | Sıkıştırma (50k, tek iş parçacığı) | 50 belgelik sayfa |
| --- | ---: | ---: | ---: | ---: |
| Sıkıştırmasız | 175,0 MB | 1,00 | — | 0,003 ms |
| Belge başına | 116,3 MB | 1,50 | 0,44 s | 0,083 ms |
| 4 KiB blok | 107,5 MB | 1,63 | 0,44 s | 0,164 ms |
| 16 KiB blok | 100,9 MB | 1,73 | 0,45 s | 0,404 ms |
| 64 KiB blok | 97,4 MB | 1,80 | 0,42 s | 1,09 ms |

- Kullanıcı kararı: en iyi oran gerekmiyor, hızdan ödün verilmeyecek.
- Belge başına sıkıştırma sayfa başına +0,08 ms (belge başına ~1,7 µs).
  41 sorguluk ilk sayfa matrisi bugün ~21 ms; tahmini ek ~3,4 ms (ölçülmedi,
  her sayfa 50 tam belge döndürüyor; `Hits::Keys` sayfaları etkilenmez).
- Bloklar oranı az artırıyor (1,50 → 1,73), okumayı 2–13× pahalılaştırıyor.
- Kaynak 171 → ~114 MB olursa toplam disk ~230 → ~173 MB (Tantivy 128 MB).
- Ölçülmedi: motorun gerçek kaynak biçimi, büyük belgeler (2–32 MiB),
  `checked-decode`/güvensiz çözücü farkı, soğuk cache.
