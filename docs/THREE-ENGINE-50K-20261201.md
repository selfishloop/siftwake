# Siftwake, Tantivy ve SQLite FTS5 — 50k, 1 Aralık akşamı

Önceki üç motor ölçümü: [THREE-ENGINE-50K-20261128.md](THREE-ENGINE-50K-20261128.md).
Siftwake `c0863c9`, Tantivy 0.27.0, SQLite FTS5.

## Düzenek

28 Kasım'la aynı betik ve analiz
(`benchmarks/three-engine-20261128/run.ps1`, `analyze.mjs`):

- Corpus: denetlenmiş cap200k Türkçe corpus'un ilk 50.000 belgesi (SHA
  `881756DA…CF12`), özgün gövdeler, commit başına 500 belge.
- Motor başına iki blok; ikinci blokta motor sırası ters.
- Her blokta:
  - seed ve doğrulama;
  - 6 sıcak açılış ve boşta bellek;
  - 41 sorguluk matris (12 örnek);
  - 2–32 MiB'lık büyük belgeler ve bakımı;
  - büyük belgelerle tekrar matris;
  - 24 tekil commit'lik görünürlük testi.
- Her motorun her sayfası, corpus'u kelime kelime tarayan bağımsız bir
  modelle karşılaştırıldı; fark çıkmadı.
- Kelime turunda Tantivy'nin seed'i bir kez Windows "Access is denied"
  hatasıyla düştü ve betik tarafından boş çalışma alanından yeniden denendi
  (`word/retries.log`). 16 ve 21 Kasım'da da görülmüştü.

Loglar, tablolar ve özetler: [three-engine-20261201](benchmarks/three-engine-20261201/)
(`prefix/`, `word/`; her birinde `summary.txt` ve `table.txt`).

**Makine bu oturumda yavaştı.** Tantivy'nin yazması 28 Kasım'da 9,9–10,1 s,
bu akşam 11,6–15,0 s. SQLite'ınki 10,0 s'den 10,7–13,5 s'ye çıktı. Bu
yüzden mutlak süreleri 28 Kasım'la değil, aynı oturumdaki motorlarla
karşılaştırın. Bloklar arasındaki fark da yer yer büyük: Tantivy 11,7 / 14,3 s.

## Sonuçlar: önek eşleşmesi (Siftwake varsayılanı)

Aralıklar iki bloğu gösteriyor.

