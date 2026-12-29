# API haritası

Bütün genel fonksiyonlar ve seçenekleri, tek sayfada. Hangi çağrının hangi
kod yoluna gittiği ve onu sınayan testler [PATHS.md](PATHS.md)'de; ayrıntılı
API sözleşmesi [API.md](API.md)'de, JSON protokolü [PROTOCOL.md](PROTOCOL.md)'de.

Durum: 28 Kasım 2026, `a9ae393`. Bir genel fonksiyon ya da seçenek değişince
bu dosya da güncellenir.

## Genel yapı

```text
 Rust API          C ABI (sw_*)          CLI / JSON protokolü
     \                  |                      /
      +-----------  Database  ----------------+
      |   açma  |  yazma  |  okuma  |  bakım  |
      +-----------------------------------------+
        WAL + manifest      run .fdb         türetilmiş önbellekler
          (kaynak)          (kaynak)     (.idx, sözlük, sıralama, mühür)
```

Kalıcı veri yalnız `.fdb` ve `.ready` dosyalarındadır; geri kalan her şey
kaynaktan yeniden kurulabilen önbellektir. Dosya düzeni:

| Dosya | İçerik | Tür |
| --- | --- | --- |
| `generation-N.ready` | yayınlanmış manifest: geçerli run'lar | kaynak |
| `generation-N.fdb` | aktif WAL | kaynak |
| `LOCK` | tek yazıcı kilidi | — |
| `run-N.fdb` | belgeler, CRC'li çerçeveler | kaynak |
| `run-N.idx` | trigram ve alan posting'leri, kayıt dizini | türetilmiş |
| `run-N.records04.idx` | kayıt sayfaları | türetilmiş |
| `run-N.words.idx` | kelime sözlüğü (SWWRD003) | türetilmiş |
| `run-N.order.idx` | mtime sıralaması | türetilmiş |
| `run-N.seal.idx` | mühür (hızlı açılış) | türetilmiş |
| `run-N.masks.idx` | bu parçaya kadarki parçalarda gizli belgeler (SWMSK001, hızlı açılış) | türetilmiş |
| `run-N.sort-XXXXXXXX.idx` | alan sıralama önbelleği | türetilmiş, isteğe bağlı |

## Açma

`Database::open(path)`, `Database::open_with_options(path, Options)`.

| `Options` alanı | Varsayılan | Ne yapar |
| --- | --- | --- |
| `check` | `Check::Sealed` | `Sealed`: mühürden açar, okurken doğrular. `Strict`: açılışta her run'ı baştan doğrular. |
| `sorted_fields` | `["mtime"]` | `Sort::Field` ile sıralanabilecek tamsayı alanları, en fazla 8; her biri için arka planda sıralama önbelleği. |
| `derived_indexes` | `true` | Bakımda kelime sözlüğü ve sıralama önbelleklerini kurar. |
| `revision_reclamation` | `true` | Eskimiş sürümlerin yerini otomatik geri kazanır. |
| `large_merges` | `true` | Sekiz dolu run (100 bin belge ya da 64 MiB) birikince bakım onları tek büyük run'a birleştirir. İkinci kopya kadar boş yer ister, yoksa dokunmaz. |
| `streamed_wal_layer` | `true` | Hafif WAL katmanı (aşağıda). `false`: her commit kendi run'ını yazar. |
| `max_delta_keys` | 10.000 | Hafif katmanın anahtar sınırı. |
| `max_delta_bytes` | 16 MiB | Hafif katmanın bayt sınırı. |

`Options::with_delta_limits(keys, bytes)` son ikisini ayarlar, gerisi
varsayılan. Açılışta son yayınlanmış run'dan sonraki WAL çerçeveleri, ayar
ne olursa olsun hafif katmana yüklenir (kurtarma).

## Yazma

`commit(mutations) -> sequence`: tek yazma fonksiyonu, atomik. `Vec<Mutation>`
ya da `Mutation` / `Result<Mutation>` veren bir iterator alır; bir `Err` commit'i
yazılmadan durdurur.

| Parça | Anlamı |
| --- | --- |
| `Mutation::Put { document, guard }` | ekle ya da değiştir |
| `Mutation::Delete { key, guard }` | sil |
| `Guard::Any` (varsayılan) | koşulsuz |
| `Guard::Missing` | yalnız anahtar yoksa; varsa `Conflict` |
| `Guard::Version { version }` | yalnız mevcut sürüm buysa |

