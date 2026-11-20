# Kelime sözlüğü — 50k ölçüm

20 Kasım. Opt-in `experimental-word-dictionary` özelliği. Varsayılan derleme,
kaynak `.fdb`, `.idx` ve manifest biçimleri değişmedi. Her immutable run için
türetilmiş `run-….words.idx` (SWWRD002) dosyası eklendi. Ön çalışma:
[offline sayım](OFFLINE-WORD-DICTIONARY-50K-20261120.md).

## Sonuç

Sabit `benchmark-work/fdb` slotu, 50.000 görünür belge, 39 run, sequence 3101,
sıcak cache, tek snapshot okuyucu, yazıcı yok. ABBA: trigram → sözlük → sözlük →
trigram, kol başına 12 tur. Sorgu ve yol başına 24 zamanlı örnek. p95 en yakın
üst sıra, n=24'te 23. gözlem.

- **Dört kolda 41 sorgunun ilk sayfa ve exact sonuç özetleri birebir aynı.**
  Özet; anahtar, sürüm, gövde CRC'si ve toplam türünü kapsar. Önceki dört
  koşunun özetleriyle de eşit.
- **Nadir/dar 30 ms kapısı bu slotta GEÇTİ.** `kendisine çıkacağını` ilk 50
  p95 **76,92 → 14,77 ms**.
- **İlk sayfa:** 41 sorgunun 37'sinde p95 düştü. Trigram yolunun 1,2 katını
  aşan tek sorgu `ölümü`, 7,21 → 9,23 ms.
- **Exact:** 41 sorgunun 40'ında p95 düştü. Kalan `zx`, kısa terim:
  124,67 → 124,75 ms.
- **Disk:** 39 sözlük toplam **183,98 MB**. Slotun mevcut 532 MB'ına ek.
  Kelimeler her run'da ayrı saklandığı için çok run'lı yerleşimde tekrar ediyor.
- **Kurulum:** 39 run, 80.514 belge sürümü, **18,02 s**. İşlem boyunca OS
  tepe private commit **146,5 MB**. Bu harness sürecine ait, tamamı motor değil.
- **Açılış ve RAM:** Strict open 447–461 ms, iki yolda aynı aralıkta.
  Açılıştan sonraki ilk `olduğu` sorgusu 58,6–59,7 ms'den 66,3–67,6 ms'ye
  çıktı. Bu, sınır tablosunun ilk kullanımda okunması ve blok kontrolü.
  İlk sorgudan sonra private commit 17,6–17,7 MiB'tan 18,3–18,4 MiB'a çıktı.

| Sorgu | Sınıf | İlk 50 p95 trigram → sözlük (ms) | Exact p95 trigram → sözlük (ms) |
| --- | --- | ---: | ---: |
| kendisine çıkacağını | nadir AND | 76,92 → **14,77** | 157,01 → 13,36 |
| ormanların | nadir | 100,27 → 16,29 | 247,52 → 15,58 |
| çalışmalarıyla | orta | 95,25 → 17,19 | 216,18 → 12,91 |
| kısım dişli | orta AND | 87,77 → 18,77 | 208,95 → 18,50 |
| yanıklarda | nadir | 82,26 → 11,03 | 198,97 → 10,74 |
| leyla | orta | 68,36 → 12,59 | 174,09 → 12,61 |
| olduğu | çok yaygın | 7,25 → 8,19 | 217,51 → 23,63 |
| arasında | çok yaygın | 10,06 → 8,55 | 332,70 → 26,38 |
| ölümü | yaygın | 7,21 → 9,23 | 203,05 → 19,65 |
| ve | kısa | 1,25 → 1,06 | 110,76 → 105,25 |
| zx | kısa | 72,12 → 68,10 | 124,67 → 124,75 |
| transubstantiationz | negatif | 13,67 → 3,08 | 13,04 → 2,69 |

[41 sorgunun tamamı](benchmarks/word-dictionary-fences-50k-20261120/summary.json) ·
[Ham örnekler](benchmarks/word-dictionary-fences-50k-20261120/samples.jsonl) ·
[Kurulum](benchmarks/word-dictionary-fences-50k-20261120/prepare.jsonl) ·
[Koşu kimliği ve envanter](benchmarks/word-dictionary-fences-50k-20261120/status.json)

## Yaygın terim gerilemesi nasıl kapandı

İlk prototip, uygun her terimi sözlükten cevaplıyordu. Yaygın terimlerin ilk
sayfası bu yüzden yavaşladı: `arasında` 10,96 → 37,09 ms. Aynı slot ve
yöntemle beş koşu yapıldı. Makine yükü koşular arasında değiştiği için oranlar
yalnız aynı koşudaki trigram kollarıyla karşılaştırılmalı.

