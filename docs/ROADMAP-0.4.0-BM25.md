# 0.4.0 yol haritası: alaka sıralaması (BM25)

19 Aralık 2026. Kullanıcı kararı: konuşulanlar 0.4 yol haritası olarak
kaydedilsin, önce 0.3.4 ([dayanıklılık](DURABILITY-PLAN-0.3.4.md)) çıksın.
Kod yazılmadı, hiçbir maliyet ölçülmedi. Ayrıntılı tasarım ayrıca onaylanacak.

21 Aralık güncellemesi (kullanıcı kararı): araya yazma hızı için 0.3.5 girdi.
0.4.0'ın ikinci hedefi hafif WAL katmanını varsayılan yapmaktı.

22 Aralık güncellemesi (kullanıcı kararı): aralık filtresi 0.3.6'ya, hafif
WAL'in varsayılan olması 24 Aralık'ta yeniden 0.4.0'a alındı (beta.1).

## Uygulama planı (23 Aralık)

| # | İş | Durum |
| --- | --- | --- |
| 1 | DLL seçenekleri (C ABI 7): hafif yazma ve başlık saklama | Kod `0.4.0` dalında. Hafif yazmada süreç öldürme testi eklendi: 12 öldürme, onaylanan 327 çağrının hepsi yerinde (Windows). Standart paket iki modda geçti (24 Aralık) |
| 2 | İki kelimelik aramada hız | Başlık + metinde Tantivy geçildi (1 milyon yapay belge, deneme kodu); başlıksızda ve "ol ka" / "k t" gibi iki kısa parçada hâlâ yavaş (aşağıda) |
| 3 | Dosya biçimi: sayılar `words.idx` içinde, ~%5 ek disk, başlık ayrı puan; tam kelime varsa yalnız o puanlanır | **Kullanıcı onayladı (23 Aralık)** |
| 4 | Asıl kod: yazma, birleştirme, onarım; sürüm ve bozulma testleri | Kod yazıldı (SWWRD006, `src/segment/counts.rs`). Standart paket son kodda geçti (24 Aralık; [Linux](benchmarks/suite/20261224-0424-55f4fab5-worktree/status.txt), [Windows](benchmarks/suite/20261224-0424-55f4fab5-worktree-windows/status.txt)): Linux 480 test, süreç öldürme, dolu disk, doğruluk, yük, 20/20 zorla kapatma; Windows 10/10. `long` koşmadı |
| 5 | `Sort::Relevance`; filtre, silinmiş belge, üç ve daha çok kelime, dizinsiz son kısım (hafif yazma) | Kod yazıldı ve hızlandırıldı (`src/engine/relevance.rs`, `src/segment/words/relevance.rs`). Bağımsız modelle aynı sıra; Linux tam test son kodda geçti (480, 0 kalan) |
| 6 | DLL alaka bayrağı, `tick` yolu, testler | `SW_ORDER_RELEVANCE` eklendi, testler Linux ve Windows'ta geçti. DLL ile (Azure Windows, 50 bin gerçek belge, sıcak, sorgu başına ortancaların ortancası / en yavaşı): alt dize 0,45 / 1,57 ms, kelime başı 0,25 / 0,48, tam kelime 0,23 / 0,40 ([tablo](benchmarks/bm25-engine-20261223/dll/table.txt)) |
| 7 | Bağımsız modelle doğrulama, Tantivy ve SQLite kıyası, standart paket, sürüm | Son |

Hafif yazma (WAL) 0.4.0'da varsayılan olur (24 Aralık kararı).

## Amaç

Çok sonuç dönen aramada en ilgili belgeyi ilk sayfada göstermek. Bugün
sonuçlar yalnız anahtara veya bir tamsayı alanına (ör. `mtime`) göre sıralanır.

## Neden 0.4.0

Önbellek biçimi, arama API'si ve C ABI birlikte değişecek.

## Kararlar ve öneriler

