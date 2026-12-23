# 0.4.0 yol haritası: alaka sıralaması (BM25)

19 Aralık 2026. Kullanıcı kararı: konuşulanlar 0.4 yol haritası olarak
kaydedilsin, önce 0.3.4 ([dayanıklılık](DURABILITY-PLAN-0.3.4.md)) çıksın.
Kod yazılmadı, hiçbir maliyet ölçülmedi. Ayrıntılı tasarım ayrıca onaylanacak.

21 Aralık güncellemesi (kullanıcı kararı): araya yazma hızı için 0.3.5 girdi.
0.4.0'ın ikinci hedefi hafif WAL katmanını varsayılan yapmaktı.

22 Aralık güncellemesi (kullanıcı kararı): aralık filtresi 0.3.6'ya, hafif
WAL'in varsayılan olması 0.4.1'e ayrıldı. 0.4.0'da hafif WAL DLL seçeneğidir.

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

### Biçim: kelime dosyasına dokunma, yanına ayrı dosya koy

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

### 0.4.0'dan ayrılanlar (22 Aralık, kullanıcı kararı)

- **Aralık filtresi 0.3.6'ya.** Yeni biçim istemiyor: yavaşlık, aralıktaki her
  farklı değer için ayrı liste toplanmasından ve bunun kelimeden önce
  yapılmasından. `Options::sorted_fields` alanlarının belge başına değeri
  bugün `order.idx` / `sort-….idx` içinde duruyor.
- **Hafif WAL varsayılanı 0.4.1'e.** 0.4.0'da DLL seçeneği olarak gelir. İki
  büyük değişiklik aynı sürümde olursa bir gerilemenin kaynağı zor ayrılır;
  0.3.5'te bunu yaşadık.

### Kullanıcının kararı gerekenler

1. DLL başlığı saklasın mı? Saklarsa disk biraz artar, başlıkta geçen üstte çıkar.
