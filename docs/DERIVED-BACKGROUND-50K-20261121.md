# Sözlük ve sıralama `maintain_idle` dışında — 50k

21 Kasım. Davranış değişikliği, yalnız `experimental-word-dictionary` /
`experimental-mtime-order` derlemelerinde. Biçimler aynı.
Önceki ölçüm: [sözlüklü ingest](DERIVED-INGEST-50K-20261121.md).

## Sonuç

**`maintain_idle` 10,9 s'den 5,0 s'ye indi.** Sözlük ve sıralama artık bu
çağrı döndükten sonra arka planda kuruluyor. İş yok olmadı, yeri değişti:
bekleme ölçümünde (aşağıda) bakım + sözlük süresi, CPU ve tepe bellek iki
sürümde aynı çıktı.

Aynı harness, sözlük + sıralama açık. İlk 50.000 cap200k belgesi,
500 belge/commit, sonunda `maintain_idle`. Ardından veritabanı kapatılıyor
(`close`), yeniden açılıyor ve iki sorgu çalışıyor. 8 kol: ABBA + BAAB
(A = `4c03332`, B = yeni). Her kol boş geçici klasöre yazdı, klasör koldan
sonra silindi. Değerler 4 kolun medyanı.

| Ölçüm | Önceki (bakımda kurulum) | Yeni (arka planda) |
| --- | ---: | ---: |
| **`maintain_idle`** | 10,92 s | **5,03 s** |
| Kapanış (`drop`) | 0,00 s | 4,79 s |
| **Bakım + kapanış** | 10,92 s | **9,82 s** |
| Yazma, 100 commit | 17,97 s | 17,79 s |
| Commit p95 / max | 221 / 356 ms | 208 / 346 ms |
| Yeniden açılış | 11,5 ms | 8,4 ms |
| Nadir AND / `olduğu` ilk 50 | 7,7 / 5,4 ms | 6,5 / 4,4 ms |
| Disk, sorgu sonuçları | 386,90 MB, 50/17 | aynı |

**Dört yan yana çiftin dördünde aynı yön:**

| Fark | Dört çift |
| --- | --- |
| `maintain_idle` | −5,92, −6,85, −6,11, −5,31 s |
| Bakım + kapanış | −1,58, −3,11, −0,80, −0,08 s |

**Kapanış neden uzadı:** harness `maintain_idle`'dan hemen sonra
veritabanını kapatıyor. Kapanış bitmemiş sözlük işlerini bekliyor; 4,8 s'lik
kapanış bu.

**Açık kalan uygulamada:**

- Sözlük hazır olunca sonraki bir commit'te, `poll_maintenance` çağrısında
  veya `wait_for_derived_indexes()` ile bağlanıyor.
- Hazır olana kadar nadir AND sözlüksüz yoldan çalışıyor. O yolun süresi
  önceki ölçümlerde 70–106 ms'ti.

**Bakım + kapanıştaki ~1,2 s kazancın kaynağı:**

- Sözlük kurulduktan sonraki yeniden açılış artık mühürlü. `maintain_idle`
  mühürleri önce yazıyor; eskiden run baştan strict açılıyordu.
- Kurulum, bakımın geri kalanıyla üst üste binmiyor.

**Bu tabloda karşılaştırılamayan iki sayı:**

- **Süreç CPU** (44,9 → 29,9 s): kapanıştan önce ölçülüyor. Arka plandaki
  sözlük işinin CPU'su yeni kolda bu sayıya girmiyor.
- **Tepe private commit** (19,5–20,5 → 15,6–19,1 MiB): örnekleme ingest ve
  bakım boyunca yapılıyor. Kapanış sırasındaki sözlük kurulumunu kapsamıyor.

Sözlük kurulumunun kendi bellek ve CPU maliyeti aynı kod olduğu için
değişmedi.

[Ham sonuçlar](benchmarks/derived-background-50k-20261121/ingest.jsonl) ·
[Koşu kimliği](benchmarks/derived-background-50k-20261121/status.json) ·
[Script](benchmarks/derived-background-50k-20261121/run.ps1)

## Bellek ve CPU: arka plandaki işi bekleyerek

Ayrı 8 kollu koşu. Yeni kol `maintain_idle`'dan sonra veritabanını
kapatmadan `wait_for_derived_indexes()` ile bekliyor. Tepe private commit
süreç boyunca biriken en yüksek değer; ölçüm bekleme bittikten sonra
alındı.

| Ölçüm | Önceki | Yeni |
| --- | ---: | ---: |
| `maintain_idle` | 10,63 s | 5,11 s |
| Sözlük bekleme | — | 5,40 s |
| **Bakım + sözlük** | 10,63 s | **10,52 s** |
| Süreç CPU (bekleme dahil) | 44,44 s | 44,27 s |
| Bekleme sırasındaki CPU | — | 14,27 s |
| **Tepe private commit (OS ömrü)** | 18,98–20,70 MiB | 19,37–20,34 MiB |
| Tepe working set | 23,40 MiB | 23,98 MiB |
| Nadir AND ilk 50 | 7,6 ms | 7,1 ms |