| Konu | Durum | İçerik |
| --- | --- | --- |
| Kelime parçası | Karar (22 Kasım) | Tam kelime yüksek, kelime parçası düşük puanla listede kalır |
| API | Plan (22 Kasım) | `Sort::Relevance`; varsayılan sıra değişmez |
| Eşleşme | Öneri | Yine bütün kelimeler gerekir; yalnız sıra değişir |
| Tarih | Öneri | Puan yalnız alaka; eşit puanda anahtar sırası (önceki öneri "yeni belge önce" idi: eşit puanlı her belgenin sürümünü okumak gerekirdi). Tarihe göre ek puan sonra ayrı seçenek |
| Başlık | Öneri | Metinden yüksek ağırlık. C ABI başlığı boş saklıyor, ayrıca ele alınacak |
| Saklama | Öneri | Yeni bilgiler türetilmiş önbellekte; `.fdb` biçimi değişmez |

## Bugün eksik olan

Kelime listeleri (SWWRD005) yalnız hangi belgelerde geçtiğini tutuyor. Eksik:

- kelimenin belgede kaç kez geçtiği;
- belge uzunluğu (öneri: yaklaşık, tek bayt);
- eşleşmenin başlıkta mı metinde mi olduğu;
- blok başına en yüksek puanı hesaplatacak bilgi.

## Asıl risk: hız

Bugün sayfa dolunca durulabiliyor. En iyi 50 için daha çok eşleşmeye bakmak
gerekir; en zoru sık kelimeler ("ve"). Aday yöntem blok atlama (Block-Max
WAND): ilk 50'ye giremeyecek bloklar açılmaz. Kelime başı eşleşmesinde bir
terim çok sayıda kelimeye açıldığı için üst sınır hesabı daha zor.

Çözülecek sorular: silinmiş/eski sürümlerin kelime sıklığına etkisi, koşular
arası ortak istatistik, önbelleği henüz olmayan koşular, kelime parçasının
puan formülü, yazma sürerken aynı snapshot'ta tutarlı puan.

## Sıra

1. Atılacak deneme: 50k'da ek disk, yükleme RAM'i ve sorgu süresi; blok
   atlamalı ve atlamasız.
2. Sonuca göre ayrıntılı tasarım ve kullanıcı onayı.
3. Biçim (sürüm ve bozulma testleriyle), puanlama, bakım, blok atlama.
4. C ABI bayrağı, başlık kipi, `tick` yolu ve testleri.
5. Her sonucu bağımsız modelle doğrulama; Tantivy ve FTS5 BM25 ile kıyas.

Bitiş: sıralar modelle aynı, mevcut sıralamalarda gerileme yok, disk/RAM/hız
bedeli ölçülmüş ve kabul edilmiş.

## Tasarım taslağı (22 Aralık, kod okumasıyla; onaylanmadı, ölçülmedi)

### Biçim: kelime dosyasının içine bölüm (23 Aralık'ta değişti)

**Yeni öneri: ayrı dosya yok.** Sayılar `words.idx` içinde ayrı bir bölüm olur
(SWWRD006). Neden: commit kelime dosyasını zaten yazıyor; ayrı dosya her
commit'e bir eşitleme, Windows'ta bir açma ve bir Defender taraması (ortanca
6 ms) daha ekler. Ayrı bölümü alaka istemeyen aramalar okumaz. Bedel: 0.3.x
kelime dosyaları ilk bakımda yeniden kurulur, bozulan sayı bölümü bütün kelime
dosyasını yeniden kurdurur. Aşağıdaki ilk taslak karşılaştırma için duruyor;
içerik tablosu iki düzende de geçerli.

#### İlk taslak: yanına ayrı dosya

Öneri: SWWRD005 aynı kalır, koşu başına yeni bir türetilmiş dosya eklenir
(`….freq.idx`, SWFRQ001). Neden:

- Alaka sıralaması istemeyen aramalar fazladan bayt okumaz, bugünkü hız korunur.
- Dosya eksik veya bozuksa yalnız o kurulur; bugünkü bozuk önbellek yolu geçerli.
- 0.3.x veritabanı yükleme istemez: bakım dosyayı belgelerden kurar.

İçinde:

| Bilgi | Taslak boyut |
| --- | --- |
| Kelimenin belgedeki sayısı, kelime listesiyle aynı sırada; bir bit başlıkta geçti mi | Eşleşme başına 1 bayt, denemede daha az |
| Belge uzunluğu (yaklaşık) | Belge başına 1 bayt |
| 128'den çok belgede geçen kelimede blok başına: son belge, listedeki yer, en yüksek puan girdileri | Yalnız sık kelimelerde |

