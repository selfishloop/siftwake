# Ingest sırasında sorgu — 50k, run sınırı 12 / 20

21 Kasım. Yalnız ölçüm; kod değişmedi. Soru: büyük commit'in merge beklediği
run sınırını 12'den 20'ye çıkarmak, ingest sırasındaki sorguları
yavaşlatıyor mu?

## Sonuç

**Yavaşlatmıyor.** Merge'ler hızlandığı için sınır 20 iken run sayısı hiçbir
kolda 14'ü geçmedi. İki sorgunun gecikmesi iki sınırda aynı aralıkta.

İlk 50.000 cap200k belgesi, 500 belge/commit akışlı ingest. Bir okuyucu iş
parçacığı ingest boyunca her 20 ms'de taze bir snapshot alıyor. Her
snapshot'ta `olduğu` ve `kendisine çıkacağını` için ilk 50 sonucu
(`search_first_hybrid`, bütçe 200) istiyor. 8 kol: ABBA + BAAB
(A = sınır 12, B = sınır 20); ikisi de `a609809` kodu. Her kol boş geçici
klasöre yazdı, klasör koldan sonra silindi. Kol başına 283–316 örnek;
değerler 4 kolun medyanı.

**Sorgular:**

| | Sınır 12 | Sınır 20 |
| --- | ---: | ---: |
| Ingest sırasında en çok run | 12 (4/4 kol) | **14** (4/4 kol) |
| `olduğu` p50 / p95 / p99 | 2,9 / 4,0 / 5,7 ms | 2,9 / 4,0 / 5,0 ms |
| `olduğu` max | 8–20 ms | 5–11 ms |
| `olduğu` p95, run ≥ 12 iken | 3,9–4,8 ms | 4,5–5,5 ms |
| Nadir AND p50 / p95 / p99 | 54,1 / 81,1 / 88,3 ms | 47,8 / 80,2 / 83,8 ms |
| Nadir AND max | 95–114 ms | 84–118 ms |
| Nadir AND p95, run ≥ 12 iken | 83,7–89,4 ms | 78,6–84,9 ms |

**Yazma:**

| | Sınır 12 | Sınır 20 |
| --- | ---: | ---: |
| Toplam ingest | 26,31 s | 25,01 s |
| Bakım | 4,89 s | 5,58 s |
| Commit p95 / max | 285 / 595 ms | **242 / 375 ms** |

- **Sorgu gecikmesi:**
  - Run 12'nin üstüne çıktığında sık sorguda p95 ~0,7 ms artıyor (14 run'a
    kadar). Nadir AND'de fark yok.
  - Sınır 20'yi korumak güvenli görünüyor. Commit max'ı 595'ten 375 ms'ye
    düşürüyor.
- **Nadir AND ingest boyunca büyüyor:**
  - p95, ilk birkaç run'da (≤4 run, az belge) ~15 ms; 12+ run'da ~80 ms.
  - Bu büyüme sınırdan bağımsız ve belge sayısıyla run sayısını birlikte
    içeriyor.
  - Karşılaştırma: aynı sorgu, bakımdan sonra 3 run ve 50k belgeyle 68 ms.
- **Okuyucunun yazmaya etkisi:** okuyucu yükü yazmayı yavaşlattı. Okuyucusuz
  aynı kod toplam 16,9 s'de bitiyordu. Okuyucu neredeyse kesintisiz nadir
  sorgu çalıştırdığı için CPU paylaşılıyor.
- **Sorgu sonuçları:** her kolda aynı (ilk 50 / 17).

[Ham sonuçlar](benchmarks/query-during-ingest-50k-20261121/ingest.jsonl) ·
[Koşu kimliği](benchmarks/query-during-ingest-50k-20261121/status.json) ·
[Script](benchmarks/query-during-ingest-50k-20261121/run.ps1)

## Ölçüm sınırları

- Tek okuyucu. 4R eşzamanlı okuma ölçülmedi.
- Run sayısı kovaları örnek zamanına göre, yazıcının her commit'ten sonra
  kaydettiği sayıdan eşlendi. Merge yayını commit arasında olursa bir örnek
  bir önceki sayıya düşebilir.
- Sık sorgu ilk sayfada erken bitiyor; tam exact arama ölçülmedi.
- Sözlük ve sıralama önbellekleri kapalı (varsayılan derleme). Sözlük açıkken
  nadir AND bu yolu kullanmaz.
- Okuyucu harness'ı ölçüm aracıdır; motora kanca eklenmedi.
- Sıcak cache, aynı makine.

## Açık işler

- **Nadir AND:** ingest sırasında 80 ms p95, bakımdan sonra 68 ms.
  - Sözlük açıkken 4–15 ms ölçülmüştü (20 Kasım).
  - Sözlüğün varsayılana alınması ya da bakımda daha erken üretilmesi
    değerlendirilebilir.
- **Eşzamanlı yük:** 4R ve churn.
