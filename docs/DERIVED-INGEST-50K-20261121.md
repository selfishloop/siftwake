# Sözlük ve sıralama açıkken ingest — 50k

21 Kasım. Yalnız ölçüm; kod değişmedi. Bugünkü yazma ve merge
iyileştirmelerinden sonra türetilmiş önbelleklerin (SWWRD002 kelime sözlüğü,
SWORD001 mtime sırası) ingest maliyeti. Önceki ölçüm:
[20 Kasım](DERIVED-INGEST-50K-20261120.md).

## Sonuç

Aynı commit (`3c43f52`) iki derlemede: varsayılan ve
`experimental-mtime-order` (sözlük + sıralama). İlk 50.000 cap200k belgesi,
500 belge/commit, sonunda `maintain_idle`, ardından yeniden açılış ve iki
sorgu. 8 kol: ABBA + BAAB. Her kol boş geçici klasöre yazdı, klasör koldan
sonra silindi. Değerler 4 kolun medyanı.

| Ölçüm | Varsayılan | Sözlük + sıralama |
| --- | ---: | ---: |
| Yazma, 100 commit | 17,99 s | 17,89 s |
| Commit p50 / p95 / max | 187 / 209 / 352 ms | 186 / 211 / 359 ms |
| **Bakım (`maintain_idle`)** | 4,89 s | **10,54 s** (+5,65 s) |
| **Toplam** | 22,92 s | **28,37 s** (+5,45 s) |
| **Süreç CPU** | 30,20 s | **44,62 s** (+14,4 s) |
| Tepe private commit, örneklenmiş | 16,86–18,42 MiB | 19,37–20,34 MiB |
| Tepe private commit, süreç ömrü | 17,77–18,73 MiB | 19,37–20,34 MiB |
| Disk | 308,34 MB | **386,90 MB** (+78,6 MB) |
| Ingest sonrası ilk açılış | 11,7 ms | 11,4 ms |
| `olduğu` ilk 50 | 3,8 ms | 5,0 ms |
| **Nadir AND ilk 50** | 106,3 ms | **7,9 ms** |
| Sorgu sonuçları | 50/17 | aynı |

**Yorum:**

- **Yazma ve commit gecikmesi:** iki derlemede aynı. Türetilmiş önbellekler
  yalnız bakımda üretiliyor.
- **Bakım ve toplam:** dört çiftin dördünde arttı. Bakım +5,1 ile +5,9 s,
  toplam +4,6 ile +6,3 s.
- **CPU:** +14,4 s. Bakım 4 iş parçacığında paralel kuruyor, bu yüzden duvar
  saati artışından büyük.
- **Disk:**
  - +77,96 MB sözlük (`words.idx`) ve +0,60 MB sıralama (`order.idx`);
  - sözlük, kaynak (172,2 MB) ile indeksin (133,3 MB) toplamının %25'i.
- **RAM:** tepe ~+1,9 MiB.
- **Nadir AND:** 13,5× hızlı (dört çiftte −94 ile −101 ms).
- **Sık terim:** ~1,2 ms yavaş.
- **Makine:** bu koşu bugünkü en hızlı koşudan yavaştı. Aynı varsayılan
  derleme önceki koşuda 16,6 s, burada 22,9 s yazdı. Karşılaştırma aynı
  koşudaki kollar arasındadır.

**20 Kasım ile:**

| | 20 Kasım | Bugün |
| --- | ---: | ---: |
| Sözlüğün bakıma eklediği | +4,5 s | +5,65 s |
| Varsayılan bakım | 6,5 s | 4,9 s |

Varsayılan bakım hızlandığı için sözlük kurulumu artık bakımın büyük kısmı:
10,5 s'nin 5,65 s'si.

[Ham sonuçlar](benchmarks/derived-ingest-50k-20261121/ingest.jsonl) ·
[Koşu kimliği](benchmarks/derived-ingest-50k-20261121/status.json) ·
[Script](benchmarks/derived-ingest-50k-20261121/run.ps1)

## Ölçüm sınırları

- Bakım içindeki sözlük ve sıralama kurulumu aşama aşama ayrıştırılmadı.
- Tek sorgu çifti (`olduğu`, `kendisine çıkacağını`) ölçüldü. 41 sorguluk
  kıyas bu turda koşulmadı.
- Sıcak cache. 4R, churn ve soğuk açılış ölçülmedi.
- RAM değerleri harness sürecinin Windows private commit sayacıdır.

## Açık işler

- **Sözlük kurulumu:** bakıma +5,65 s ve +14,4 s CPU ekliyor. Bundan sonraki
  en büyük ingest maliyeti bu.
- **Sözlük diski:** +78 MB.
- **Varsayılan:** sözlük hâlâ opt-in. Varsayılana almak bu iki maliyetin
  kararına bağlı.