| Ölçüm | Siftwake | Siftwake + hafif WAL | Tantivy | SQLite FTS5 |
| --- | ---: | ---: | ---: | ---: |
| 41 sorgu, ilk 50 sonuç, medyanlar toplamı (p95) | **28,2 (36,2) ms** | 30,0 (39,0) ms | 37,0 (48,3) ms | 65,4 (75,6) ms |
| 41 sorgu, tam sayım + 50 sonuç | **31,1 ms** | 32,7 ms | 41,7 ms | 99,0 ms |
| En hızlı ilk sayfa, 41 sorgudan | **34** | — | 7 | 0 |
| 2–32 MiB belgeler sonuçlardayken, ilk 50 | 350,5 ms | **303,6 ms** | 1.061,6 ms | 978,5 ms |
| Yükleme + bakım | 11,71–11,79 s | **11,23–11,34 s** | 11,72–14,32 s | 11,46–11,54 s |
| Yazma kısmı (yalnız commit'ler) | 7,25–7,59 s | **7,07–7,26 s** | 11,64–14,26 s | 10,72–10,78 s |
| Commit p50, 500 belge | 73,1–73,3 ms | **71,1–71,8 ms** | 113–140 ms | 101–102 ms |
| Bakım sonrası disk | 169,6 MB | 169,6 MB | **128,4 MB** | 223,3 MB |
| Yükleme tepe private commit | 22,3–23,5 MiB | 22,8–23,9 MiB | 44,5–44,6 MiB | **17,8 MiB** |
| Boşta private commit | 1,1 MiB | 1,1 MiB | 1,0 MiB | **0,8 MiB** |
| Sıcak açılış, p50 | 3,0 ms | 3,4 ms | 4,3 ms | **1,7 ms** |
| Sıcak açılış → ilk sonuç, p50 | **5,3 ms** | 6,3 ms | 6,9 ms | 5,6 ms |
| Tek güncellemenin görünmesi, p50 / p95 | 28,2 / 41,9 ms | **2,1 / 3,6 ms** | 46,2 / 82,2 ms | 2,5 / 9,9 ms |
| 32 MiB belge: commit | **491–620 ms** | 1.032–1.127 ms | 1.041–1.087 ms | 1.180–1.242 ms |
| 32 MiB belge: kurulum sonrası tepe | 37,2–37,8 MiB | 37,1–37,8 MiB | 37,3–37,5 MiB | 37,9 MiB |
| Büyük belgelerden sonra bakım | 1,00–1,08 s | 1,07–1,08 s | **4,7–5,0 ms** | 0,77–0,78 s |
| Büyük belgelerden sonra disk | 223,4 MB | 223,4 MB | **156,1 MB** | 268,8 MB |

## Sonuçlar: kelime eşleşmesi (ayrı koşu, aynı oturum)

| Ölçüm | Siftwake | Tantivy | SQLite FTS5 |
| --- | ---: | ---: | ---: |
| 41 sorgu, ilk 50 sonuç, medyanlar toplamı (p95) | **26,0 (35,3) ms** | 30,3 (41,4) ms | 38,2 (47,7) ms |
| 41 sorgu, tam sayım + 50 sonuç | **26,8 ms** | 33,3 ms | 43,6 ms |
| En hızlı ilk sayfa, 41 sorgudan | **25** | 15 | 1 |
| 2–32 MiB belgelerle, ilk 50 | **345,2 ms** | 962,1 ms | 1.185,0 ms |
| Yükleme + bakım | **10,75–12,98 s** | 14,35–15,02 s | 12,28–14,55 s |
| Yazma kısmı | **6,53–8,05 s** | 14,30–14,95 s | 11,47–13,53 s |
| Sıcak açılış, p50 | 3,2 ms | 4,0 ms | **1,7 ms** |
| Sıcak açılış → ilk sonuç, p50 | 5,5 ms | 6,6 ms | **3,8 ms** |

En hızlı olmadığı sorgularda Siftwake ilk sayfada en fazla 0,16 ms (kelime) ve
0,14 ms (önek) geride.

## 28 Kasım'a göre

| | 28 Kasım | 1 Aralık |
| --- | --- | --- |
| Yükleme + bakım, Siftwake / Tantivy | 20,4–21,5 / 10,0–10,2 s | 11,7–11,8 / 11,7–14,3 s |
| Yazma kısmı, Siftwake / Tantivy | 13,4–13,6 / 9,9–10,1 s | 7,25–7,59 / 11,6–14,3 s |
| Disk, Siftwake / Tantivy | 270,5 / 128,4 MB (2,1×) | 169,6 / 128,4 MB (1,32×) |
| Açılış → ilk sonuç, Siftwake / Tantivy | 26,0 / 6,1 ms | 5,3 / 6,9 ms |
| Önek matrisi, Siftwake / Tantivy | 22,8 / 32,9 ms (0,69) | 28,2 / 37,0 ms (0,76) |
| Kelime matrisi, Siftwake / Tantivy | 19,1 / 27,8 ms (0,69) | 26,0 / 30,3 ms (0,86) |
| Kelime matrisinde en hızlı, Siftwake | 31 / 41 | 25 / 41 |

## Okuma

**Öndeyiz (bu oturumda, 50k, sıcak cache):**

- Yazma kısmı her iki turda en kısa: Tantivy'den 1,5–2,2 kat, SQLite'tan
  1,4–1,7 kat hızlı.
- Yükleme + bakım en kısa ya da eşit. Önek turunun ilk bloğunda Tantivy
  ile eşit (11,7 s), SQLite 11,5 s ile biraz önde. Hafif WAL kolu 11,2–11,3 s.
- Önek ve kelime aramasında ilk sayfa medyanlar toplamı en kısa. Büyük
  belgeler sonuçlardayken 3 kat önde.
- Sıcak açılış → ilk sonuç önekte en kısa. Kelime turunda SQLite önde
  (3,8 ms).
- 32 MiB belgenin commit'i en kısa.
- Yükleme tepe belleği Tantivy'nin yarısı.

**Gerideyiz:**

- **Disk:** Tantivy'nin 1,32 katı (169,6 / 128,4 MB). Büyük belgelerden
  sonra 1,43 katı (223,4 / 156,1 MB). SQLite'tan küçük.
- **Yalnız açılış:** SQLite 1,7 ms, biz 3,0 ms.
- **Tepe ve boşta bellek:** SQLite daha düşük (17,8 ve 0,8 MiB).
- **Büyük belgelerden sonra bakım:** ~1 s; Tantivy'nin birleştirecek bir şeyi
  yok (5 ms), SQLite 0,78 s.
- **Görünürlük (varsayılan yol):** p50 28 ms; SQLite 2,5 ms. Hafif WAL kolu
  2,1 ms ile en hızlı, ama varsayılan değil.

**Dikkat edilecek gerileme:** arama matrisinde Tantivy'ye göre oran
kötüleşti; önekte 0,69 → 0,76, kelimede 0,69 → 0,86. Kelimede en hızlı
olduğumuz sorgu sayısı 31'den 25'e düştü.

- Makinenin yavaşlığı bütün motorları etkiledi: Tantivy +%12, SQLite +%3.
  Siftwake'in arama süresi ise önekte %24, kelimede %36 arttı.
- 28 Kasım'dan beri arama yolunu etkileyebilecek değişiklikler oldu.
  Belge gövdeleri LZ4 ile sıkıştırılıyor (29 Kasım); ilk sayfa için
  gövdeler açılıyor. Run yapısı ve sözlük yazımı da değişti.
- Bu ölçüm nedeni ayırmıyor. Aynı oturumda 28 Kasım ikilisiyle ve şimdiki
  ikiliyle yalnız arama matrisi koşulmalı.

**2 Aralık güncellemesi:** neden ayrıldı
([SEARCH-REGRESSION-50K-20261202.md](SEARCH-REGRESSION-50K-20261202.md)).

- Farkın tamamı LZ4 gövdelerinden (`151eef3`); 29 Kasım'da ölçülüp kabul
  edilen maliyet bu.
- Diğer commit'ler arama süresini değiştirmedi.
- Kelimedeki 0,86 oranı o turun ilk bloğundaki gürültüden. Aynı oturumda
  tekrar ölçülünce oran ~0,74.
- Bu düzenekte Tantivy de güvenli LZ4 çözücüyle derleniyordu (özellik
  birleşimi). Arama süreleri ~%3 fazla ölçülmüş.

## Ölçülmeyenler

- soğuk cache (ilk okuma diskten);
- eşzamanlı okuma/yazma yükü;
- Linux;
- 50k üstü;
- substring eşleşmesi (bu koşuda yalnız önek ve kelime; Tantivy ve SQLite
  indeksleri substring sorgularını yanıtlayamıyor).