- Tepe bellek farkı yan yana çiftlerde −0,70, +0,07, +0,82, +0,77 MiB;
  aynı aralık.
- Bakım + sözlük farkı +0,29, −0,39, −0,41, −0,39 s. Toplam iş değişmedi.
- Bir önceki tablodaki "bakım + kapanış ~1,2 s kısa" farkı bu ölçümde
  tekrarlanmadı. Mühürlü yeniden açılışın kazancı küçük; o fark büyük
  olasılıkla kapanış ölçümünün gürültüsü.
- Kazanç yalnız şu: `maintain_idle` ~5,5 s erken dönüyor ve sözlük bu sırada
  arka planda kuruluyor. Bu sürede nadir AND sözlüksüz yolda.

[Bellek ölçümü](benchmarks/derived-background-memory-50k-20261121/ingest.jsonl)

## Değişiklik

- **Yeni sıra.** `maintain_idle`: flush, merge'ler, yayın, strict kontrol
  (mühürler yazılıyor), çöp toplama, ardından eksik sözlük/sıralama işlerini
  başlatıp dönüş. İşçi sayısı önceki gibi en çok 4.
- **Mühürlü yeniden açılış.** Kurulum bitince run önbelleklerle yeniden
  açılıyor. Mühür varsa açılış mühürlü; yoksa strict açılıp mühür yazılıyor.
- **Bağlama.** Biten işler commit, akışlı commit ve `poll_maintenance`
  başında bağlanıyor.
- **Yeni API.** `Database::wait_for_derived_indexes()` eksik önbellekleri
  paralel kurup bekliyor; senkron davranış isteyen için.
- **Kapanış.** Veritabanı kapanırken bitmemiş işler bekleniyor (eskisi gibi).
  Dosyalar tamamlanmışsa sonraki açılış onları bağlıyor.

[Motor](../src/engine.rs) · [Türetilmiş önbellekler](../src/engine/derived.rs)

## Denenip bırakılan: merge'de sözlük birleştirme

Fikir: merge'de girdi sözlüklerini birleştirip son run'ın belgelerini yeniden
tokenlamamak.

- **Doğruluk:** birleştirilmiş sözlük ve sıralama dosyası, belgelerden
  kurulanla bayt bayt aynıydı.
- **Maliyet (tek koşu):**
  - Merge'lerdeki sözlük işi 22,5 s sürdü. Token numaraları her merge'de
    değiştiği için gram listeleri her seviyede yeniden kuruluyordu; aynı iş
    3–4 seviyede tekrarlandı.
  - Merge yavaşlayınca commit'ler toplam 18 s bekledi. Yazma 13,6 → 32,3 s,
    commit max 262 → 1.276 ms, bakım 9,0 → 12,1 s oldu.
- **Gram listelerini eşlemeyle birleştirmek:** tahmini kazanç bakımda
  2–3 s. Karşılığında ingest'e 7–8 s ek iş ve girdi başına birkaç MiB ek RAM
  gelirdi.
- **Karar:** kod geri alındı.

Gruplu sıralayıcı ile 4 MiB bütçe de denendi ve geri alındı. Bakım yan yana
çiftlerde tipik olarak yalnız ~0,5 s kısaldı, tepe RAM ~+1,9 MiB arttı.

[Merge denemesinin zamanlaması](benchmarks/merged-dictionary-50k-20261121/timing-merged.jsonl) ·
[Sıralayıcı denemeleri](benchmarks/dictionary-build-50k-20261121/)

## Doğrulama

- **Paketler,** geçti / kaldı / ignored:
  - varsayılan: **249 / 0 / 17**
  - sıralama: **263 / 2 / 20**. Kalan ikisi bilinen ve tek başına iki kez
    geçen zamanlamaya duyarlı ikili.
- **Uyarlanan testler:** `maintain_idle`'dan sonra önbelleğin hazır olmasını
  bekleyen testler artık `wait_for_derived_indexes()` çağırıyor.
- `cargo fmt --check` ve dört profilde Clippy `-D warnings` geçti.

[Loglar](benchmarks/dictionary-build-50k-20261121/)

## Açık işler

- **Arka plan sırasında arama:** `maintain_idle` ile sözlüğün bağlanması
  arasında nadir AND sözlüksüz yolda kalıyor. Bu aralığın süresi ve o
  sıradaki sorgu süresi ayrıca ölçülmedi.
- **Kapanış:** `maintain_idle`'dan hemen sonra kapatan uygulamada iş
  kapanışa kayıyor; toplam süre değişmiyor.
