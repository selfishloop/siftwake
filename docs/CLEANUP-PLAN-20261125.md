# Kod temizliği — envanter ve plan (onaylandı 25 Kasım; uygulandı, bkz. CLEANUP-20261125.md)

25 Kasım. Kullanıcı gözlemi: denenen prototipler kodda kalmış, kod
spagettileşmiş. Ürün beta öncesi; geriye dönük API uyumluluğu gerekmiyor.
**Disk biçimi uyumluluğu korunur:** eski veritabanları açılmaya devam eder.

## Envanter (bugünkü durum, `7a89dd8`)

| | Sayı |
| --- | --- |
| `src` | yaklaşık 36 bin satır, 46 dosyada `bounded-engine` koşulu |
| Cargo özellik bayrağı | 45 |
| `#[cfg(feature = …)]` kullanımı | 1.500'ün üstünde |
| `examples/` | 31 program |
| `tests/` | 19 dosya |
| `tools/` | 212 Python, 44 PowerShell, 3 JS betiği; 4 Rust aracı |
| Test profili | 5 (her biri tam test turu) |

### Özellik bayrakları

**A. Varsayılanın yapı taşları (19 bayrak):** `bounded-engine`, `sealed-open`,
`compressed-postings`, `word-dictionary`, `sorted-fields`, `direct-slot`,
`grouped-read`, `paged-metadata`, `streaming-open`, `streaming-metadata`,
`merge-postings`, `compact-delta-postings`, `delta-bitmaps`, `write-*` (6).

- Hepsi varsayılan profilde zaten açık. Ayrı bayrak olmalarının nedeni
  geçmişteki "birini kapatıp ölç" deneyleriydi.
- `write-pipeline` hiçbir yerde kullanılmıyor.

**B. Eski adlar (18 takma ad):** `experimental-direct-slot` …
`experimental-builder-budget`. Yalnız eski betikler için duruyor.

**C. Deneyler (5 bayrak) — hiçbiri bugün derlenmiyor:**

| Bayrak | Yer | Durum |
| --- | ---: | --- |
| `experimental-wal-delta` | 78 | Ölçüldü, varsayılana alınmadı. Testi derlenmiyor. |
| `experimental-shared-documents` | 43 | Varsayılan değil. Kütüphane bile derlenmiyor. |
| `experimental-shared-delta-text` | 14 | Ölçüm kapılarını geçemedi. Testleri derlenmiyor. |
| `experimental-rkyv-payload` | 24 | Reddedildi. Testi derlenmiyor. `rkyv` bağımlılığı bunun için. |
| `experimental-wal-sync-control` | 20 | Commit'i diske senkronlamadan yazan ölçüm ayarı. Örneği derlenmiyor. |

**D. Tanı bayrakları (2):**

| Bayrak | Yer | Durum |
| --- | ---: | --- |
| `diagnostic-timing` | 372 | İç süre sayaçları. Örnekleri derlenmiyor. |
| `diagnostic-memory` | 34 | Commit bellek gözlemcisi. Örnekleri derlenmiyor. |

Son aylarda ölçümler dış araçla yapılıyor: duvar saati ve Windows private
commit.

**E. Referans motor (`--no-default-features`):**

- Eski, sınırsız bellekli motor.
- `not(feature = "bounded-engine")` ile 62 yerde ayrı kod yolu.
- 125 test bu profilde ayrıca koşuyor.
- Okunabilen bütün disk biçimleri (SEG04/05/06, manifest 3/4) varsayılan
  motorda zaten okunuyor. Referans motor uyumluluk için gerekli değil.
- `tools/native_sqlite` ve `tools/ram_text_probe` bu profille derleniyor.
  Yalnız `StoredDocument` / `Page` tiplerini kullanıyorlar, motoru
  kullanmıyorlar.

### Kod içindeki prototip yollar

`siftwake::diag` (7 trait, 94 fonksiyon). İçinde ürün aramasının
alternatifleri var:

- `search_direct_slots`, `search_grouped_slots`, `search_into`;
- `search_first_*` varyantları;
- `attach_payload_benchmark`.

Yalnız eski örnekler ve birkaç test kullanıyor. Bakım fonksiyonlarının bir
kısmı (`compact`, `reclaim_obsolete`, `prepare_*`) testlerde gerçekten
kullanılıyor; bunlar kalmalı.

### Örnekler ve araçlar

- **`examples/` (31):** son belgelerde (Kasım) yalnız `measure_churn`,
  `measure_cold_case`, `measure_key_pool`, `repair_block3a`,
  `reclaim_obsolete`, `repack_index_cache` geçiyor. Diğer 25'i eski
  deneylerin ölçüm programları.
- **`tools/`:**
  - **Güncel düzenekte kullanılanlar:** `native_sqlite`, `native_tantivy`,
    `bench_support` (`churn.rs` ve corpus okuyucu) ve soğuk açılış ETW
    profili (`run-fdb-cold-etw.ps1`, `.wprp`).
  - **Diğerleri:** 212 Python betiğinin neredeyse tamamı eski tek seferlik
    ölçüm ve denetim betikleri. AGENTS.md'ye göre bugünkü kurallara
    uyarlanmadan çalıştırılamıyorlar.
