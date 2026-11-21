# Merge posting okuma penceresi — 50k akışlı ingest

21 Kasım. Varsayılan derleme değişti. Kaynak, indeks ve manifest biçimleri
aynı; merge çıktısı bayt bayt aynı. Önceki adım:
[paketli gram anahtarları](PACKED-GRAM-KEYS-50K-20261121.md).

## Sonuç

İlk 50.000 cap200k belgesi, 500 belge/commit, sonunda `maintain_idle`.
8 kol: ABBA + BAAB (A = `7001842`, B = yeni). Her kol boş geçici klasöre
yazdı, klasör koldan sonra silindi. Değerler 4 kolun medyanı.

| Ölçüm | Önceki | Yeni |
| --- | ---: | ---: |
| **Toplam** | 21,63 s | **16,89 s** (−%22) |
| Yazma, 100 commit | 14,46 s | **13,32 s** |
| **Bakım (`maintain_idle`)** | 7,27 s | **3,55 s** (−%51) |
| **Süreç CPU** | 26,57 s | **20,77 s** |
| Commit p50 | 129,2 ms | 130,5 ms |
| Commit p95 | 178,2 ms | **150,9 ms** |
| **Commit max** | 632,4 ms | **276,9 ms** (244–284) |
| Tepe private commit, örneklenmiş | 15,91–17,26 MiB | 14,74–16,59 MiB |
| Tepe private commit, süreç ömrü | 17,77–17,81 MiB | 17,75–17,82 MiB |
| Nadir AND ilk 50 / yeniden açılış | 68,2 / 344,9 ms | 69,7 / 344,6 ms |
| Disk, son run sayısı, sorgu sonuçları | 307,74 MB, 3, 50/17 | aynı |

**Dört yan yana çiftin dördünde aynı yön:**

| Fark | Dört çift |
| --- | --- |
| Toplam | −5,55, −4,67, −4,69, −4,69 s |
| Bakım | −4,14, −3,76, −3,68, −3,40 s |
| Max | −399, −361, −348, −342 ms |

Bakım artık türetilmiş önbellekler eklenmeden önceki halinin (6,5 s) altında.
Önceki rapordaki commit max gerilemesi (merge beklemesi) bununla kapandı.

Makine bu koşuda hızlıydı; önceki raporlardaki mutlak değerlerle doğrudan
karşılaştırılmamalı.

[Ham sonuçlar](benchmarks/merge-throughput-50k-20261121/ingest.jsonl) ·
[Koşu kimliği](benchmarks/merge-throughput-50k-20261121/status.json) ·
[Script](benchmarks/merge-throughput-50k-20261121/run.ps1)

## Neden

Zamanlama derlemesinde (tek koşu, önceki sürüm):

| Kalem | Süre |
| --- | ---: |
| `merge.worker` (27 merge) | 14,4 s |
| `builder.finish_reused` | 11,2 s |
| `merge.posting_streams` | 9,0 s |
| `disk.read_at` | 6,5 s / 2,6 milyon çağrı |

Merge, girdi run'larının posting'lerini terim terim okuyor. Her girdide
posting'ler terim sırasıyla ardışık yazılı. Ama okuyucu her terimde tamponunu
sıfırlayıp o terimin posting'i için yeni bir `read_at` yapıyordu. Küçük
posting'lerin çoğunluğu için bu, posting başına bir sistem çağrısı demek.

[Zamanlama](benchmarks/merge-throughput-50k-20261121/timing-base.jsonl)

## Değişiklik

- **Kalıcı pencere.** Merge okuyucusu her girdi için 64 KiB'lık bir okuma
  penceresi tutuyor ve onu terimler boyunca koruyor. Sıradaki id pencere
  içindeyse diskten okunmuyor, dışındaysa pencere o noktadan yeniden
  dolduruluyor.
- **Değişmeyen kontroller:**
  - girdi sırası;
  - eşleme sınırları ve sırası;
  - yinelenen hedef;
  - dosya sonunu aşan posting'in reddi;
  - merge öncesi tam indeks CRC'si (`verify_reuse`).
- **Bellek.** Önceki tampon girdi başına 8 KiB'tı. 4 girdili merge'de ek
  ~224 KiB, merge kurucusunun 4 MiB kabul payı içinde.

[Merge okuyucusu](../src/segment/reuse.rs)

## Doğrulama

- **Mevcut testler:**
  - pencereli okuyucu ile terim başına okuyan referans okuyucu bayt bayt aynı
    çıktıyı veriyor;
  - bağımsız yeniden indekslemeyle bayt eşitliği;
  - bozuk eşleme, sıra ve CRC reddi;
  - kesik posting reddi;
  - sıfırlamadan sonra doğrulama durumunun temizlenmesi.
- **Paketler,** geçti / kaldı / ignored:
  - varsayılan: **248 / 0 / 17**. Bu kez zamanlamaya duyarlı iki test de geçti.
  - sıralama: **264 / 0 / 20**
- `cargo fmt --check` ve dört profilde Clippy `-D warnings` geçti.

[Loglar](benchmarks/merge-throughput-50k-20261121/)

## Ölçüm sınırları ve açık işler

- Ingest sırasında run sayısı 20'ye kadar çıkabiliyor; o sıradaki sorgu
  süresi ölçülmedi. Merge hızlandığı için gerçek tepe muhtemelen daha düşük,
  ama ölçülmedi.
- Bu turda ölçülmeyenler:
  - küçük commit'ler ve WAL katmanı;
  - churn;
  - 4R eşzamanlı okuma;
  - soğuk cache;
  - türetilmiş önbellekli (sözlük/sıralama) ingest.
- RAM değerleri harness sürecinin Windows private commit sayacıdır.
