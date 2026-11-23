# Açılış, yazma, bakım ve ayar API'sinin sadeleştirilmesi — plan (onaylandı)

23 Kasım. Kullanıcı kararı: arama API'si tek fonksiyona indi (`9897f4a`);
sıradaki iş, aynı dağınıklığın açılış, yazma, bakım ve ayarlarda
giderilmesi. Kod paket paket büyümeden, BM25'ten önce.

Beta öncesi: **geriye dönük API uyumluluğu gerekmiyor**, eski adlar
sarmalayıcı olarak kalmıyor. **Disk biçimi değişmiyor.**

## Bugün

`Database`'in arama dışında yaklaşık 60 public fonksiyonu var. Sayılar,
tests, examples, tools ve capi içindeki çağrı yerleri.

| Grup | Fonksiyonlar (çağrı) | Sorun |
| --- | --- | --- |
| Açılış | `open` (414), `open_with_options` (14), `open_strict` (34), `open_strict_with_options` (2), `open_deferred` (18), `open_record_reads` (12), `open_sealed` (19), `OpeningDatabase::open_for_search` (6) | Doğrulama biçimi fonksiyon adında. `open_sealed`, `sealed-open` derlemesinde `open`'ın aynısı. Seçenekle açılabilen yalnız iki biçim var. |
| Yazma | `commit(Vec)` (252), `commit_streamed(iter)` (59), `commit_streamed_chunks` (3) | İlk ikisi aynı işi iki bellek yoluyla yapıyor; önerilen yol ikincisi, kısa adlı olan birincisi. |
| Bakım | `poll_maintenance` (9), `maintenance_step(budget)` (1), `maintain_idle` (44), `flush` (170), `compact` (41), `start_compaction` (18), `poll_compaction` (5), `wait_for_compaction` (69), `reclaim_obsolete` (16), `start_revision_reclamation` (20), `revision_reclamation_running`, `prepare_word_indexes` (12), `prepare_open_checks` (9), `prepare_record_reads` (6), `repack_index_cache`, `wait_for_derived_indexes` | Uygulamanın ihtiyacı üç tanesi; diğerleri ölçüm ve testler için. İki "adım" fonksiyonu var. |
| Ayar | `set_derived_indexes` (5), `set_revision_reclamation` (18), `set_streamed_wal_layer` (26), `set_wal_sync`, `set_query_visibility_pruning` (2), `set_revision_maintenance_responsive` (1) | Açtıktan sonra çağrılıyor; `sorted_fields` gibi açılış seçeneği olmaları gerekiyor. |
| Bilgi ve teşhis | `stats`, `content_stats`, `content_stats_detailed`, `word_index_bytes`, `order_index_bytes`, `sorted_index_bytes`, `segment_liveness`, `index_memory_layout`, `diagnostic_mask_pair`, `diagnostic_run_owners`, `hybrid_wait_reference_for_diagnostics`, `snapshot_mask_reference_for_diagnostics`, `start_write_profile`, `take_write_profile`, `attach_payload_benchmark`, `pending_source_checks`, `readers_active`, `acquire_timed`… | Uygulama API'siyle aynı seviyede duruyor. |

## Hedef

```rust
let mut db = Database::open(dir)?;                       // varsayılanlar
let mut db = Database::open_with_options(dir, Options {  // her seçenek burada
    check: Check::Sealed,           // Sealed | Strict | Deferred
    sorted_fields: vec!["mtime".into(), "size".into()],
    derived_indexes: true,
    revision_reclamation: true,
    ..Options::default()
})?;

db.commit(mutations)?;              // Vec, iterator ya da Result iterator'ı; atomik
db.commit_chunked(mutations)?;      // bilinçli olarak atomik değil
db.search(&q)?;
db.get(&key)?;
db.poll_maintenance(budget)?;       // yazmalar arasında tek adım
db.maintain_idle()?;                // boşta her şey
db.wait_for_derived_indexes()?;     // önbellekleri bekle (test, kıyas)
db.flush()?;                        // deltayı run'a yaz (C ABI'de var)
db.check_integrity()?;              // tam doğrulama
db.stats()?;
let snap = db.snapshot_reader()?.acquire()?;
```

## Değişiklikler

### Açılış

- **Kalanlar:** `open(dir)` ve `open_with_options(dir, options)`.
- **`Options::check: Check`** (yeni):
  - `Sealed` (varsayılan, `sealed-open` derlemesinde): bugünkü `open`.
  - `Strict`: bugünkü `open_strict`.
  - `Deferred`: bugünkü `open_deferred`.
  - `sealed-open` olmayan derlemede varsayılan `Strict`; `Sealed` istenirse
    `Invalid`.
