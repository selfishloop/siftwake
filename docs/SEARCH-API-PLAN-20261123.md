# Tek arama fonksiyonu ve bildirilen sıralama alanları — plan (onaylandı, uygulandı)

23 Kasım. Kullanıcı kararları:

1. Arama fonksiyonu sayısı kafa karıştırıyor. Tek giriş noktası olsun.
2. Beta öncesi: **geriye dönük API uyumluluğu gerekmiyor.** Eski adlar
   sarmalayıcı olarak kalmayacak, doğrudan kaldırılacak.
3. Sıralama önbelleğinin ne zaman kurulacağı açık olsun. İlk sorgudaki
   gizli otomatik kayıt kalksın.

Bu iş BM25'ten önce yapılacak. Alaka puanı yeni bir fonksiyon olarak değil,
`Sort::Relevance` olarak eklenecek.

## Bugün

Tek motor yolu var: aday bul, görünürlük maskesi, doğrula, sırala/kes.
Dışarıya açılan yüz ise ölçümler ve deneylerle büyüdü.

| Yer | Arama fonksiyonları |
| --- | --- |
| `Database` | `search`, `search_into`, `search_cancellable`, `search_with_execution`, `search_first`, `search_first_with_execution`, `search_first_cancellable`, `search_first_hybrid`, `search_first_hybrid_cancellable`, `search_recent`, `search_recent_cancellable`, `search_sorted`, `search_sorted_cancellable`, `search_direct_slots`, `search_grouped_slots` (15) |
| `SnapshotReader` | Yukarıdakilerin çoğu + `search_with_waits` (15) |
| `open_for_search` | `search_first`, `search_first_with_execution` |
| C ABI | `sw_content_search` → içeride `search_first_hybrid_cancellable(q, 200)` |

**Aynı işi yapan çiftler:**

- **`search_first_hybrid` ile `search_first`:** aynı sonucu veriyor. Fark
  yalnız doğrulamanın seri mi paralel mi yapıldığı. Bu, motorun vermesi
  gereken bir karar.
- **`search_recent(q)`:** `search_sorted(q, "mtime", Desc)` ile birebir aynı.
- **`search` ile `search_first`:** ikisi de anahtar sırasında. Fark yalnız
  toplamın tam sayılıp sayılmaması ve `offset` desteği.

**Sıralama önbelleğinin kurulma kuralı bugün iki parçalı:**

- `mtime`: `Options::mtime_order` (varsayılan açık).
- Diğer alanlar: ilk `search_sorted` çağrısı alanı **gizlice** kaydediyor (en
  çok 8). Sonraki `maintain_idle` dosyayı arka planda kuruyor.
  - Yanlış yazılmış bir alan adı da slot harcıyor.
  - İlk sorgunun yavaş, ikincisinin hızlı olmasının nedeni dışarıdan
    görünmüyor.

## Yeni API

```rust
pub enum Sort {
    /// Anahtarın bayt sırası. En ucuz sıra; varsayılan.
    Key,
    /// Tam sayı alanın değeri; eşitlikte anahtar sırası,
    /// değeri olmayanlar her iki yönde sonda.
    Field { name: String, order: SortOrder },
    // Relevance  — BM25 planıyla gelecek, bu işte yok.
}

pub enum Count {
    /// İlk sayfa yetince durur; toplam Exact(n) veya AtLeast(n).
    Fast,
    /// Bütün eşleşmeleri sayar; toplam her zaman Exact(n).
    Exact,
}

pub struct Query {
    // scope, collection, text, exact, ranges, linked_to, offset, limit: aynı
    #[serde(default)] pub sort: Sort,    // varsayılan Sort::Key
    #[serde(default)] pub count: Count,  // varsayılan Count::Fast
}

pub struct Page {               // SearchPage + FirstPage birleşir
    pub total: MatchTotal,      // Exact(n) | AtLeast(n)
    pub sequence: u64,
    pub hits: Vec<StoredDocument>,
    pub validation: ValidationStatus,
}

db.search(&q)?;                         // Database
db.search_cancellable(&q, &token)?;
reader.search(&q)?;                     // SnapshotReader: aynı iki fonksiyon
reader.search_cancellable(&q, &token)?;
opening.search(&q)?;                    // open_for_search: aynı imza
```

Örnekler:

```rust
let mut q = Query::new("wiki");
q.text = "istanbul".into();

db.search(&q)?;                                              // ilk 50, anahtar sırası, hızlı
q.sort = Sort::Field { name: "mtime".into(), order: Desc };  // en yeni 50
q.sort = Sort::Field { name: "size".into(),  order: Asc };   // en küçük 50
q.sort = Sort::Key; q.count = Count::Exact; q.offset = 100;  // 3. sayfa + tam toplam
```

### Motor hangi yolu seçecek