| Koşu | Karar kuralı | İlk 50 daha hızlı | 1,2× üstü yavaş | Exact daha hızlı | `kendisine çıkacağını` ilk 50 p95 |
| --- | --- | ---: | ---: | ---: | ---: |
| Prototip | Uygun her terim | 26/41 | 10 | 37/41 | 85,10 → 27,56 |
| Hacim | Gram slot hacmiyle eşleşme ve maliyet tahmini | 7/41 | 22 | 34/41 | 107,67 → 127,32 |
| Kural | En nadir gram ≤64 kelime, AND ve exact her zaman | 30/41 | 0 | 41/41 | 104,33 → 27,22 |
| Kesişim | Kesişen aday kelime ≤64, karar önbelleği | 29/41 | 5 | 38/41 | 87,36 → 24,14 |
| **Sınır tablosu** | Kesişim + tek okumalı gram araması | **37/41** | **1** | **40/41** | **76,92 → 14,77** |

- **Hacim kuralı reddedildi.** Gram hacmi, gerçek eşleşme sayısının çok gevşek
  bir üst sınırı. Nadir sorgularda bile trigram seçildi. Biçimdeki alan geri alındı.
- **En nadir gram tek başına yanıltıcı.** `kendisine`'nin en nadir trigramı
  50k'da 5.219 kelimeye çıkıyor, kesişim 17 kelime.
  [Sayım](benchmarks/offline-word-dictionary-50k-20261120/rarest-gram-counts.jsonl)
- **Kalan ek süre karar maliyetiydi.** Her gram için diskte ~18 adımlık ikili
  arama yapılıyordu. Sınır tablosuyla bu tek okumaya indi.

[Hacim](benchmarks/word-dictionary-volume-50k-20261120/summary.json) ·
[Kural](benchmarks/word-dictionary-rule-50k-20261120/summary.json) ·
[Kesişim](benchmarks/word-dictionary-tokens-50k-20261120/summary.json) ·
[Prototip](benchmarks/word-dictionary-50k-20261120/summary.json)

## Tasarım

- **Dosya:** Katlanmış başlık ve gövde boşlukta bölünür. Sözlük kelimeleri bayt
  sırasında saklanır, her kelimenin yanında run slot listesi tutulur. Ayrıca
  kelimeler üzerinde bir trigram dizini vardır. Listeler delta varint ile kodlanır.
  SWWRD002, her 128 gram'lık dizin parçasının ilk anahtarını tutan bir sınır
  tablosu ekler. Tablo ilk kullanımda okunur ve kontrol edilir; run başına
  birkaç KB.