`Document`: `key` (`scope`, `collection`, `id`), `title`, `text`, `fields`
(JSON değerleri), `links` (aynı scope'taki anahtarlar).

Sınırlar: commit başına 1–10.000 değişiklik, belge ≤32 MiB, WAL çerçevesi
≤64 MiB, anahtarlar ≤1 MiB, indeks tahmini ≤4 MiB (büyük belgeyle 24 MiB).

```text
commit(mutations)
  |
  +-- küçük ve streamed_wal_layer açık?  (≤128 değişiklik, ≤8 MiB,
  |                                        katmanda ≤2.048 anahtar, WAL ≤64 MiB)
  |      evet -> hafif WAL katmanı: yalnız WAL fsync (~2 ms)
  |              -> 256 anahtar / 8 MiB'da arka plan flush -> run
  |      hayır -> run yolu: yeni run + manifest (~10-40 ms)
  |
  +-> run'lar + manifest -> merge (4 benzer run, ≤64 MiB), sözlük, sıralama
```

`commit_chunked(mutations)`: girdiyi ≤32 değişiklik / 512 KiB parçalara bölüp
her parça için `commit` çağırır. Atomik değildir; bir hata önceki parçaların
sequence'leriyle raporlanır.

## Okuma

- `get(key) -> Option<StoredDocument>`
- `search(query)`, `search_cancellable(query, &CancelToken) -> Page { total, sequence, hits }`

| `Query` alanı | Varsayılan | Seçenekler |
| --- | --- | --- |
| `scope` | zorunlu | `shared` ya da `user:<id>` |
| `collection` | yok | bir koleksiyona sınırlar |
| `text` | boş | terimler VE ile, başlık ve metinde |
| `matching` | `Prefix` | `Word`: tam kelime. `Prefix`: kelime başı ("kitap" → "kitaplarımızdan"). `Substring`: her yerde ("tal" → "kartal"). |
| `exact` | boş | alan = değer |
| `ranges` | boş | tamsayı alanı aralığı: `field`, `min`, `max` |
| `linked_to` | yok | bu anahtara link veren belgeler |
| `sort` | `Key` | `Key`: anahtar sırası. `Field { name, Asc/Desc }`: `sorted_fields` içindeki alan. |
| `count` | `Fast` | `Fast`: sayfa dolunca durur; `total` kesin ya da kanıtlı alt sınır (`AtLeast`). `Exact`: hepsini sayar. |
| `offset`, `limit` | 0, 50 | sayfalama |
| `hits` | `Full` | `Full`: belgenin tamamı. `Keys`: yalnız anahtar ve sürüm. |

Yönlendirme:

| Sorgu | Yol | Kod |
| --- | --- | --- |
| `Sort::Key`, `Count::Fast`, offset 0, limit 1..200 | ilk sayfa | `search_first_mode` |
| `Sort::Key`, offset + limit ≤ 4.096 | tam sayım, gruplu sayfa | `search_exact` → `grouped_slots_page` |
| `Sort::Key`, offset + limit > 4.096 | tam sayım, doğrudan sayfa | `search_exact` → `direct_slots_page` |
| `Sort::Field`, `Count::Fast`, offset 0, limit 1..200 | alan sırası | `search_ranked` |
| `Sort::Field` + `Count::Exact`, ya da listede olmayan alan | `Invalid` | `search_routed` |
| `Sort::Relevance`, limit 1..1.000, offset + limit ≤ 4.096 | en ilgili önce, eşit puanda anahtar sırası | `search_relevance` |

Her run'da ve hafif katmanda: harf/rakamdan oluşan terim kelime sözlüğünden
(`Word`/`Prefix` ≥2 karakter, `Substring` ≥3), diğerleri trigram ya da kısa
terim kapsamasından; gerekirse aday belge metniyle doğrulanır.

İptal: `CancelToken::new()`, `with_timeout(süre)`, `cancel()`, `is_cancelled()`.
Arama her 256 adayda, 64 yığın adımında ve sayfa okumaları arasında bakar.

Eşzamanlı okuma: `snapshot_reader() -> SnapshotReader`, `acquire() -> Snapshot`.
`Snapshot`: `get`, `search`, `search_cancellable`, `visit_keys`, `sequence`,
`generation`, `document_count`, `release`. Yazıcı commit atarken okuyucu sabit
bir görüntü görür.

## Bakım

| Fonksiyon | Ne yapar | Ne zaman |
| --- | --- | --- |
| `poll_maintenance(budget)` | tek adım: merge kurma, yayınlama, temizlik. `Idle` / `Progressed` / `Pending` | yazmalar arasında |
| `maintain_idle()` | hafif katmanı flush, merge'leri bitirme, yayınlama, mühür, eski dosyaları silme, sözlük kurulumunu başlatma | boşta, kapanmadan önce |
| `wait_for_derived_indexes()` | sözlük ve sıralama kurulumunu bekler | toplu yükleme, ölçüm |
| `start_merge_all()`, `merge_all()` | bütün run'ları olabildiğince az run'a birleştirir; ilki hemen döner, işi `poll_maintenance` yürütür | büyük yüklemeden sonra ya da arada bir; bakım yalnız sekiz dolu run birikince kendiliğinden birleştirir (`large_merges`) |
| `flush()` | hafif katmanı hemen run'a döker | katman açıkken |
| `check_integrity()` | bütün dosyaları baştan doğrular | şüphe durumunda |

Merge'ler commit'lerin içinden de kendiliğinden başlar.

## Bilgi

- `stats()`: `documents`, `sequence`, `generation`, `log_bytes`,
  `disk_index_bytes`, `disk_posting_entries`, `delta_keys` (hafif katman),
  `segments` (run sayısı), `compaction_running`, `source_bytes`,
  `word_index_bytes`, `order_index_bytes`, `sorted_index_bytes`.
- `sorted_fields()`
- `is_poisoned()`: yazma hatasından sonra tutamaç zehirlenir; yeniden açılır.

## C ABI (`capi`, `sw_*`)

| Fonksiyon | Karşılığı |
| --- | --- |
| `sw_content_open`, `sw_content_close` | `open` |
| `sw_content_upsert`, `sw_content_upsert_batch` | `commit` (Put) |
| `sw_content_remove`, `sw_content_remove_batch` | `commit` (Delete) |
| `sw_content_get`, `sw_content_doc_stat`, `sw_content_list_doc_ids` | `get`, `get_fields`, anahtar listesi |
| `sw_content_search`, `sw_content_search_with` (`mtime`/`size` aralığı: `ranges`) | `Snapshot::search_cancellable` |
| `sw_content_flush`, `sw_content_tick` | `flush`, `poll_maintenance` |
| `sw_content_stats`, `sw_content_stats_detailed` | sayaçlar |
| `sw_content_last_error`, `sw_abi_version`, `sw_engine_version` | hata, sürüm |

## CLI ve araçlar

- `fdb`: satır satır JSON komutları (`put`, `commit`, `get`, `search`,
  `stats`, `flush`, `compact`, `poll_compaction`, `wait_compaction`);
  [PROTOCOL.md](PROTOCOL.md).
- `siftwake-import-sdb`: SDB verisini aktarır.

## Yalnız ölçüm ve test (`siftwake::diag`)

Uygulamalar kullanmaz.

| Trait | Fonksiyonlar |
| --- | --- |
| `DiagnosticSearch` | `search_first_with_execution`, `search_first_cancellable`, `search_direct_slots`, `search_grouped_slots` |
| `DiagnosticSnapshot` | `search_with_waits` |
| `DiagnosticMaintenance` | `compact`, `start_compaction`, `poll_compaction`, `wait_for_compaction`, `reclaim_obsolete`, `start_revision_reclamation`, `revision_reclamation_running`, `prepare_word_indexes`, `prepare_open_checks`, `repack_index_cache`, `maintenance_tick` |
| `DiagnosticSettings` | `set_derived_indexes`, `set_revision_reclamation`, `set_streamed_wal_layer`, `set_revision_maintenance_responsive` |
| `DiagnosticInfo` | `segment_liveness`, `index_memory_layout`, `content_stats`, `content_stats_detailed`, `snapshot_publication_stats`, `start_write_profile`, `take_write_profile` |

## Hafif WAL katmanı

Ayrı bir fonksiyon değil, `commit`'in içindeki ikinci dal. 31 Ekim'de
(`51f96e2`) tekli güncellemenin görünürlük süresi için eklendi: 16 Kasım
kıyasında p95 143 ms'ye karşı Tantivy 81 ms'ydi; katmanla ~2 ms.

- 0.4.0'dan beri varsayılan; `Options::streamed_wal_layer = false` ya da
  C ABI'de `SW_OPEN_DIRECT_COMMITS` kapatır. Diag'daki
  `set_streamed_wal_layer` testlerin oturum ortasında açıp kapaması için.
- Birim testlerinde (`cfg(test)`) varsayılan kapalıdır, çünkü commit'in
  yazdığı run'a bakarlar; varsayılanı `tests/` ve C ABI testleri dener.
- Dolu disk commit'i reddederse yarım çerçeve günlükten geri alınır ve oturum
  sürer. Eşitleme (fsync) hatasında commit'in durumu belirsizdir: `Poisoned`.
- Kod kurtarmada her zaman kullanılır: açılışta WAL'daki yayınlanmamış
  commit'ler bu katmana yüklenir.
- 8 MiB'ı aşan commit katmana girmez ve filtre de kurmaz: 31 MB'lık belgede
  süreç tepesi 121 → 76 MB, doğrudan commit ile aynı (24 Aralık, Linux).
