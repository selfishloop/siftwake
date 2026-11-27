# Yazma, açılış ve okuma yolları — envanter ve plan (onaylandı 27 Kasım, önerilen kararlarla)

27 Kasım. Kullanıcı kararı:

- Hangi yolun varsayılan olduğu ve testlerin hangi yolu sınadığı açığa
  çıkmadan yeni özellik eklenmeyecek.
- Ardından büyük belge testi yapılacak: Siftwake, Tantivy ve SQLite
  karşılaştırması.
- Sonuçlar uygunsa yeni sürüm yayımlanacak.

## Envanter (`c3bbb52`)

### Yazma

| Yol | Nasıl seçiliyor | Ne yapıyor | Varsayılan mı |
| --- | --- | --- | --- |
| **Akıtarak commit, run'a** | `commit(...)` | Mutasyonları WAL'a yazıyor, sonra her commit için yeni bir run (segment) yazıp manifesti yayımlıyor. Arka planda merge. | **Evet**: CLI, C ABI, `siftwake-import-sdb` ve `commit_chunked` hepsi bunu kullanıyor |
| Akıtarak commit, hafif WAL katmanına | `Options::streamed_wal_layer = true`, ≤128 mutasyon, ≤8 MiB | Küçük commit'ler yalnız WAL'da kalıyor; run'a arka planda toplu dökülüyor | Hayır (opt-in) |
| Parçalı commit | `commit_chunked(...)` | Girdiyi ≤32 mutasyonluk parçalara bölüp her parçayı ayrı `commit` ile yazıyor; atomik değil | Ayrı genel fonksiyon |
| **Sahipli (owned) commit, bellekteki deltaya** | Yalnız `diag::commit_owned` | Belgeleri bellekteki deltada (`docs` + bellek indeksi) biriktiriyor; `max_delta_keys` ve `max_delta_bytes` dolunca run'a döküyor | **Hayır, genel API'den erişilemiyor** |

**Bulgu 1 — bellekteki delta ürün yolunda yok.**

- Bellekteki deltayı (`self.docs` ve bellek indeksi) yalnız
  `commit_owned` dolduruyor.
- Açılışta WAL'dan geri yüklenen veri de deltaya değil, hafif WAL
  katmanına gidiyor.
- Genel API'yle yazılmış bir veritabanında delta her zaman boş; deltayı
  arayan kod boş veri üzerinde koşuyor.
- Buna rağmen testler **90 yerde** `commit_owned` çağırıyor. Yani bu
  testler ürünün kullanmadığı bir yolu sınıyor.

**Bulgu 2 — varsayılan commit her seferinde bir run yazıyor.** Küçük ve
sık commit'lerde maliyet bu: dosya, fsync, manifest ve merge. Hafif WAL
katmanı tam bunun için yazıldı, ama hâlâ opt-in. Koddaki not "visibility
and concurrent search gates are open" diyor. Tek belgelik commit'in
maliyeti bu iki yol arasında hiç karşılaştırılmadı.

### Açılış

| Yol | Nasıl seçiliyor | Ne yapıyor |
| --- | --- | --- |
| **Sealed** | Varsayılan | Run'lar mühürlerinden açılıyor; bloklar okunurken kontrol ediliyor. Mühür yoksa veya bozuksa Strict'e düşüyor |
| Strict | `Check::Strict`, CLI `--strict` | Açılışta her şeyi tam kontrol ediyor |
| Deferred | `Check::Deferred` | İndeks ve WAL açılışta, kaynaklar ilk kullanımda kontrol ediliyor |
| Deferred + `record_reads` | `record_reads = true` | Belge okumaları REF01 adres haritaları üzerinden |

**Bulgu 3 — üç açılış biçimi, iki işi yapıyor.** Sealed zaten hızlı açılıp
okurken kontrol ediyor; Deferred aynı ihtiyacın eski çözümü. Testlerde
Strict 39, Deferred 34, `record_reads` 13 yerde kullanılıyor.

### Okuma (`search`)

| Sorgu | Yol |
| --- | --- |
| `Sort::Key`, `Count::Fast`, offset 0, limit ≤ 200 (varsayılan sorgu) | İlk sayfa: önce seri, sonra en çok 4 işçi (`search_first_mode`) |
| `Sort::Key`, diğerleri | Tam arama: offset + limit ≤ 4.096 ise gruplu okuma, değilse doğrudan okuma (`search_exact`) |
| `Sort::Key`, **iptal belirteciyle** (`search_cancellable`) | **Başka bir tam arama:** `execute_prefixes` |
| `Sort::Field` | Alana göre sıralı arama (`search_ranked`); önbellek yoksa run'lar tek tek sıralanıyor |

**Her run'ın içinde:**

- Terimleri sözlük, trigram veya kısa terim kapsamı buluyor.
- Gereken adaylar belge metniyle doğrulanıyor.
- Run'ların yanında hafif WAL katmanı (açıksa) ve bellekteki delta da
  aranıyor.

**Bulgu 4 — iptal edilebilir arama farklı bir kod çalıştırıyor.**

- `search` ve `search_cancellable` aynı sorgu için iki ayrı tam arama
  uyguluması kullanıyor.
- **C ABI `search_cancellable` kullanıyor.** Rust API'si ve C ABI aynı
  aramayı farklı kodla yapıyor.
- İki yolun aynı sonucu verdiği yalnız birkaç testte karşılaştırılıyor.

### Testlerin yollara dağılımı