Commit bugün kelimeyi belge başına bir kez topluyor (`words_build::add_part`);
sayı da tutulacak. Birleştirme sayıları belge açmadan, kelime listesindeki
eşlemeyle taşıyabilir.

### Puan

- **İstatistik:** belge sayısı, kelime sıklığı ve ortalama uzunluk bütün koşuların
  toplamı. Gizli (silinmiş/eski) sürümler birleştirmeye kadar sayılır; Lucene ve
  Tantivy de böyle. Koşular değişmediği için aynı snapshot'ta puan tutarlıdır.
- **Kelime parçası:** tam kelime kendi puanını alır. Parça eşleşmesi tek terim
  gibi puanlanır (sayı: eşleşen kelimelerin toplamı) ve sabit bir katsayıyla
  aşağı çekilir. Katsayı denemede seçilir.
- **Eşit puan:** önce yeni belge, sonra anahtar.
- **Kurulmamış dosya:** o koşunun eşleşen belgeleri açılıp sayılır. Bugün eksik
  tarih sırası böyle davrandığında yük altında 1 saniyelik aramalar çıktı
  (0.3.5). Bu yüzden commit, birleştirme ve temizleme dosyayı kendisi yazmalı;
  test bunu denetler.
- **Hafif WAL'in dizinsiz kısmı:** aday belge zaten okunuyor, sayı oradan gelir.
  Yalnız filtreyle belge açmadan sayılan alt dize yolu puan için belge açacak.

### C ABI (sürüm 7; 6 numarayı 0.3.6 aldı)

- `sw_content_open` seçenek almıyor. Boyut alanlı seçenek yapısıyla ikinci bir
  açılış çağrısı: hafif WAL ve başlık saklama.
- Alaka sıralaması için yeni sıralama bayrağı.
- DLL bugün verilen başlığı denetliyor ama **boş saklıyor**. Saklanmadıkça DLL'de
  başlık ağırlığının etkisi olmaz.

### Deneme ve kapılar

Atılacak kod, aynı 50 bin belge; sonra bulutta 1 milyon.

| Ölçü | Öneri sınır |
| --- | --- |
| Ek disk | En çok %8 |
| Yükleme süresi / tepe RAM | En çok +%10 / +5 MB |
| En ilgili 10, seyrek kelime | Bugünkü tarih sıralamasından yavaş değil |
| En ilgili 10, belgelerin yarısındaki kelime | Tantivy'nin BM25 süresi civarı |
| Alaka istemeyen aramalar | Değişim yok |

Sınırı aşarsa önce blok atlama ve bayt sayısı denenir; yine aşarsa kullanıcıya
seçenekleriyle dönülür.

### İlk boyut ölçümü (23 Aralık, atılacak kod)

[Kod](benchmarks/bm25-size-20261223/probe.rs), [çıktı](benchmarks/bm25-size-20261223/result.txt).
Aynı 50 bin belge tek parça gibi sayıldı; motor çalıştırılmadı. Bellekte, listeler
önceden açılmış, gizli belge ve disk okuması yok: süreler yalnız alt sınırdır.

- 11,4 milyon eşleşmenin %75'inde kelime belgede bir kez geçiyor.
- Sayıları saklamak: eşleşme başına bayt 11,4 MB; 128'lik paket 6,0 MB; "birden
  çok mu" biti + çoklar için yarım bayt **3,9 MB**. Uzunluklar 0,05 MB, blok
  sınırları 0,5 MB. Toplam ~4,5 MB: 134 MB'lık veritabanının **~%3,4'ü** (sınır %8).