| Sorgu | Yol (bugünkü kod) | Sınırlar |
| --- | --- | --- |
| `Key`, `Fast`, `offset` 0 | `search_first_hybrid(q, 200)`. Paralel bütçe motor sabiti olur. | `limit` 1..200 |
| `Key`, `Exact` ya da `offset` > 0 | Bugünkü `search` yolu | `limit` 1..1000, `offset + limit` ≤ 4096 |
| `Field`, `Fast` | Bugünkü `search_ranked` | `offset` 0, `limit` 1..200 |
| `Field`, `Exact` | 1. sürümde `Invalid` ("sıralı aramada tam sayım yok") | — |

- `Key` ile `offset > 0` verilince motor kendiliğinden tam yola geçer. Sonuç
  sayfası iki yolda aynı; yalnız toplam `Exact` olur. Kullanıcının yol
  seçmesi gerekmez.
- `Field` ile `offset > 0` 1. sürümde `Invalid` döner, bugünkü
  `search_sorted` sınırıyla aynı. Derin sıralı sayfalama ayrı bir iş.
- Sınır aşımları açık hata mesajı verir: hangi alan, hangi sınır.

## Bildirilen sıralama alanları

```rust
let db = Database::open_with_options("data/db", Options {
    sorted_fields: vec!["mtime".into(), "size".into()],
    ..Options::default()
})?;
```

**Kural tek cümle:** listede olan alanın önbelleği bakımda kurulur, olmayanın
kurulmaz.

- **Varsayılan `vec!["mtime"]`.** Bugünkü varsayılanla aynı davranış.
  `Options::mtime_order` kalkar.
- **Doğrulama açılışta yapılır.**
  - En çok 8 alan;
  - her ad 1..256 bayt;
  - tekrar eden ad yok.

  Aşılırsa `open` `Invalid` döner.
- **Önbelleği kurmak** bugünkü gibi `maintain_idle` sonrasında arka planda
  olur. Açılış hiçbir şey kurmaz.
  - **Yeni:** `wait_for_derived_indexes` kayıtlı bütün alanları bekler.
    Testler ve kıyaslar bunu kullanır.
- **Listeden çıkarılan alan:** sonraki bakım o alanın `.sort-*.idx`
  dosyalarını siler. Açılışta diskten bulunan ama listede olmayan alanlar da
  böyle; mevcut reclaim izin listesi kullanılır. `drop_sorted_field` kalkar.
- **Kaldırılanlar:**
  - sorgunun alan kaydetmesi (`register_sorted_field`);
  - paylaşılan `sorted_fields` kayıt kümesi;
  - `discover_fields` sonucunun kayda katılması (yalnız temizlik için
    kalır).
- **Listede olmayan alana göre sıralama `Invalid` döner** (kullanıcı kararı,
  Tantivy'nin FAST alan kuralıyla aynı).
  - Mesaj alan adını ve `Options::sorted_fields`'e eklenmesi gerektiğini
    söyler.
  - Bu `mtime` için de geçerli: listede yoksa `mtime`'a göre sıralama hata
    verir.
  - Hata yalnız listeye bakar, önbelleğin hazır olup olmamasına bakmaz.
  - Listede olan bir alanın önbelleği henüz kurulmamışsa doğru sonuç yine
    döner. Bu durumda önbelleği olmayan run'lar (yeni flush edilmiş, bakım
    görmemiş) ve bellekteki delta önbelleksiz yoldan sıralanır. Bugünkü
    davranış budur.
- **`mtime` dosyası değişmiyor.** Listede "mtime" varsa SWORD001
  (`order.idx`) kurulur. Diğer adlar SWSRT001 (`sort-<crc>.idx`).

## Disk formatı

**Değişiklik yok.**

- `.fdb`, `.ready`, `.idx`, `words.idx`, `order.idx` ve `sort-*.idx`
  dosyalarının biçimi aynı kalıyor.
- Sürüm artışı veya yeni uyumluluk testi gerekmiyor.
- Bugünkü sürümün yazdığı veritabanı yeni sürümle açılır. Listede olmayan
  alanların dosyaları ilk bakımda silinir.

## Kaldırılan ve taşınan

**Kalıcı olarak kalkacaklar:**

- `search_first*`, `search_first_hybrid*`, `search_recent*`,
  `search_sorted*`;
- `FirstPage`, `SearchPage` (yerine `Page`);
- `Options::mtime_order`, `drop_sorted_field`, `prepare_order_indexes`
  (yerine `wait_for_derived_indexes`).

**`diag` modülüne taşınacaklar:** ölçüm ve testler için gerekiyorlar, normal
kullanıcıya görünmemeliler.

- Fonksiyonlar: `search_with_execution`, `search_into`, `search_with_waits`,
  `search_direct_slots`, `search_grouped_slots`.
- Biçim: bir `DiagnosticSearch` trait'i. Bunları kullanan test ve kıyas kodu
  trait'i `use` eder.

**Feature adı:** `mtime-order` artık yalnız mtime değil, bütün alanları
kapsıyor. Yeni adı `sorted-fields` olacak. Eski takma ad da kalkar
(uyumluluk gerekmiyor).

## C ABI

- `sw_content_search` imzası değişmez; içeride `db.search(&q)` (`Key`,
  `Fast`) çağrılır. Bugünkü davranışla aynı.
