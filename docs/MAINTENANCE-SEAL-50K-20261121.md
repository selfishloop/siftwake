# Bakımda mühür — 50k akışlı ingest

21 Kasım. Varsayılan derleme değişti. Biçim aynı: SWSEAL01, sürüm 1.
Önceki adımlar: [mühürlü açılış](SEALED-OPEN-20261121.md),
[merge penceresi](MERGE-WINDOW-50K-20261121.md).

## Sonuç

**Ingest'ten sonraki ilk açılış 346 ms'den 9 ms'ye indi. Bakım süresi
değişmedi.**

İlk 50.000 cap200k belgesi, 500 belge/commit, sonunda `maintain_idle`.
Ardından harness veritabanını kapatıp varsayılan `Database::open` ile yeniden
açıyor. 8 kol: ABBA + BAAB (A = `eccff8d`, B = yeni). Her kol boş geçici
klasöre yazdı, klasör koldan sonra silindi. Değerler 4 kolun medyanı.

| Ölçüm | Önceki | Yeni |
| --- | ---: | ---: |
| **Ingest sonrası ilk açılış** | 346,3 ms | **9,2 ms** (7,8–10,2) |
| İlk sayfa `olduğu` (açılıştan sonra) | 2,1 ms | 3,0 ms |
| Nadir AND ilk 50 | 69,4 ms | 70,9 ms |
| Bakım (`maintain_idle`) | 3,58 s | 3,56 s |
| Toplam ingest | 16,51 s | 16,62 s |
| Commit p95 / max | 147 / 258 ms | 144 / 250 ms |
| Tepe private commit, örneklenmiş | 15,37–16,29 MiB | 15,62–16,00 MiB |
| Disk | 307,74 MB | 308,34 MB (+0,60 MB mühür, +2 KB VFY01) |
| Sorgu sonuçları | 50/17 | aynı |

- **İlk açılış:** dört çiftin dördünde 328–347 ms kısaldı.
- **Bakım ve toplam:** farklar her iki yönde ve ±1 s içinde; gürültü
  düzeyinde.
- **Önceden ne oluyordu:** ingest sonrası ilk açılış her run'ı strict açıyor
  ve mühürü o sırada yazıyordu.
- **Şimdi:** ilk açılış da mühürden yapılıyor.
- **Bedeli:** açılıştan sonraki ilk sayfa ~0,9 ms yavaş. Blok ve sayfa
  kontrolleri sorgu sırasında yapılıyor; mühürlü açılış raporundaki etkiyle
  aynı.

Karşılaştırma: Tantivy'nin normal açılışı 16 Kasım kıyasında 12,4 ms'ti
(farklı koşu, farklı makine durumu).

[Ham sonuçlar](benchmarks/maintenance-seal-50k-20261121/ingest.jsonl) ·
[Koşu kimliği](benchmarks/maintenance-seal-50k-20261121/status.json) ·
[Script](benchmarks/maintenance-seal-50k-20261121/run.ps1)

## Değişiklik

`maintain_idle` her canlı run'ı zaten tam doğruluyordu
(`check_integrity`: kaynak CRC'si veya native kontrol, indeks CRC'si, dizin
ve MET04 karşılaştırması). Doğrulanan handle sonra atılıyordu.

- Artık mühürü olmayan run için mühür bu handle'dan yazılıyor. Ek iş VFY01
  blok tablosu ile küçük bir mühür dosyası.
- Merge'le kısa sürede yok olacak ara run'lar için mühür yazılmıyor. Yalnız
  `maintain_idle` anındaki canlı run'lar mühürleniyor.
- Herkese açık `check_integrity` eskisi gibi hiçbir dosya yazmıyor.
- Mühür yazımı best-effort: başarısız olursa bakım hata vermiyor, sonraki
  açılış o run'ı strict açıp mühürü yazıyor.
- `poll_maintenance` mühür üretmiyor. Yalnız poll eden bir uygulamada yeni
  run'lar ilk açılışta yine strict'e düşüyor.

[Motor](../src/engine.rs)

## Doğrulama

- **Yeni test:**
  - `check_integrity` mühür yazmıyor;
  - `maintain_idle` sonrası her canlı run'ın tam bir mühürü var ve sahipsiz
    mühür kalmıyor;
  - sonraki varsayılan açılış bütün run'ları mühürden açıyor;
  - sonuçlar strict açılışla aynı.
- **Paketler,** geçti / kaldı / ignored:
  - varsayılan: **249 / 0 / 17**
  - yalnız strict (`--no-default-features --features bounded-engine`):
    **242 / 0 / 16**
  - sıralama: **264 / 1 / 20**. Kalan, bilinen zamanlamaya duyarlı
    `local_worker_pause_…` testi.
- `cargo fmt --check` ve dört profilde Clippy `-D warnings` geçti.

[Loglar](benchmarks/maintenance-seal-50k-20261121/)

## Ölçüm sınırları ve açık işler

- Yalnız sıcak cache. Gerçek soğuk açılış ölçülmedi.
- Ölçülen yerleşim: bakımdan sonra 3 run. Çok run'lı bir slotta (39 run)
  mühürlü açılış 176 ms'ti; kalan süre ayrıştırılmadı.
- Yalnız `poll_maintenance` kullanan uygulamalar için mühür üretimi açık.
- Sözlük/sıralama önbellekli ingest, 4R, churn bu turda ölçülmedi.
- RAM değerleri harness sürecinin Windows private commit sayacıdır.
