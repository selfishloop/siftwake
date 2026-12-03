# Siftwake, Tantivy ve SQLite FTS5: hız ve RAM, 50k, 3 Aralık (ikinci koşu)

Önceki: [THREE-ENGINE-50K-20261203.md](THREE-ENGINE-50K-20261203.md). Arada
yalnız büyük belge bellek düzeltmesi var (`87ede72`, kelime yolu metni 64 KiB
parçalarla alıyor; [LARGE-PEAK-50K-20261203.md](LARGE-PEAK-50K-20261203.md)).
Bu koşuda her aşamanın bellek ölçüsü ayrı tabloda raporlanıyor.

## Düzenek

- Betik: önceki koşunun betiğinin aynısı
  ([`three-engine-ram-20261203/run.ps1`](benchmarks/three-engine-ram-20261203/run.ps1)).
  Hız tablosu önceki analiz ve tablo araçlarıyla, bellek tablosu yeni
  [`ram.mjs`](benchmarks/three-engine-ram-20261203/ram.mjs) ile.
- İkililer:
  - Siftwake ve SQLite kolu: `87ede72` kaynağından bench aracı (`0BBEB8F0…`).
  - Tantivy kolu: önceki koşunun ikilisi (`46BED07C…`); Tantivy 0.27.0,
    kendi `lz4_flex` ayarıyla. Bench aracı (`tools/native_tantivy`,
    `tools/bench_support`) o zamandan beri değişmedi; Siftwake motor kodundaki
    fark Tantivy kolunu etkilemiyor.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA `881756DA…CF12`),
  özgün gövdeler, commit başına 500 belge, sıcak cache.
- Motor başına iki blok, ikincide sıra ters. Her blokta seed + doğrulama,
  6 sıcak açılış, boşta bellek, 41 sorguluk matris (12 örnek), 2/8/32 MiB
  belgeler + bakım, büyük belgelerle matris, 24 tekil commit'lik görünürlük.
- Her motorun her sayfası bağımsız modelle karşılaştırıldı; fark çıkmadı.
- Tantivy Windows "Access is denied" ile önek turunda dört seed'de, bir kez
  görünürlükte düştü; betik boş slottan yeniden denedi
  (`prefix/retries.log`). Kelime turunda düşmedi.
- Loglar: `prefix/`, `word/`; her birinde `summary.txt`, `table.txt`,
  `ram.txt`.

## Bellek

Private = işletim sisteminin bench prosesi için private commit'i (toplam
proses belleği değil; harness'in kendi payı dahil). WS = working set (eşlenmiş
dosya sayfaları dahil). "Motor payı" = commit sırasındaki tepe private eksi
belge kurulduktan sonraki private. Önek turu, iki blok; MiB.

| | Siftwake | Tantivy | SQLite |
| --- | ---: | ---: | ---: |
| 50k yükleme + bakım: tepe private | 24,7–25,0 | 42,5–43,9 | **17,8** |
| 50k yükleme: tepe WS | 141,8–144,2 | 68,7–74,2 | **18,7** |
| Sıcak açılış → ilk sonuç: tepe private | 1,9 | 2,4 | **1,8** |
| Boşta private | 1,1 | 1,0 | **0,8** |
| 41 sorgu matrisinden sonra private | **47,5–47,6** | 53,7–54,0 | 48,9–49,1 |
| 41 sorgu matrisinden sonra WS | 76,8–76,9 | 77,1–77,4 | **53,1–53,3** |
| 2 MiB belge commit'i: motor payı | **12,4** | 33,4–33,9 | 16,8 |
| 8 MiB belge commit'i: motor payı | **9,5** | 77,5 | 45,7–45,9 |
| 32 MiB belge commit'i: motor payı | **33,0** | 250,3 | 141,4–141,6 |
| 32 MiB belge commit'i: proses tepesi | **69,9** | 287,7–288,0 | 178,6–178,8 |
| Büyük belgelerden sonra bakım: tepe private | 66,5–66,8 | 3,5 | **3,4–3,5** |