- Sıralı arama için C ABI karşılığı bu işin kapsamında değil, ayrı iş olarak
  kalır.

## Uygulama adımları

1. Yeni tipler (`Sort`, `Count`, `Page`), `Database::search` ve yol seçici.
   Eski fonksiyonlar bu adımda hâlâ duruyor.
2. **Eşdeğerlik testi:** yeni `search` ile eski fonksiyon her modda aynı
   sayfayı vermeli. Kapsam:
   - anahtar sırası, hızlı ve tam;
   - mtime ve size, iki yön;
   - silme, delta, merge, yeniden açılış;
   - anlık görüntü okuyucusu.
3. `Options::sorted_fields` + açılış doğrulaması; gizli kayıt kaldırılır;
   bakımın listede olmayan alanların dosyalarını silmesi.
4. Çağrı yerlerinin taşınması (yaklaşık 220 çağrı): tests, examples,
   `tools/native_tantivy`, `capi`, `open_for_search`.
5. Eski fonksiyonların ve `FirstPage`/`SearchPage`'in silinmesi; teşhis
   fonksiyonlarının `diag`'a taşınması; feature adı.
6. Belgeler: README, ARCHITECTURE, OPEN-WORK.

## Testler ve ölçüm

- **Testler:**
  - adım 2'deki eşdeğerlik testi, eski fonksiyonlar silinmeden önce
    geçmeli;
  - silindikten sonra aynı test, yeni API'nin önceden kaydedilmiş özetlere
    karşı testi olarak kalır;
  - mevcut `sorted_fields.rs` ve `derived_indexes.rs` yeni kurala göre
    yazılır;
  - listede olmayan alan (`mtime` dahil): `Invalid` ve dosya yazılmaması;
  - listede olan ama önbelleği kurulmamış alan: doğru sonuç;
  - açılış doğrulaması: 9 alan, boş ad, 257 bayt ad, tekrar eden ad;
  - listeden çıkarılan alan: bakımda silinmesi.
- **Depolama ve kurtarma:**
  - silme yolu mevcut reclaim izin listesini kullanıyor;
  - "alan çıkarıldı, bakım sırasında süreç öldürüldü" testi eklenir: kalan
    dosya sonraki açılışta sorgu sonucunu bozmamalı ve sonraki bakımda
    silinmeli.
- **Profiller:**
  - varsayılan;
  - `bounded-engine` + `sealed-open`;
  - SEG06 + sözlük;
  - `--no-default-features`.

  Her birinde testler, `cargo fmt --check` ve Clippy `-D warnings`.
- **Hız regresyon kontrolü:**
  - API değişikliği hızı değiştirmemeli.
  - Mevcut `data/benchmark-work/fdb` çalışma alanı yalnız okunarak
    kullanılır (50k, aynı 41 sorgu).
  - Dört mod, `e7df2f8` ile yeni kod karşılaştırılır, ABBA:
    - anahtar sırası, hızlı;
    - anahtar sırası, tam;
    - mtime azalan;
    - size artan.
  - Kabul: p95 toplamında fark %5 içinde.
  - Yeni corpus veya veritabanı klasörü oluşturulmaz.

## Kararlar (23 Kasım, kullanıcı)

1. **Listede olmayan alana göre sıralama:** `Invalid`.
2. **`Count` varsayılanı:** `Fast`.
3. **Alan sınırı:** 8 kalıyor.

## Uygulama notları (23 Kasım)

- **Eşdeğerlik testi kaba kuvvet modeline karşı yazıldı.** Plan, yeni
  `search`'ün eski fonksiyonlarla karşılaştırılmasını öngörüyordu. Eski
  fonksiyonlar aynı iç yolların ince sarmalayıcılarıydı; bu yüzden test,
  [tests/search_api.rs](../tests/search_api.rs) içinde her yolu (hızlı, tam,
  iptal edilebilir, anlık görüntü; merge ve yeniden açılış sonrası) doğrudan
  modelle karşılaştırıyor. Bu, silme sonrası da kalıcı bir test.
- **Mevcut testler tam yolu kapsamaya devam ediyor.** Eski `search` çağrıları
  `Count::Exact` ile taşındı. Seri ilk sayfa, düşük bütçeli hybrid ve
  paralel yürütme iç testlerde ve `diag` üzerinden test ediliyor.
- **Tablodaki bir sınır düzeltmesi:** tam yol (`Count::Exact`, iptalsiz)
  `offset + limit ≤ 4096` sınırını uygulamıyor; iptal edilebilir tam yol
  uyguluyor. Bu fark önceden de vardı; bu işte değiştirilmedi.
- **CLI yanıtı:** `total` artık `{"exact":n}` ya da `{"at_least":n}`.
  `clients/demo.py` ve `clients/verify_sdb.py` güncellendi. `tools/` altındaki
  eski Python ölçüm script'leri eski biçimi okuyor; AGENTS kuralı gereği
  uyumlu hale getirilmeden çalıştırılmıyorlar.
