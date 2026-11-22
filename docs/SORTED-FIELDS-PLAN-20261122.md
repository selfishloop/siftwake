# Sayısal alana göre sıralama — tasarım ve sürüm planı (onay bekliyor)

22 Kasım. Kullanıcı kararları:

1. Önce bu iş, sonra alaka puanı (BM25) tasarımı.
2. Sıralama önbelleği, bir alan ilk kez sıralamada kullanılınca otomatik
   kurulsun.

BM25 kararı (tam kelime yüksek puan, kelime parçası düşük puanla sonuçlarda
kalır) ayrı tasarım belgesine gidecek.

## Bugün

- `search_recent(&q)` yalnız `fields.mtime`'a göre, en yeni önce.
- Önbellek SWORD001 (`run-….order.idx`): her slot için mtime ve canlı
  slotların `mtime DESC, slot ASC` sırası.
- Başka bir alana göre sıralama yok.

## API

```rust
pub enum SortOrder { Asc, Desc }

// İlk sayfa (q.limit), alanın değerine göre.
db.search_sorted(&query, "size", SortOrder::Desc)?;
db.search_sorted_cancellable(&query, "size", SortOrder::Asc, &token)?;
reader.search_sorted(&query, "size", SortOrder::Desc)?; // SnapshotReader
```

- **Sıra:** alanın sayısal değeri.
  - Eşit değerde anahtar sırası.
  - Alanı olmayan veya sayısal olmayan belgeler her iki yönde de en sonda,
    kendi aralarında anahtar sırasında.
- **Değer türü (1. sürüm):** tam sayılar (JSON'da `i64`'e sığan sayılar).
  Ondalıklı değerler 1. sürümde "sayısal değil" sayılır ve sona düşer.
  Ondalık desteği 2. sürümde gelecek. Bu kısıtın kabulü onayın parçası.
- **`search_recent`:** değişmiyor; `mtime` için SWORD001'i kullanmaya devam
  ediyor. `search_sorted(q, "mtime", Desc)` aynı sonucu veriyor ve aynı
  önbelleği kullanıyor.
- **Sonuç:** önbellek olsun ya da olmasın aynı sayfa. Önbelleksiz yol bütün
  eşleşmeleri sıralıyor.

## Otomatik önbellek

- **İlk kullanım:** önbelleği olmayan bir alanla ilk `search_sorted` çağrısı
  önbelleksiz yoldan cevaplanıyor ve alan kaydediliyor. Bakım veya `poll`
  bütün canlı run'lar için o alanın önbelleğini arka planda kuruyor; sözlük
  işçileriyle aynı yol. Bir sonraki sorgular hızlı.
- **Kalıcılık:** ayrı bir durum dosyası yok. Açılışta diskte önbelleği
  bulunan alanlar kayıtlı sayılıyor; yeni run'lar (merge, flush) için de
  kuruluyor.
- **Sınır:** veritabanı başına en çok 8 alan.
  - Sınırı aşan alan önbelleksiz yoldan çalışıyor, önbellek kurulmuyor.
  - `drop_sorted_field(field)` bir alanın önbelleklerini silip kaydını
    kaldırıyor.
- **Maliyet (tahmin):** 50k'da alan başına ~0,6 MB ve yarım saniye kurulum.
  Belge başına 12 bayt: 8 bayt değer, 4 bayt sıra.
- **`Options::mtime_order`:** `mtime`'ı bakımda önceden kurmaya devam ediyor
  (varsayılan `true`). Diğer alanlar yalnız kullanımla kuruluyor.

## Kalıcı biçim: SWSRT001 (yeni, türetilmiş)

- **Dosya:** `run-<id>.sort-<crc32(alan adı) hex>.idx`.
- **Başlık:**
  - magic `SWSRT001`, sürüm 1;
  - run bağlaması (run, kaynak sonu, kaynak CRC, sıra numarası, slot sayısı;
    SWORD001 ile aynı);
  - alan adı uzunluğu ve baytları (en çok 256);
  - değer türü (1 = i64);
  - canlı slot sayısı, veri CRC'si, başlık CRC'si.
- **Veri:**
  - slot başına u64 sıralama anahtarı: i64'ün işaret biti çevrilmiş hali;
    eksik değer için ayrı bir işaret;
  - canlı slotların `anahtar DESC, slot ASC` sırası.
  - Artan yön aynı sırayı tersten okuyor; eşit değer grupları kendi içinde
    anahtar sırasında tutuluyor.
- **Doğrulama:** alan adı başlıktaki adla birebir eşleşmeli; ad özetindeki
  çakışma böyle yakalanıyor. Bozuk, bayat veya okunamayan dosya önbelleksiz
  yola düşüyor ve yeniden kuruluyor; asla yanlış sonuç vermiyor.

## Uyumluluk

- `.fdb`, `.ready`, `.idx` (SEG06), sözlük (SWWRD002) ve SWORD001 değişmiyor.
  0.1 fixture'larına dokunulmuyor.
- **Bayraksız veya eski derleme:** `.sort-*.idx` dosyalarını tanımıyor.
  - Eski derlemenin bilinmeyen dosyaları silmediğini ve hata vermediğini
    testle göstereceğim; merge ve reclaim sırasında da.
  - Gerekirse reclaim'in yeni dosyayı run'ın türetilmiş dosyası olarak
    tanıması ekleniyor.
- **Geri dönüş:** önbellekler türetilmiş. Silinmeleri veya tanınmamaları veri
  kaybettirmiyor.

## Testler

- **Kaba kuvvet eşitliği:**
  - rastgele alanlarla: negatif, sıfır, eşit değerler, eksik, metin, ondalık;
  - artan ve azalan yönde; önbellekli ve önbelleksiz;
  - silme ve üzerine yazmadan sonra; birden çok run ve merge sonrası.
- **Anlık görüntü:** yazıcı değer değiştirirken eski görüntü kendi sırasını
  koruyor.
- **Otomatik kurulum:** ilk sorgu kaydediyor, bakım kuruyor, yeniden açılış
  kaydı geri yüklüyor, sınır (8) ve `drop_sorted_field`.
- **Hasar:** kesme ve bit değişikliği, yanlış bağlama, yanlış alan adı (özet
  çakışması), kurulum sırasında süreç sonlandırma.
- **Uyumluluk:** bayraksız derleme `.sort-*.idx` içeren veritabanını açıyor,
  yazıyor ve merge ediyor; dosyalar bozulmuyor.

## Ölçüm

- **Veri:** 50k, ikinci bir sayısal alan (ör. `size`) ve `mtime`.
- **Karşılaştırma:**
  - `search_sorted` önbellekli ve önbelleksiz, ABBA;
  - kurulum süresi, disk ve RAM;
  - sonuç eşitliği.
- **Sonra:** Tantivy kıyasına `order_by_fast_field` kolu eklenebilir; ayrı
  karar.

## Onay için

1. SWSRT001 biçimi ve dosya adı.
2. 1. sürümde yalnız tam sayı; ondalık 2. sürümde.
3. Alan sınırı 8 ve `drop_sorted_field`.
4. Sorgu API'si: `search_sorted`, `SortOrder`.