- **32 MiB commit:** motor payı önceki koşuda 64,9–65,0 MiB idi, şimdi
  33,0 MiB (Tantivy'nin 1/7'si, SQLite'ın 1/4'ü). 8 MiB'ta 17,9–18,3 →
  9,5 MiB. Light WAL kolunda 32 MiB payı 96,0–96,9 MiB, değişmedi: kelime yolu
  orada da parçalı, kalan pay başka bir kopyadan (WAL çerçevesi olası; ölçülmedi).
- **Yeni görünen açık:** büyük belgelerden sonra bakımın tepesi 66,5 MiB;
  Tantivy ve SQLite 3,5 MiB. Önceki koşuda da aynı (66,5 MiB); bu tabloyla ilk
  kez ayrı raporlanıyor. Sonradan bulundu ve düzeltildi: mtime sıra
  önbelleği belgeyi tam okuyordu; tepe 34,8 MiB
  ([MAINTAIN-PEAK-50K-20261203.md](MAINTAIN-PEAK-50K-20261203.md)). Tantivy
  kolu bu adımda yalnız birleşme iş parçacıklarını bekliyor (iş yok).
- **Yükleme sırasında WS 140 MiB:** private 25 MiB'ta kalıyor; fark yazılan
  dosyaların eşlenmiş/cache sayfaları. Bellek baskısı altında davranışı
  ölçülmedi.
- Büyük belgelerle matristen sonra her motorda ~945–993 MiB private: harness
  2–32 MiB belgeleri ve modeli bellekte tutuyor; motorlar arası fark
  (Tantivy +48 MiB) önemli olan.
- Kelime turunda tablo aynı yönde: 32 MiB payı 32,4–32,9 MiB (Tantivy 250,4,
  SQLite 141,3), matristen sonra private 45,5 MiB (52,6–52,9 / 47,4).

## Hız

| | Siftwake | Tantivy | SQLite |
| --- | ---: | ---: | ---: |
| Önek, 41 sorgu ilk sayfa, medyan toplamı (p95) | **19,4 (23,2) ms** | 34,6 (44,0) ms | 64,9 (77,0) ms |
| Önek, kesin sayım | **23,0 ms** | 37,9 ms | 98,3 ms |
| Kelime, ilk sayfa (p95) | **17,1 (23,7) ms** | 29,5 (39,7) ms | 35,7 (43,6) ms |
| Büyük belgeler sonuçta, ilk sayfa | **255,3 ms** | 975,1 ms | 997,8 ms |
| Yükleme + bakım | 10,45–10,53 s | 9,40–12,42 s | 10,80–13,61 s |
| 500 belge commit'i, p50 | **65–70 ms** | 89–124 ms | 94–118 ms |
| 32 MiB commit | **506–507 ms** | 831–982 ms | 1.071–1.239 ms |
| Disk | 169,6 MB | **128,4 MB** | 223,3 MB |
| Sıcak açılış → ilk sonuç, p50 | **5,3 ms** | 6,4 ms | 5,5 ms |
| Tekil güncelleme görünür, p50 | 30,2 ms (light WAL 1,9) | 44,7 ms | **2,1 ms** |
| Büyük belgelerden sonra bakım | 984–1.011 ms | **4,3–4,8 ms** | 713–753 ms |

- İlk sayfa önekte ve kelimede 41/41 sorguda en hızlı (önceki koşu 40/41).
- Yükleme: ikinci blok bütün motorlarda belirgin hızlı (Tantivy 12,42 →
  9,40 s, SQLite 13,61 → 10,80 s); makine bu koşuda iki blok arasında
  değişken. Bu turda Tantivy'nin ikinci bloğu Siftwake'ten kısa; kelime
  turunda Siftwake 10,94–11,19 s, Tantivy 12,15–14,52 s, SQLite 13,81–13,97 s.
  Yükleme sıralaması bu koşudan kesin değil.
- 32 MiB commit önceki koşuda 494–587 ms, şimdi 506–507 ms (önek), 580–783 ms
  (kelime): düzeltmenin süreye etkisi gürültü içinde.

## Ölçülmeyenler

Soğuk cache, eşzamanlı yük, bellek baskısı altında WS, Linux, 50k'dan büyük
corpus, alt dize araması diğer motorlara karşı, büyük belge sonrası bakımın
bellek tepesinin kaynağı.