- **Hepsi git geçmişinde kalır;** silinen her şey gerektiğinde geri
  getirilebilir.

## Önerilen adımlar

Her adım ayrı commit. Her adımda:

- **Testler:** testler, `fmt` ve Clippy; kesilme, bozulma ve süreç
  sonlandırma testleri mevcut haliyle koşar.
- **Gerileme ölçümü:** 50k üzerinde, temizlikten önceki commit'e karşı.
  - Kapsam: ingest, açılış ve 41 ilk sayfa sorgusu (`Prefix` + `Full`,
    `Substring` + `Full`).
  - Kural: sayfalar bayt bayt aynı, süreler ve RAM %5 içinde.
- **Ayrıca raporlanacak:** derleme süresi ve kod satırı farkı.

1. **Deneyler ve eski adlar (C + B).** 5 deney bayrağı, kodları, testleri
   (`wal_delta.rs`, `rkyv_payload.rs`), örnekleri ve `rkyv` bağımlılığı
   silinir; 18 takma ad da gider. Varsayılan davranış değişmez. Küçük
   adım.
2. **Örnekler ve araçlar.**
   - **`examples/`:** yukarıdaki 6 güncel program ve kullanıcıya yönelik
     örnekler (`linked_search`, `requests/`) kalır, gerisi silinir.
   - **`tools/`:** güncel düzenek kalır, eski betikler silinir.
   - **`bench_support`:** silinen örneklerin yardımcıları temizlenir.
3. **Yapı taşı bayrakları (A).** 19 bayrak kalkar ve kodları koşulsuz
   olur; Cargo.toml'da yalnız `default = []` kalır. İş mekanik ama geniş.
   Test profilleri 5'ten 2'ye iner: varsayılan ve C ABI.
   - **`Options` ayarları:** `derived_indexes`, `sorted_fields` gibi çalışma
     zamanı ayarları kalır.
   - **Derleme zamanında kapatılamayanlar:** sözlük ve SEG06. Kapatmak için
     `Options` kullanılır.
4. **Referans motor (E).** `not(bounded-engine)` yolları silinir.
   `native_sqlite` ve `ram_text_probe` varsayılan özelliklerle derlenir.
   Depolama ve kurtarma kodu etkilendiği için kesilme ve süreç sonlandırma
   testleri ayrıca raporlanır.
5. **Tanı bayrakları (D)** (karar 3).
6. **`diag` sadeleştirmesi.**
   - **Silinecekler:** alternatif arama yolları (`search_direct_slots`,
     `search_grouped_slots`, `search_into`, `attach_payload_benchmark` …)
     ve onları kullanan testler. Bu testler ürün yolunu değil prototipi
     sınıyor.
   - **Kalacaklar:** testlerin gerçekten kullandığı bakım ve bilgi
     fonksiyonları.

Adım 3 ve 4 en büyükleri. Diğerleri küçük ya da orta.

## Kapsam dışı

- **Disk biçimi ve kalıcı veri:** değişmez. 0.1 fixture'ları ve
  uyumluluk testleri kalır.
- **Raporlar (`docs/`):** dokunulmaz. Yalnız güncel belgelerdeki
  (ENGINE, ARCHITECTURE, GETTING-STARTED, CLI) bayrak ve profil anlatımları
  güncellenir.
  - ARCHITECTURE.md 1.500 satırı aşan bir günlüğe dönüşmüş; sadeleştirmesi
    ayrı bir iş olabilir.
- **İzlenmeyen dosyalar:** `src.zip` ve `tools/ram_text_probe/target/`
  dokunulmaz.
- **Ürün davranışı:** API değişmez; yalnız `diag` küçülür.

## Onay için kararlar

1. **Referans motor (`--no-default-features`):**
   - **(öneri) Silinsin.** Uyumluluk için gerekmiyor. Kaba kuvvet model
     testleri bağımsız doğruluk kontrolünü zaten sağlıyor. 62 ayrı kod yolu
     ve bir test profili gidiyor.
   - Ya da kalsın: bağımsız ikinci bir motor olarak test edilmeye devam
     eder.
2. **Yapı taşı bayrakları:**
   - **(öneri)** Hepsi kalksın; derleme zamanı seçenek kalmasın.
   - Ya da `word-dictionary` ve `sorted-fields` isteğe bağlı kalsın, daha
     küçük bir derleme isteyenler için.
3. **Tanı bayrakları:**
   - **(öneri)** `diagnostic-timing` ve `diagnostic-memory` silinsin. 372
     iç sayaç kodu okumayı en çok zorlaştıran şey ve bugün derlenmiyor.
     Ölçüm dış araçla yapılıyor.
   - Ya da bir `diagnostics` bayrağında birleşsin ve onarılsın. Daha uzun
     sürer.
4. **`experimental-wal-sync-control`** (senkronsuz commit ölçüm ayarı):
   - **(öneri)** Silinsin; veri kaybı riski taşıyan bir ayar ve
     kullanılmıyor.
   - Ya da `Options` içinde belgelenmiş bir ayar olarak kalsın.
5. **Eski betikler ve örnekler:**
   - **(öneri)** Silinsin; git geçmişinde duruyor.
   - Ya da `tools/archive/` altına taşınsın.
