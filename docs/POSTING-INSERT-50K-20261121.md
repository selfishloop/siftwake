# Kurucu gram ekleme — 50k akışlı ingest

21 Kasım. Varsayılan derleme değişti. Kaynak, indeks ve manifest biçimleri
aynı. Önceki adım: [commit max](COMMIT-MAX-50K-20261121.md).

## Sonuç

İlk 50.000 cap200k belgesi, 500 belge/commit, sonunda `maintain_idle`.
8 kol: ABBA + BAAB (A = `5109110`, B = yeni). Her kol boş geçici klasöre
yazdı, klasör koldan sonra silindi. Değerler 4 kolun medyanı.

| Ölçüm | Önceki | Yeni |
| --- | ---: | ---: |
| **Toplam** | 34,40 s | **31,57 s** (−%8) |
| Yazma, 100 commit | 26,95 s | **22,81 s** |
| Bakım (`maintain_idle`) | 7,45 s | 8,82 s |
| **Süreç CPU** | 48,38 s | **43,16 s** |
| Commit p50 | 270,6 ms | **236,2 ms** |
| Commit p95 | 312,1 ms | **267,4 ms** |
| **Commit max** | 603,6 ms (462–740) | **375,2 ms** (364–394) |
| Tepe private commit, örneklenmiş | 17,64–18,14 MiB | 16,17–17,79 MiB |
| Tepe private commit, süreç ömrü | 18,20–18,67 MiB | 17,78–18,46 MiB |
| Nadir AND ilk 50 (yeniden açılıştan sonra) | 98,5 ms | 94,4 ms |
| Disk, son run sayısı, sorgu sonuçları | 307,74 MB, 3, 50/17 | aynı |

- **Dört yan yana çiftin dördünde de kısaldı:**
  - toplam: −3,05, −1,83, −3,20, −3,66 s;
  - commit max: −77, −346, −124, −354 ms.
- **Bedel:** bakım her çiftte 1,0–1,8 s uzadı. Yazma sonunda daha çok küçük
  run kalıyor.
- **RAM** artmadı.

[Ham sonuçlar](benchmarks/posting-insert-50k-20261121/ingest.jsonl) ·
[Koşu kimliği](benchmarks/posting-insert-50k-20261121/status.json) ·
[Script](benchmarks/posting-insert-50k-20261121/run.ps1)

## Neden

Zamanlama derlemesinde (tek koşu):

- 50k belgede belge başına tekil gram toplamı 22,99 milyon.
- Gram ekleme döngüsü 7,6 s sürüyor, ekleme başına ~330 ns.
- Örneklenen 3.436 eklemede sürenin neredeyse tamamı `BTreeMap<String, _>`
  aramasında (~290 ns). Posting'e eklemenin kendisi ucuz.
- Kurucu indeksi yalnız ekleme alıyor ve run yazılırken bir kez sırayla
  okunuyor. Sıralı harita bu yükte gereksiz.

[Zamanlama](benchmarks/posting-insert-50k-20261121/timing-base.jsonl)

## Değişiklik

- **Kurucu gramları hash ile ekleniyor.**
  - Kurucu modunda (`add_builder`) gramlar 4.096'lık sabit parçalarda tutuluyor.
  - Parçalar u32 indeksli bir açık adresleme tablosuyla bulunuyor.
  - Hash std `RandomState`, böylece hazırlanmış metin uzun sondalama
    zinciri üretemez.
  - `seal_builder` tabloyu bırakıyor ve u32 sırayı bir kez sıralıyor. Gramlar
    run yazımında bu sırayla, sıralı haritaya çevrilmeden okunuyor.
  - Posting'ler aynı sırada aynı id'leri alıyor; bayt hesabı da aynı.
- **Run sınırı 16 → 20.** Commit'ler hızlanınca büyük merge sürerken run
  sayısı 16'ya dayanıp commit'i yeniden bekletti (max 833 ms). 20 ile bu
  bekleme kalktı.

[Kurucu gramları](../src/index/builder_grams.rs) · [İndeks](../src/index.rs) ·
[Motor](../src/engine.rs)

## Denenip bırakılan ara adımlar

| Sürüm | Toplam | Max | Tepe RAM, örneklenmiş | Durum |
| --- | ---: | ---: | ---: | --- |
| İlk hali: düz Vec, kapanışta `BTreeMap`'e toplu çevirme, sınır 16 | −2,6 s | 626 → 892 ms | 18,3 → 21,0 MiB | RAM +2,7 MiB; reddedildi |
| Parçalı, haritasız, sınır 16 | −2,9 s | 513 → 833 ms | aynı | max geriledi |
| **Parçalı, haritasız, sınır 20** | **−2,8 s** | **604 → 375 ms** | aynı | seçildi |

RAM artışının kaynağı iki şeydi: Vec büyürken eski ve yeni tampon aynı anda
duruyordu, kapanışta da Vec ile ağaç yan yana tutuluyordu.

[İlk hali](benchmarks/posting-insert-50k-20261121/ingest-hash-unchunked.jsonl) ·
[Sınır 16](benchmarks/posting-insert-50k-20261121/ingest-chunked-limit16.jsonl)

## Doğrulama

- **Yeni birim testi.** 3.000 belge ve tiny/sparse/dense geçişleri dahil
  hash'li kurucu sözlüğü sıralı harita yoluyla aynı gramları, aynı posting
  id'lerini ve aynı bayt hesabını veriyor. Dolu sözlüğe birleştirme ve boş
  kapanış da test ediliyor.
- **Paketler,** geçti / kaldı / ignored:
  - sıralama: **263 / 0 / 20**
  - varsayılan: **245 / 2 / 17**. Kalan iki test bilinen ve paylaşılan bütçe
    havuzu yüzünden zamanlamaya duyarlı olan testler:
    `local_worker_pause_…` ve `default_write_schedules_…`. Önceki turda
    değişiklikten önce de kalmışlardı. Önceki koşuda bu kodla 247 / 0 / 17
    geçti.
- `cargo fmt --check` ve dört profilde Clippy `-D warnings` geçti.
- `--no-default-features` derlemesi bu işten önce de kırıktı; dokunulmadı.

[Loglar](benchmarks/posting-insert-50k-20261121/)

## Ölçüm sınırları ve açık işler

- Ingest sırasında run sayısı 20'ye kadar çıkabiliyor. Ingest sırasındaki
  sorgu süresi ölçülmedi.
- Bakım +1,4 s. Kalan bakım süresi açık.
- Gram çıkarma (`body.grams` 4,6 s), run yazımı ve merge açık.
- Küçük commit'ler, WAL katmanı, churn, 4R ve soğuk cache bu turda ölçülmedi.
- RAM değerleri harness sürecinin Windows private commit sayacıdır.
