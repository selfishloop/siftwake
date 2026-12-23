# 0.4.0 yol haritası: alaka sıralaması (BM25)

19 Aralık 2026. Kullanıcı kararı: konuşulanlar 0.4 yol haritası olarak
kaydedilsin, önce 0.3.4 ([dayanıklılık](DURABILITY-PLAN-0.3.4.md)) çıksın.
Kod yazılmadı, hiçbir maliyet ölçülmedi. Ayrıntılı tasarım ayrıca onaylanacak.

21 Aralık güncellemesi (kullanıcı kararı): araya yazma hızı için 0.3.5 girdi.
0.4.0'ın ikinci hedefi hafif WAL katmanını varsayılan yapmaktı.

22 Aralık güncellemesi (kullanıcı kararı): aralık filtresi 0.3.6'ya, hafif
WAL'in varsayılan olması 0.4.1'e ayrıldı. 0.4.0'da hafif WAL DLL seçeneğidir.

## Uygulama planı (23 Aralık)

| # | İş | Durum |
| --- | --- | --- |
| 1 | DLL seçenekleri (C ABI 7): hafif yazma ve başlık saklama | Kod yazıldı, C ABI testleri Windows'ta geçti (27); [yama](drafts/0.4.0-c-abi-7.patch), dala alınmadı. Süreç öldürme testi ve DLL hız ölçümü eksik |
| 2 | İki kelimelik aramada hız | Sürüyor (aşağıda) |
| 3 | Dosya biçimi: sayılar `words.idx` içinde, ~%5 ek disk, başlık ayrı puan | Ölçüldü; **kullanıcı onayı bekliyor**, 2 bitince sorulacak |
| 4 | Asıl kod: yazma, birleştirme, onarım; sürüm ve bozulma testleri | 3'ten sonra |
| 5 | `Sort::Relevance`; filtre, silinmiş belge, üç ve daha çok kelime, dizinsiz son kısım (hafif yazma) | 3'ten sonra |
| 6 | DLL alaka bayrağı, `tick` yolu, testler | 5'ten sonra |
| 7 | Bağımsız modelle doğrulama, Tantivy ve SQLite kıyası, standart paket, sürüm | Son |

Hafif yazma (WAL) 0.4.0'da yalnız seçenektir; varsayılan olması 0.4.1'de.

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
| Tarih | Öneri | Puan yalnız alaka; eşit puanda yeni belge önce. Tarihe göre ek puan sonra ayrı seçenek |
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

Hedef (öneri, kullanıcı onaylamadı): iki tam kelimede Tantivy'nin en çok 1,5 katı;
"bir futbolcu" ≤ 0,5 ms; iki kısa parçada ("ol ka", "k t") bugünkü tarih sıralı
aramadan yavaş değil. Üç kelime de burada ölçülür.

### 0.4.0'dan ayrılanlar (22 Aralık, kullanıcı kararı)

- **Aralık filtresi 0.3.6'ya.** Yeni biçim istemiyor: yavaşlık, aralıktaki her
  farklı değer için ayrı liste toplanmasından ve bunun kelimeden önce
  yapılmasından. `Options::sorted_fields` alanlarının belge başına değeri
  bugün `order.idx` / `sort-….idx` içinde duruyor.
- **Hafif WAL varsayılanı 0.4.1'e.** 0.4.0'da DLL seçeneği olarak gelir. İki
  büyük değişiklik aynı sürümde olursa bir gerilemenin kaynağı zor ayrılır;
  0.3.5'te bunu yaşadık.

### Kullanıcının kararı gerekenler

1. ~~DLL başlığı saklasın mı?~~ **Saklayacak** (23 Aralık; karar bana bırakıldı, öneri uygulandı). Eski DLL belgelerinin başlığı yeniden eklenene kadar boş kalır.
2. Denemeden sonra: dosya biçimi.