- **`Options::record_reads: bool`** (yeni, varsayılan `false`): bugünkü
  `open_record_reads` = `Deferred` + `record_reads`. `Deferred` dışında
  `true` verilirse `Invalid`.
- **Kalkanlar:** `open_strict`, `open_strict_with_options`, `open_deferred`,
  `open_record_reads`, `open_sealed`.
- **`OpeningDatabase::open_for_search`** (arka planda doğrulayan oturum):
  ayrı bir tip döndürüyor ve "conservative prototype" olarak işaretli.
  Karar 2'ye bakın.

### Yazma

- **Tek `commit`:** `Vec<Mutation>`, `Mutation` iterator'ı ve
  `Result<Mutation>` iterator'ı kabul eder. İçeride:
  - `bounded-engine` derlemesinde bugünkü `commit_streamed` yolu;
  - bayraksız derlemede bugünkü `commit` yolu.
- **Eski sahipli yol** (`commit(Vec)` içi): `diag`'a `commit_owned` olarak
  iner; ölçüm script'leri kıyas için kullanabilir.
- **`commit_streamed_chunks`** → `commit_chunked`. Atomik değil; rapor ve
  hata davranışı aynı.
- **Risk:** bugün 252 çağrı sahipli yoldan gidiyor; birleşince bunlar
  streamed yoldan gider. Sınırlar farklı:
  - streamed: 1–10.000 mutasyon, 256 KiB kayıt, 64 MiB çerçeve;
  - sahipli: kendi sınırları.

  Bu davranış değişikliği olduğu için yazma ölçümü gerekiyor (aşağıda).
  Karar 1.

### Bakım

- **Uygulamaya kalanlar:**
  - `poll_maintenance(budget) -> MaintenanceStep`: bugünkü
    `maintenance_step(budget)`. Bugünkü bütçesiz `poll_maintenance` →
    `poll_maintenance(Duration::MAX)`.
  - `maintain_idle`, `wait_for_derived_indexes`.
  - `flush`: C ABI `sw_content_flush` kullanıyor.
  - `check_integrity`: uygulamanın isteyebileceği tam doğrulama.
- **`diag`'a inenler** (`DiagnosticMaintenance`):
  - birleştirme: `compact`, `start_compaction`, `poll_compaction`,
    `wait_for_compaction`;
  - `reclaim_obsolete`; `maintain_idle` zaten temizlik yapıyor;
  - eski sürüm temizliği: `start_revision_reclamation`,
    `revision_reclamation_running`;
  - önbellek hazırlığı: `prepare_word_indexes`, `prepare_open_checks`,
    `prepare_record_reads`, `repack_index_cache`.

### Ayarlar

- **`Options`'a girenler:**
  - `derived_indexes: bool` (varsayılan `true`) ← `set_derived_indexes`;
  - `revision_reclamation: bool` (varsayılan `true`) ←
    `set_revision_reclamation`;
  - `streamed_wal_layer: bool` (varsayılan `false`) ←
    `set_streamed_wal_layer`;
  - `wal_sync: bool` (`experimental-wal-sync-control` derlemesinde,
    varsayılan `true`) ← `set_wal_sync`.
- **Oturum içinde değiştirme:** testler ve ölçümler bu ayarları oturum
  içinde açıp kapatıyor (örnek: `set_streamed_wal_layer` 26 çağrı). Aynı
  adlı setter'lar `diag`'da (`DiagnosticSettings`) kalır. Uygulama yalnız
  `Options` görür.
- **Yalnız `diag`'da kalanlar** (deney anahtarları):
  `set_query_visibility_pruning`, `set_revision_maintenance_responsive`.

### Bilgi ve teşhis

- **Uygulamaya kalanlar:** `stats`, `sequence`, `generation`,
  `document_count`, `get`, `visit_keys`, `sorted_fields`,
  `snapshot_reader`.
- **Önbellek boyutları:** `word_index_bytes`, `order_index_bytes` ve
  `sorted_index_bytes` `Stats` içine alan olarak girer, ayrı fonksiyonlar
  kalkar.