- **Bağlama ve doğrulama:** Başlık run kimliğine bağlıdır (id, kaynak uzunluğu,
  kaynak CRC'si, sequence, slot sayısı). 64 KiB bloklar ilk kullanımda bir kez
  CRC ile kontrol edilir. Sınır anahtarı parça başındaki gram'la eşleşmeli.
- **Aday kelimeler:** Terimin trigram kelime listeleri küçükten büyüğe kesiştirilir.
  Her aday kelime dizesi terimi içeriyor mu diye ayrıca kontrol edilir. 4.096'dan
  fazla aday kalırsa terim trigram yolunda kalır.
- **Karar:** Her run için ayrı verilir. Tüm eşleşmeleri sayan exact yol ve iki
  veya daha fazla uygun terimli AND sorguları sözlüğü kullanır. Tek terimli ilk
  sayfa sözlüğü yalnız en çok 64 aday kelime kalırsa kullanır; daha geniş terim
  trigram yolunun erken çıkışında kalır. Karar handle, sorgu ve limitle
  belirlenir. Aday üretimi ile doğrulama aynı sonucu görür. Doğrulayıcı kararı
  16 kayıtlık önbellekten okur, bulamazsa aynı hesabı tekrarlar.
- **Sorgu yolu:** Sözlüğün verdiği slot listesi scope/koleksiyon/alan grupları
  ve görünürlük maskesiyle süzülür. Yalnız sözlüğün cevaplamadığı terimlerin
  gövdesi doğrulanır. Dönen sonuçlar her zamanki gibi CRC ve kimlik kontrollü
  okunur.
- **Bağlanma anı:** Sözlük yalnız açılışta, indeks paylaşılmadan önce bağlanır.
  `prepare_word_indexes()` dosyaları yazar; sözlükler bir sonraki açılışta
  devreye girer.
- **Bozulma ve sürüm:** Başlığı geçersiz, bayat, kısa ya da başka sürümdeki dosya
  yok sayılır ve run trigram yolunda kalır. Başlığı geçerli ama veri bloğu bozuk
  dosyada o bloğu okuyan sorgu `Corrupt` döner, doğrulanmamış aday dönmez.
- **Temizlik:** `words.idx` reclaim'in motor dosyaları listesinde. Emekli run'ın
  sözlüğü temizlikle silinir. Kesilen kurulumun `.build-…` dosyasını strict open
  temizler.
- **Kapsam:** Exact, ilk sayfa, hibrit ve snapshot yolları aynı aday üreticisini
  kullanır. Delta ve legacy kaynaklar değişmedi. Flush ve merge yeni run için
  sözlük üretmez; o run trigram yolunda kalır.

[Kaynak](../src/segment/words.rs)

## Doğrulama

| Kontrol | Sonuç |
| --- | --- |
| Model eşdeğerliği | 3 tohum, 4 run, güncelleme ve tombstone, 22 sorgu. Exact, ilk 7 ve hibrit sonuçlar kaba kuvvet, trigram yolu ve sözlük yoluyla aynı. |
| Karar | 600 belgelik çok bloklu düzende yalnız kelime kayıtları bozuldu. Exact sözlüğü kullanıp `Corrupt` döndü. 300 eşleşmeli terimin 3 sonuçluk ilk sayfası ve hibrit sorgu trigram yolunda doğru sonuç verdi. |
| Sürüm | SWWRD001 ve SWWRD003 başlıklı dosyalar yok sayıldı, sonuçlar aynı. Yeniden kurulum SWWRD002 yazdı. |
| Bozulma ve bayatlık | Başlık bozulması, başka run'ın dosyası, yarım dosya: sonuç değişmedi. Veri bloğu bozulması: exact, ilk sayfa ve hibrit `Corrupt`. Kısa terim etkilenmedi. |
| Süreç sonlandırma | Geçici dosya yazıldıktan sonra, rename'den önce süreç öldürüldü. Açılış scratch'i sildi, sözlük yoktu, sonuç doğruydu. Yeniden kurulum çalıştı. |
| Merge ve temizlik | Compact ve `maintain_idle` sonrası sonuçlar aynı. Sözlük sayısı canlı run sayısını aşmadı. |
| Test paketleri | Varsayılan **239 geçti, 0 kaldı, 16 ignored**. Özellik açık **245 geçti, 0 kaldı, 17 ignored**. |
| Araçlar | `cargo fmt --check` ve iki profilde `cargo clippy --all-targets -- -D warnings` geçti. |

[Varsayılan test logu](benchmarks/word-dictionary-fences-50k-20261120/tests-default.log) ·
[Özellik test logu](benchmarks/word-dictionary-fences-50k-20261120/tests-word.log) ·
[Test kaynağı](../tests/word_dictionary.rs)

## Ölçüm sınırları

- Slot dosyalarına yalnız okumak için erişildi. Sözlükler A kollarında yeniden
  adlandırılarak gizlendi, sonunda silindi. Her koşuda slotun 124 dosyalık ad,
  boyut ve SHA-256 envanteri başlangıçla aynı.
- Corpus, sorgu kataloğu ve yeni DB üretilmedi. Harness release, ThinLTO,
  CGU1, sözlük özelliği açık. Trigram kolları aynı ikilide sözlük dosyası
  olmadan çalıştı. İkili SHA status'ta.
- 64 kelimelik eşik ve AND kuralı, ölçülen aynı 41 sorgudan seçildi. Başka
  sorgu kümesinde doğrulanmadı.
- Gerçek soğuk cache, yazıcı ile eşzamanlı yük, 4R kapısı, temiz 3 run'lı
  yerleşim, 500k, churn sonrası sözlük disk payı ve flush/merge sırasında
  sözlük üretimi ölçülmedi.
- RAM değerleri harness sürecinin Windows private commit sayacıdır.
- İlk prototip koşusu önce `Database` handle'ı üzerinden sorguladı. Bu yolda
  her sorguda, sonuçsuz sorgularda bile ~160 ms taban görüldü. Bütün tablolar
  önceki ölçümlerle aynı snapshot okuyucudan. Handle yolundaki tabanın nedeni
  incelenmedi.
  [Handle koşusu](benchmarks/word-dictionary-50k-20261120/summary-database-handle.json)

## Sonraki adımlar

1. **Disk.** Sözlüğü run başına değil merge çıktısında üret. Kalıcı çözüm
   olarak belge trigram posting'lerinin yerine geçmesini ölç. Bugün iki indeks
   yan yana duruyor.
2. **Yazma yolu.** Flush ve merge sırasında üret. Ingest süresi ve RAM tepesi
   ayrı ölçülmeli.
3. **Eşzamanlı yük ve soğuk cache.** 4R kapısını ve gerçek soğuk açılışı
   sözlüklü düzende ölç.