Varsayılan profilde 306 test var. Kabaca:

- **Yazma:**
  - `commit`: 122 çağrı.
  - `commit_owned`: 90 çağrı. Bunlar 25'ten fazla dosyada; snapshot,
    revizyon, reclaim ve mühür testlerinin çoğu bu yolla veri hazırlıyor.
  - Hafif WAL katmanını açan: 16 yer.
- **Açılış:** varsayılan (Sealed) çoğunlukta. Strict 39, Deferred 34 yerde.
- **Okuma:** `search` 200'den fazla yerde. `diag` arama yolları 28 yerde:
  doğrudan ve gruplu okuma, iptal edilebilir yollar, ilk sayfa ve hibrit.
- **Kaba kuvvet model testi** (`tests/matching.rs`): yalnız varsayılan
  `commit` ve `search` ile çalışıyor; bu iyi. Ama hafif WAL katmanını,
  `search_cancellable`'ı, Strict açılışı ve C ABI'yi kapsamıyor.

Bugün bir testin varsayılan yolu mu yoksa yan yolu mu sınadığı adından
anlaşılmıyor.

## Önerilen adımlar

Her adım ayrı commit. Her adımda:

- **Testler:** testler, fmt ve Clippy; kesilme, bozulma ve süreç
  sonlandırma testleri.
- **Gerileme ölçümü:** 50k, sayfalar aynı.
  - Okuma: 16 kollu düzenek; p95 ve medyan toplamı.
  - Yazma: ingest.

1. **Yol belgesi (`docs/PATHS.md`, kalıcı):**
   - yukarıdaki tablolar, güncel hâliyle;
   - her yolun hangi testlerle sınandığının listesi.

   Sonraki her değişiklikte güncellenir.
2. **Yol eşdeğerlik testi:** kaba kuvvet modeline karşı aynı sorgular.
   - **Yazma:** `commit`, hafif WAL katmanı açık, `commit_chunked`.
   - **Açılış:** Sealed, Strict.
   - **Okuma:** `search`, `search_cancellable`, anlık görüntü, C ABI.
   - **Durum:** taze run'lar, merge sonrası, yeniden açılış.

   Bu test hangi yolun ürün yolu olduğunu ve hepsinin aynı sonucu
   verdiğini tek yerde gösterir.
3. **Testleri ürün yoluna çevirmek.** `commit_owned` ile veri hazırlayan
   testler `commit`'e geçer. Yalnız deltaya özgü davranışı sınayan testler
   karar 1'e göre silinir.
4. **Kararların uygulanması.** Her karar ayrı commit.

Bu iş bitince büyük belge testine (Siftwake, Tantivy, SQLite) geçilir. Hafif
WAL katmanının ölçümü (karar 4) o testin parçası olur.

## Onay için kararlar

1. **Sahipli commit ve bellekteki delta** (`commit_owned`, `docs`, bellek
   indeksi, `max_delta_keys` / `max_delta_bytes`):
   - **(öneri) Silinsin.** Genel API'den erişilemiyor. 90 test çağrısı
     ürün yoluna çevrilir; o testler o zaman gerçekten ürünü sınar.
     Bellekteki delta araması da gider.
   - Ya da yalnız test aracı olarak kalsın. Bugünkü durum; iki yol
     yaşamaya devam eder.
2. **İptal edilebilir arama** (`search_cancellable`):
   - **(öneri) Tek tam arama.** `search` ve `search_cancellable` aynı
     kodu çalıştırır; iptal belirteci yalnız ek bir parametre olur.
     - Hangi uygulamanın kalacağı ölçümle seçilir: gruplu/doğrudan okuma
       ya da `execute_prefixes`.
     - Geçişte iki yolun sayfaları eşdeğerlik testinde karşılaştırılır.
   - Ya da iki uygulama kalsın, eşdeğerlik testi onları sürekli
     karşılaştırsın.
3. **`Check::Deferred` ve `record_reads`:**
   - **(öneri) Silinsin.** Sealed aynı ihtiyacı karşılıyor; açılış biçimi
     ikiye iner (Sealed, Strict). Genel API değişikliği; ürün beta öncesi.
   - Ya da kalsın; her biri ayrı test gerektirmeye devam eder.
4. **Hafif WAL katmanı** (`streamed_wal_layer`):
   - **(öneri)** Şimdilik opt-in kalsın. Büyük belge testinde, küçük
     commit'lerle birlikte ölçülsün: tek belgelik commit süresi, disk,
     eşzamanlı arama. Varsayılan mı olacak, silinecek mi, o ölçümle karar
     verilsin.
   - Ya da hemen silinsin. O zaman küçük commit'ler her seferinde run
     yazmaya devam eder.
5. **SEG05 önbellek yeniden paketleme** (`diag::repack_index_cache`):
   - **(öneri) Silinsin.** Eski bir önbellek düzeni deneyi; ürün SEG06
     yazıyor. Eski SEG05 dosyalarının okunması kalır.
   - Ya da kalsın.
6. **Parçalı commit** (`commit_chunked`):
   - **(öneri) Kalsın.** `commit`'in üstünde ince bir sarmalayıcı; kendi
     yazma yolu yok.
   - Ya da silinsin; kullanıcı parçalamayı kendisi yapar.

## Kapsam dışı

- Disk biçimi değişmez. Eski veritabanları, WAL'ı dolu olanlar dahil,
  açılmaya devam eder: WAL geri yüklemesi zaten hafif katmana gidiyor.
- Yeni özellik yok.