- **`diag`'a inenler** (`DiagnosticInfo`): `segment_liveness`,
  `index_memory_layout`, `diagnostic_*`, `*_for_diagnostics`,
  `start_write_profile`, `take_write_profile`, `attach_payload_benchmark`,
  `pending_source_checks`, `readers_active`, `SnapshotReader::acquire_timed`,
  `publication_stats`.
- **C ABI'nin kullandıkları:** `content_stats` ve `content_stats_detailed`.
  C ABI aynı crate ailesinde olduğu için `diag` üzerinden çağırır; C
  imzaları değişmez.

## Uygulama adımları

Her adım ayrı derlenir, test edilir ve gerekirse ayrı commit olur.

1. **Açılış:** `Check`, `record_reads`, tek `open_with_options` doğrulaması;
   eski açılış fonksiyonlarının çağrı yerlerinin taşınması.
2. **Ayarlar:** yeni `Options` alanları ve `DiagnosticSettings`.
3. **Bakım ve teşhis:** `poll_maintenance(budget)`, `DiagnosticMaintenance`,
   `DiagnosticInfo`, `Stats` alanları.
4. **Yazma:** tek `commit` ve `commit_chunked` (karar 1'e göre).
5. **Belgeler:** API, CLI, başlangıç kılavuzu, mimari, açık işler.

## Testler ve ölçüm

- **Testler:**
  - Her açılış biçimi için mevcut testler yeni seçenekle aynen geçmeli;
    sealed, strict, deferred ve record reads davranışları değişmiyor.
  - Yeni: geçersiz birleşimler `Invalid` dönmeli. Örnekler: `record_reads`
    `Deferred` dışında; `sealed-open` olmayan derlemede `Sealed`.
  - Yeni: `Options` ile verilen her ayarın, eski setter'la aynı etkiyi
    yaptığı test edilir.
  - Beş profil: varsayılan; `bounded-engine` + `sealed-open`; aynısı +
    SEG06 + sözlük; bayraksız; C ABI. Hepsi `-p` ile paket bazında koşulur
    (`--workspace` özellik birleştirmesi yüzünden).
  - Her profilde `cargo fmt --check` ve Clippy `-D warnings`.
- **Depolama ve kurtarma:** açılış biçimleri doğrulama yollarını seçiyor.
  Mevcut kesilme, bozulma ve süreç sonlandırma testleri (strict, sealed,
  deferred, opening) yeni seçenekle koşar; yeni kod yolu eklenmez.
- **Hız regresyon kontrolü** (50k, mevcut corpus, geçici çalışma alanı,
  ABBA, `9897f4a` ile karşılaştırma):
  - açılış süresi: sealed ve strict;
  - ingest süresi ve tepe private commit;
  - 41 sorgu turu.

  Kabul: fark %5 içinde. Karar 1'de birleşik `commit` seçilirse, sahipli
  yoldan streamed yola geçen çağrılar için 50k `commit(Vec)` ingest'i de
  eski sahipli yolla karşılaştırılır.

## Kararlar (23 Kasım, kullanıcı)

1. **`commit`:** tek `commit`. `bounded-engine` derlemesinde streamed yol;
   sahipli yol `diag`'da. Yazma ölçümüyle doğrulanır.
2. **`OpeningDatabase::open_for_search`:** testleriyle birlikte tamamen
   kaldırılır. Onunla birlikte kalkanlar:
   - `OpeningFailure`;
   - `Page::validation` ve `ValidationStatus`. Yalnız bu oturum `Pending` ya
     da `RebuildRequired` döndürüyordu; diğer bütün yollar `Verified`
     dönüyor.
3. **Önbellek boyutları:** `Stats` içinde alan olur.
4. **Açılış fonksiyonu sayısı:** iki fonksiyon, `open(dir)` ve
   `open_with_options(dir, options)`. Ayarlar struct yazımıyla
   (`..Options::default()`) verilir; builder şimdilik eklenmiyor.

Plan bu kararlarla onaylandı (23 Kasım).

5. **Belge sınırı (uygulama sırasında çıktı):** tek `commit` akış yolunu
   kullanıyor. Akış yolu belge başına en çok 256 KiB kabul ediyor; eski
   sahipli yol 2 MiB kabul ediyordu.
   - Kullanıcı kararı: 256 KiB **geçici olarak** kabul; büyük belge desteği
     sonraki işlerde mutlaka yapılacak.
   - Sahipli yol `diag::DiagnosticWrite::commit_owned` olarak kalıyor.
     Sahipli yolun dosya düzenini ya da büyük batch'lerini bilerek test eden
     testler onu kullanıyor.
