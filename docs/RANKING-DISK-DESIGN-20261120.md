# Motor içi sıralama ve disk payı — tasarım

20 Kasım. Kod değişmedi, yeni ölçüm yok. Kelime sözlüğü sonrasındaki
durumdan sıralamayı yavaşlatmadan eklemek ve disk payını küçültmek için plan.
Önceki tasarım: [sıralama 19 Kasım](FRUNNER-RANKING-DESIGN-50K-20261119.md) ·
[yazma denemesi](FRUNNER-RANKING-WRITE-50K-20261119.md) ·
[kelime sözlüğü](WORD-DICTIONARY-50K-20261120.md).

## Neden şimdi farklı

19 Kasım'da iki kapı kalmıştı:

- **Okuma, 30 ms:** Nadir AND sorgusu sıralamasız da 97 ms'ydi. Sebep yanlış
  adayların gövde doğrulamasıydı. Kelime sözlüğüyle aynı sorgu 14,77 ms.
- **Disk, 1,3×:** Ters-mtime anahtar her mtime güncellemesini üç mutasyona
  çeviriyordu. 30. tur 1,774×, düz anahtarlı ikiz 1,252×.

Bu yüzden ters-mtime anahtarı bırakılır. Anahtar `hex16(doc_id)` kalır,
güncelleme tek `put` olur. Yazma ve disk davranışı düz anahtarlı ikizle aynı
kalmalı. Bu ölçümle doğrulanacak.

## Sıralama sözleşmesi

19 Kasım ürün sözleşmesi korunur: 50k–500k dosya, en çok 200 sonuç,
50k'da sorgu p95 ≤30 ms. Sıra `mtime DESC, doc_id ASC`. Pencere dolunca
`AtLeast(N)`, tükenince `Exact(n)`. İlk adım yalnız kesin yeniliktir.
Gün içinde alaka puanı ayrı adım. mtime, C ABI'nin zaten yazdığı
`fields.mtime` (imzalı .NET tick) değeridir.

## Sıralama tasarımı

1. **mtime sütunu (türetilmiş).** Her run için `run-….order.idx`: slot başına
   i64 mtime ve mtime'a göre azalan slot permütasyonu. Belge başına 12 B.
   50k'da ~0,6 MB, 500k'da ~6 MB. Kaynaktan yeniden üretilir. Sözlükle aynı
   kurallar geçerli: run kimliğine bağlı, blok CRC'li, bayatsa yok sayılır.
   Kaynak `.fdb` ve manifest değişmez. Delta ve WAL satırlarının mtime'ı
   bellekteki belgeden okunur.
2. **Kesin küme varsa: heap.** Sözlük bir run için eşleşme kümesini kesin
   verdiğinde (nadir ve orta terimler, AND), görünür slotların mtime'ı sütundan
   okunur, en yeni N bir heap ile seçilir. Gövde okunmaz, yalnız dönen N
   belge okunur.
3. **Yaygın terim: mtime sırasında erken çıkış.** Sözlüğün seçilmediği
   terimlerde (`bir`, `olduğu`) run'ların permütasyonları mtime sırasında
   birleştirilir. Her slot trigram gruplarıyla süzülür, gövdesi doğrulanır.
   N doğrulanmış sonuçta durulur. Yaygın terimde ziyaret edilen belgelerin
   çoğu eşleştiği için az iş yapılır.
4. **Karar.** Mevcut kelime sözlüğü kararı aynen kullanılır. Tek fark,
   sıralı ilk sayfanın N'si pencere boyutudur.
5. **API.** Rust tarafında `Query`'ye opt-in `order: KeyAsc | MtimeDesc`.
   C ABI v2 bu seçimi ve hit kaydındaki gerçek sırayı alır. ABI v1 değişmez.

## Disk tasarımı

fdb slotu (39 run, churn görmüş): kaynak 286 MB, `.idx` 240 MB, kayıt
metadata'sı 5 MB, sözlük 184 MB.

1. **Sözlüğü merge çıktısında üret.** Bugün her run kendi sözlüğünü tutuyor.
   39 run'da sözlük kelime sayısı 5,12 M. Tek parça 50k'da global sözlük
   1,47 M kelime. Merge sırasında üretmek tekrarı run sayısıyla birlikte
   azaltır. Flush'ta küçük run sözlüğü, merge'te birleşik sözlük.
2. **Belge trigram posting'lerini ölç, sonra karar ver.** Offline sayımda
   belge trigram posting'i 27,7 M. Ham u32 ile ~111 MB, temiz 50k `.idx`'in
   büyük kısmı. Sözlük bunun yerine geçerse toplam disk azalabilir. Ama
   yaygın ve kısa terimlerin erken çıkış yolu bu posting'lere dayanıyor.
   Önce temiz yerleşimde `.idx` bileşenleri ve sözlük boyutu ayrı ölçülecek.
   Kaldırma ayrı karar ve `.idx` sürüm artışıdır.
3. **Kaynak sıkıştırma kapsam dışı.** Tantivy LZ4 kullanıyor. `.fdb` kalıcı
   kaynak biçimidir; değişikliği ayrı onay, sürüm ve uyumluluk planı gerektirir.

## Kapılar

Aynı 41 sorgu ve ABBA, yolların sonuç özetleri birebir aynı. Sıralı ilk 50
ve 200 için:

- Nadir/dar sorgu p95 ≤30 ms.
- Yaygın sorguda sıralamasız ilk sayfaya göre 1,2× üstü gerileme yok.
- Sözlüğün sıralı ve sırasız sonuç kümeleri eşit.
- Model oracle'ı: mtime eski→yeni→eski, eşit mtime farklı ID, 199/200/201 sonuç,
  eski snapshot, delta satırı, process-kill ve bozuk/bayat sütun.
- Disk: churn sonrası retained, düz anahtarlı ikizin 1,252× tabanından kötü
  olmamalı. Sözlük ve sütun payı ayrı raporlanır.

## Açık kararlar

- **Ölçüm slotu.** Sabit `fdb` slotunun belgelerinde mtime yok. mtime'lı tek
  hazır slot `siftwake-cabi-disk/realistic`: C ABI ile yazılmış, hex16 anahtar,
  50k belge, 30 churn turu, 369 MB. Ölçüm yalnız okur ve türetilmiş dosyalar
  sonra silinir.
- **Disk adımı 2'nin sırası.** Sıralamadan önce mi, sonra mı.