- Tam kelimede en iyi 10: sık kelimelerde blok atlama işe yarıyor ("ve", 44.571
  belge: 349 bloğun 42'si okunuyor, 92 → 13 µs). Seyrek kelimede fark yok.
- **Asıl zorluk kelime başı eşleşmesi** (varsayılan kip): "ve" 3.783 kelimeye
  açılıyor, blok atlanamıyor, 326 µs. Belge sayısıyla doğrusal büyürse 1 milyonda
  ~7 ms, liste açma hariç. Denemenin ilk sorusu bu.

### Kelime başı puanı: çözüm yolu bulundu (23 Aralık, atılacak kod)

[Çıktı](benchmarks/bm25-size-20261223/word-start.txt); kodlar aynı klasörde. Aynı
50 bin belge ve dört kez tekrarlanmış hâli (200 bin). Listeler diskteki gibi
sıkıştırılmış ama bellekte; sözlük blokları, gizli belgeler, filtreler ve disk
okuması yok. Motorun süresi değildir.

**Kural:** belgenin puanı, eşleşen kelimelerin en iyisidir: tam kelime 1, kelime
parçası 0,3 katsayıyla. Bir parça en çok 0,3 alabildiği için ilk 10'un hepsi
bunun üstündeyse parça listeleri hiç açılmaz.

| 50 bin belge, ilk 10 | Eşleşen kayıt | Hepsini puanla | Yeni kural |
| --- | ---: | ---: | ---: |
| ve | 114.825 | 1.005 µs | 26 µs |
| ka | 378.067 | 3.622 µs | 1 µs |
| b | 876.387 | 11.526 µs | 8 µs |
| olm (tam kelime az veya yok) | 49.657 | – | 23 µs |
| ve bir | 238.958 | 2.067 µs | 412 µs |
| türkiye cumhuriyeti | 14.512 | 287 µs | 99 µs |

- **Kelime başına bir bayt sınır** (0,74 MB) tam kelimesi olmayan başlangıçlarda
  açılan kelimeyi yüzlerden 1–8'e indiriyor. Alınmalı.
- Sayılar 3,5 MB (başlık biti dahil, sayı 8 basamağa yuvarlanır), blok sınırları
  0,7 MB, kelime sınırları 0,7 MB, uzunluk 0,05 MB: **~5 MB, veritabanının ~%3,8'i**.
- **İki kelime: seyrek taraftan başlamak** ([çıktı](benchmarks/bm25-size-20261223/rarer-first.txt)).
  Eşleşmeler en yüksek alabilecekleri puana göre sıralı dört gruba ayrılır (tam+tam,
  tam+parça, parça+tam, parça+parça); her grupta az kayıtlı taraf okunur, öteki
  tarafta yalnız o belgelerin blokları açılır, puan yetmeyince durulur. 18
  sorgunun hepsinde ilk 10 puan, bütün kayıtları okuyan yolla aynı. 200 bin
  belgede "bir futbolcu" 4,4 → 0,45 ms, "ve istanbul" 0,67 → 0,25, "bir ka" 20 → 0,9.
- **Kalan en kötü durum:** iki terim de kısa ve ikisinin de tam kelimesi seyrekse
  ("ol ka" 200 binde 11 ms, "kull olm" 3,2 ms). Üç ve daha çok kelime denenmedi.
- Katsayı 0,3 ve başlık ağırlığı seçim değil, başlangıç değeri.

### Deneme adımları

Her adım sınırı aşarsa durulur; motorun asıl koduna deneme bitmeden girilmez.

1. **Kelime başı puanı. Tek kelimede bitti** (yukarıda); iki kelimede de yol bulundu; üç kelime denenmedi. Kıyaslanan iki yol: (a) belge başına sayıları toplayıp
   hepsini puanlamak; (b) önce tam kelimenin bloklarını puanlamak, parçaların
   alabileceği en yüksek puan ilk 10'a yetmiyorsa onları hiç açmamak. Parçalar
   düşük katsayılı olduğu için (b) sık kelimede çoğu listeyi atlayabilir.
2. **Gerçek dosya.** `words.idx` içinde yeni bölüm; "bir bit + yarım bayt" düzeni,
   sık kelimede blok sınırları. Commit sayıları `words_build` tablosunda tutar;
   birleştirme belge açmadan taşır.
3. **Ölçüm, 50 bin gerçek ve bulutta 1 milyon yapay belge:** disk, yükleme
   süresi, tepe RAM, yazılan veri, ilk 10 ve ilk 50; Tantivy BM25 ve FTS5
   `bm25()` aynı oturumda. Alaka istemeyen aramalar 0.3.6 ile aynı kalmalı.
4. **Sıra kalitesi.** Parça katsayısı ve başlık ağırlığı: 41 sorgunun ilk 10'u
   yan yana listelenir, kullanıcı bakar. Eldeki veride doğru cevap etiketi yok;
   kalite için sayısal iddia yazılmaz.
5. Sonuçlarla biçim onayı; sonra gerçek kod.

### İki kelimelik aramaları hızlandırmak (23 Aralık, kullanıcı kararı: 0.4.0'a girer)

Kullanıcı: sorguda yavaş kalırsak BM25'in anlamı yok. Bu iş bitmeden 0.4.0 çıkmaz.

Motorun içindeki deneme ([sonuç](benchmarks/bm25-engine-20261223/result.txt), aynı
klasörde ham veri ve deneme kodu). İlk 10 belge, belgeler dahil, sıcak, ortanca ms.
Tantivy yalnız tam kelimeye bakar, Siftwake kelimenin devamına da.

| Arama | Belge | Siftwake | Tantivy |
| --- | --- | ---: | ---: |
| türkiye cumhuriyeti | 50 bin gerçek | 0,24 | 0,16 |
| büyük istanbul | 50 bin gerçek | 0,38 | 0,17 |
| bir futbolcu | 50 bin gerçek | 1,6 | 0,18 |
| ol ka | 50 bin gerçek | 18 | 0,02 |
| fatura rapor | 1 milyon yapay | 11 | 7,9 |
| ve bir | 1 milyon yapay | 16,6 | 16,3 |
| k t | 1 milyon yapay | 184 | – |

Nedenler: "bir futbolcu" 2.488 kelime listesi açıyor (bir*, futbolcu*); belge
uzunlukları ve gizli belge maskesi her aramada baştan okunuyor (1 milyonda ~1 ms).

1. Belge uzunluklarını her aramada baştan okumamak (gereken sayfalar veya sınırlı bellek).
2. İlk 10'a giremeyecek kelime devamlarını açmadan elemek: bugünkü sınır bütün
   aralığın en iyisi; öteki terimin gerçekte okunan en iyi puanıyla daraltılacak.
3. Önce seyrek terimin belgeleri; sık terimde yalnız o belgelerin blokları.

**Denendi (23 Aralık, atılacak kod; en çok dört kelime).** 50 bin gerçek belge, PC,
sıcak, ilk 10, belgeler dahil, üç turun ortancası, ms
(tablonun ham verisi saklanmadı; kod aynı klasörde
`code/*-2.rs`). "Önce" aynı gün, ilk denemenin üç turu.

| Arama | Önce | Şimdi |
| --- | ---: | ---: |
| türkiye cumhuriyeti | 0,62 | 0,58 |
| büyük istanbul | 0,33 | 0,44 |
| bir futbolcu | 1,74 | 0,44 |
| ve bir | 0,76 | 0,75 |
| bir ka | 0,90 | 0,15 |
| kull olm | 2,61 | 2,32 |
| k t | 26,3 | 1,2 |
| ol ka | 18,8 | 11,7 |
| türkiye büyük millet | – | 1,1 |
| bir futbol takımı | – | 1,6 |
| ve bir ka | – | 0,63 |
| ol ka mi | – | 26 |

- **Kural değişti (öneri):** belgede kelimenin tam hâli varsa yalnız o puanlanır;
  parçalar yalnız tam hâl yoksa sayılır. Böylece binlerce parça listesi elenebiliyor.
- Az aday kalınca (çoğu aramada 5–20 belge) listeler açılmaz; adayın metni
  okunup puanlanır.
- Komşu kısa listeler birlikte okunur; sayılar yalnız aday eşleşince açılır;
  belge uzunlukları gerektikçe okunur.
- Doğruluk: 22 sorgu, bir–dört kelime, puanlar belgelerin kendisinden hesaplanan
  sıralamayla aynı; metin okuma yolu zorla açılınca da.
- Sonraki ayar (en iyi adaylar listelerden önce metinden puanlanır; ayar 4, üç
  tur): "ol ka" 5,7, "ol ka mi" 18, "kull olm" 2,8 ms. Ayar 3 seçildi
  ve ilk denemeyle dönüşümlü beş tur ölçüldü; Tantivy aynı oturumda
  ([ham veri](benchmarks/bm25-engine-20261223/two-words-now.txt)). PC o sırada
  meşguldü, süreler üstteki tablodan ~1,4 kat uzun; yalnız oranlar karşılaştırılır.
- **Kalan:** hiçbir terimin yaygın tam hâli yoksa ("ol ka", "ol ka mi", "kull olm").
  Bugünkü tarih sıralı arama aynı sorgularda 13,9 / 16,4 / 2,3 ms. 1 milyon belgede yeni kod ölçülmedi.

**1 milyon yapay belge (23 Aralık, Linux, sıcak, ilk 10, ortanca ms).** Ham veri:
[ilk koşu](benchmarks/bm25-engine-20261223/1m/two-words-1m.txt), en iyi blok önce:
[başlıklı](benchmarks/bm25-engine-20261223/1m/best-first-titles-1m.txt),
[başlıksız](benchmarks/bm25-engine-20261223/1m/best-first-no-titles-1m.txt).

| Arama | Başlıklı: önceki → en iyi blok önce | Başlıksız: önceki → en iyi blok önce | Tantivy, başlık + metin | Tantivy, yalnız metin |
| --- | ---: | ---: | ---: | ---: |
| ve bir | 17,5 → 17,1 | 18,8 → 20,0 | 16,6 | 1,12 |
| fatura rapor | 11,8 → 13,9 | 9,8 → 9,2 | 8,0 | 0,72 |
| istanbul fatura | 11,2 → 10,1 | 6,5 → 5,0 | 10,9 | 0,40 |
| ve k1at | 3,7 → 2,6 | 2,7 → 1,8 | 3,9 | 0,15 |
| ve bir fatura | 17,3 → 18,9 | 8,5 → 6,3 | 17,9 | 0,37 |
| fatura rapor istanbul | 16,6 → 19,9 | 12,1 → 13,2 | 13,6 | 1,42 |
| ol ka | 37,4 → 37,6 | 39,8 → 39,7 | – | – |
| k t | 75 → 76 | 55 → 55 | – | – |

- "En iyi blok önce" karışık sonuç verdi, işi çözmedi. Başlıksızda bile Tantivy'nin
  yalnız metin araması 9–18 kat hızlı. Oradaki aramalar kayıtların çoğunu okuyor ("ve bir":
  823–937 bin kayıt): blokların üst sınırı neredeyse hiçbir bloğu elemiyor.
- Bunun nedeni aşağıda bulundu ve denemede düzeltildi.

**Neden bulundu, denemede düzeltildi (23 Aralık akşamı).** Aynı makine, aynı 1 milyon
yapay belge, sıcak, ilk 10, belgeler dahil, ortanca ms; üç dönüşümlü tur, Tantivy
aynı oturumda. Ham veri: [klasör](benchmarks/bm25-engine-20261223/1m/exact-bounds),
kod `code/*-3.rs`.

1. Blok sınırı bir bayta yukarı yuvarlanıyordu. Sık kelimelerde puanlar birbirine
   çok yakın olduğu için yuvarlanmış sınır hep "belki girer" diyordu. Artık sınır
   tam sayı olarak (4 bayt) saklanıyor: kelime dosyası +%0,5–0,7.
2. Blokların çoğu gerekiyorsa liste tek seferde okunuyor; blok açma hızlandı.
3. Puanı eşit belgelerde sıra belli (belge numarası büyük olan önce); sayfa en
   yüksek puanla dolunca arama duruyor. İlk hâli eşit puanlı belgeleri rastgele
   düşürüyordu; oracle artık belge sırasını da karşılaştırıyor ve o hatayı yakalıyor.
   Asıl kodda numara yerine "yeni belge önce" kuralı gerekecek.

| Arama | Başlıklı: önce → şimdi | Tantivy, başlık + metin | Başlıksız: önce → şimdi | Tantivy, yalnız metin |
| --- | ---: | ---: | ---: | ---: |
| ve | 5,2 → 0,46 | 5,6 | 8,7 → 0,46 | 3,0 |
| bir | 8,0 → 0,81 | 5,2 | 10,1 → 0,68 | 3,0 |
| ve bir | 17,3 → 6,1 | 17,2 | 19,9 → 4,5 | 1,11 |
| fatura rapor | 14,0 → 5,9 | 8,1 | 9,2 → 3,8 | 0,71 |
| istanbul fatura | 10,2 → 4,8 | 11,1 | 5,1 → 3,2 | 0,35 |
| ve k1at | 2,8 → 2,5 | 3,9 | 1,9 → 1,8 | 0,18 |
| k1at ve bir | 5,7 → 4,3 | 7,3 | 3,5 → 2,5 | 0,40 |
| ve bir fatura | 19,0 → 8,0 | 18,3 | 6,3 → 3,6 | 0,37 |
| fatura rapor istanbul | 19,9 → 9,0 | 14,0 | 13,2 → 6,2 | 1,41 |
| ol ka | 38 → 31 | – | 39 → 35 | – |
| k t | 76 → 57 | – | 56 → 38 | – |

- Başlık + metin aramasında dokuz sorgunun dokuzunda Tantivy'den hızlı.
- **Kalan:** başlıksız iki–üç kelimede Tantivy'nin yalnız metin araması hâlâ 4–10
  kat hızlı (Tantivy yalnız tam kelimeye bakar, bizim arama kelime devamlarına da). "ol ka" ve "k t" hâlâ 31–57 ms.
- Ölçülmedi: gerçek 50 bin belgede bu hâli, Windows, soğuk açılış, yazma sürerken arama.

Hedef (öneri, kullanıcı onaylamadı): iki tam kelimede Tantivy'nin en çok 1,5 katı;
"bir futbolcu" ≤ 0,5 ms; iki kısa parçada ("ol ka", "k t") bugünkü tarih sıralı
aramadan yavaş değil. Üç kelime de burada ölçülür.

**Biçimin bedeli (23 Aralık, 0.3.6'ya karşı, Linux, dönüşümlü üç tur;
[ham veri](benchmarks/bm25-engine-20261223/format-cost)).** 50 bin gerçek belge:
yükleme ortancası 7,4 → 8,2 sn, disk +%5, words.idx 23,7 → 29,9 MB. 1 milyon yapay
belge: yükleme ortalaması 51,3 → 57,1 sn (+%11, sınır +%10, turlar oynak), tepe
RAM 65,3 → 67,6 MB, disk +%5. Eski sıralamalar 50 binde çoğunlukla aynı; "ve bir"
7,3 → 7,8 ms.

**Son kod (24 Aralık; [ham veri](benchmarks/bm25-engine-20261223/engine/load-final.txt)).**
50 bin gerçek belge, altı dönüşümlü tur, ortanca: yükleme 6,74 → 7,03 sn (+%4), CPU
23,5 → 25,2 sn (+%7), disk +%5. Eski anahtar sırasında "ve" / "bir" aynı parça
düzeninde ~%3 yavaş; parça düzeni şansa göre bundan çok daha fazla oynatıyor.

**Alaka sırasının hızı (24 Aralık, Linux, sıcak, ilk 10, belgeler dahil, ms;
[tablo](benchmarks/bm25-engine-20261223/engine/table.txt)).** Tantivy başlık + metinde
ve yalnız tam kelime arar; Siftwake kelimeyi içeren kelimeleri de arar.

| Sorgu | Siftwake | Tantivy |
| --- | --- | --- |
| 1 milyon yapay: ve | 0,67 | 5,40 |
| 1 milyon yapay: ve bir | 6,1 | 18,0 |
| 1 milyon yapay: fatura rapor | 5,4 | 8,3 |
| 1 milyon yapay: ol ka | 38 | tam kelime yok |
| 1 milyon yapay: k t | 75 | tam kelime yok |
| 50 bin gerçek: ve | 0,27 | 0,46 |
| 50 bin gerçek: ve bir | 0,42 | 1,35 |
| 50 bin gerçek: türkiye cumhuriyeti | 0,64 | 0,36 |
| 50 bin gerçek: bir futbolcu | 0,73 | 0,39 |
| 50 bin gerçek: ol ka | 11,6 | 0,03 |

İlk 50'de bazı sorgularda geride: "bir futbolcu" 3,6 / 0,4; "bir ka" 9,4 / 0,3;
yapayda "k1at ve bir" 12,5 / 7,6 ve "fatura rapor istanbul" 25,7 / 14,4 ms.
Tantivy'nin yalnız metin araması çok kelimede yine 4–10 kat önde. Bir aramada
tepe RSS 1 milyonda 8 → 16 MB. Soğuk ve yazma altındaki ölçüm hemen aşağıda.

### Soğuk ve yazma altında (24 Aralık)

1 milyon yapay belge, Linux VM (ağ diski), ilk 10 sonuç, belgelerle; Tantivy
başlık + metin. [Tablo ve ham veri](benchmarks/bm25-engine-20261223/cold-writes/table.txt).

| Arama | Sıcak: Siftwake / Tantivy / FTS5 tam kelime | Soğuk: Siftwake / Tantivy | Yazar yanında p50: Siftwake / Tantivy | p99 |
| --- | ---: | ---: | ---: | ---: |
| ve | 0,62 / 5,5 / 1.044 | 99 / 25 | 2,3 / 7,1 | 10,8 / 11,2 |
| ve bir | 6,3 / 16,7 / 955 | 198 / 40 | 12,2 / 20,3 | 25 / 29 |
| fatura rapor | 5,8 / 8,2 / 153 | 167 / 32 | 11,6 / 9,8 | 23 / 13 |
| fatura rapor istanbul | 8,8 / 13,7 / 190 | 222 / 40 | 16,6 / 16,4 | 31 / 22 |
| k t | 78 / tam kelime yok / ölçülmedi | 1.592 / – | – | – |

- **Soğukta 4–6 kat gerideyiz.** Sayfa önbelleği boşaltılıp veritabanı yeni
  açıldı. Açılış süresi ayrıca 87–99 ms (Tantivy 6–8). `strace`: "ve" için
  birinci sorguya kadar `words.idx`ten 512 ayrı okuma, 144'ü diskten; 14
  koşunun her biri sırayla okunuyor, her okuma ağ diskinde ~0,65 ms. Diğer
  sıralarda da büyük veride soğuk okuma yavaş; bu sürüme özgü değil.
- **Yazarken** süre yaklaşık iki katına çıkıyor (Tantivy ~1,2 kat). Yazar 50'şer
  yeni belge ekledi; commit ortancası 13 ms, Tantivy'de 29. Tek okuyucu.
- **Okumalar yan yana (24 Aralık, kullanıcı 0.4.0'a ekledi; `src/engine/ahead.rs`).**
  Bir koşunun işi 1 ms'yi aşarsa kalan koşular en çok 7 yardımcı iş
  parçacığıyla (bütün süreçte 16) okunur: mühürlü açılış, alaka aramasının
  sözlük ve liste okumaları, sonuç belgeleri. Aynı makinede önce → sonra,
  ortanca: açılış 70 → 18 ms; açılış + ilk arama "ve" 161 → 73, "ve bir"
  235 → 126, "fatura rapor" 213 → 106 ms. Sıcak süreler, tepe RSS ve yazar
  yanındaki p50/p99 gürültü içinde aynı. 15 yardımcı daha hızlı değildi.
  "k t" (1,2 → 1,1 s) ve "ol ka" (361 → 320 ms) az değişti: orada süre
  belgeleri tek tek okumakta. [Veri](benchmarks/bm25-engine-20261223/read-ahead/table.txt).
  Açık: tam test ve standart paket bu kodla koşmadı; Windows ölçülmedi;
  anahtar ve tarih sırasındaki ilk arama yalnız açılıştan kazandı.
- **Kısa parçalar (24 Aralık).** Yapay belgede "k t" 78 ms ama gerçek 50 bin
  belgede 1,8 ms, "ol ka" 9,9 ms (ilk 10). Belge okumayı kısmak yapayı hızlandırıp
  gerçeği yavaşlattı ("k t" 30 ms); ayar değişmedi ([ölçüm](benchmarks/search-speed-20261224/summary.txt)).
- Koşmayan: Windows'ta soğuk, yazar yanında C ABI, gerçek derlemde soğuk.

### 0.4.0'dan ayrılanlar (22 Aralık, kullanıcı kararı)

- **Aralık filtresi 0.3.6'ya.** Yeni biçim istemiyor: yavaşlık, aralıktaki her
  farklı değer için ayrı liste toplanmasından ve bunun kelimeden önce
  yapılmasından. `Options::sorted_fields` alanlarının belge başına değeri
  bugün `order.idx` / `sort-….idx` içinde duruyor.
- **Hafif WAL varsayılanı 0.4.1'e** (24 Aralık'ta geri alındı, 0.4.0'da)**.** 0.4.0'da DLL seçeneği olarak gelir. İki
  büyük değişiklik aynı sürümde olursa bir gerilemenin kaynağı zor ayrılır;
  0.3.5'te bunu yaşadık.

### Kullanıcının kararı gerekenler

1. ~~DLL başlığı saklasın mı?~~ **Saklayacak** (23 Aralık; karar bana bırakıldı, öneri uygulandı). Eski DLL belgelerinin başlığı yeniden eklenene kadar boş kalır.
2. Denemeden sonra: dosya biçimi.
