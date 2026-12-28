# Siftwake yol haritası

22 Aralık 2026. Açık işlerin hepsi tek sırada. Ayrıntı ve ölçümler
[açık işlerde](OPEN-WORK.md); burada yalnız sıra, neden ve bitiş ölçütü var.

**Durum:** sıra 22 Aralık'ta kullanıcı tarafından onaylandı. 0.4.0'ın biçim
tasarımı denemeden sonra ayrıca onaylanacak.

## Kurallar

- Her işten önce kısa ölçüm: neden kanıtlanmadan düzeltme yazılmaz.
- Beklenen kazanç çıkmazsa iş bırakılır, nedeni yazılır, sıradakine geçilir.
- Veri kaybı veya yanlış sonuç her şeyin önüne geçer. Diğer yeni bulgular
  listeye yazılır, sırayı değiştirmez.
- Her iş C ABI'ye de taşınır ve [standart paketin](../tools/validation/README.md)
  gereken bölümüyle kapanır.
- Biçim yalnız 0.4.0'da ve bir kez değişir: türetilmiş arama önbellekleri.
  `.fdb` değişmez; disk küçültme bunu gerektirirse ayrıca sorulur.

## 0.3.5: yazma hızı

| # | İş | Bitti sayılması için |
| --- | --- | --- |
| 1 | Uzun commit takılmaları (kod yazıldı, standart paket koşuyor) | En uzun küçük commit ~1 s → ~0,1 s; RAM ve arama ölçülmüş |
| 2 | Küçük commit'te diske bekleme sayısı (~10). Önce hangi beklemelerin güvenle kalkabileceği kanıtlanır, sonra deneme ölçümü | 1 belge 15–17 ms'den 8–10 ms'ye (tahmin). Kesinti testleri temiz |
| 3 | 2 ve 8 saatlik yük testleri, sürüm sonunda bir kez | Kullanıcı onayıyla koşulur; koşulmazsa sürüm notunda yazılır |

2. iş için sınır: deneme ölçümü belirgin kazanç göstermezse uzatılmaz. Hafif
WAL 0.4.0'da varsayılan olunca aynı sorunu daha kökten çözecek.

## 0.3.6: arama kararlılığı ve bellek (yayınlandı, 23 Aralık)

BM25'ten önce, çünkü BM25 aynı arama yolunun üstüne kurulacak. Biçim değişmez.

| # | İş | İlk adım | Bitti sayılması için |
| --- | --- | --- | --- |
| 1 | Güncelleme/silmeden sonra yavaş alt dize (1 milyonda 80–350 ms, 50 binde 8–12 ms) | İkisi aynı neden mi ayır; şüpheli `fits_first_page` eşiği | Yüklemeden hemen sonraki süreye yakın (2,4 ms) |
| 2 | Yük altında ara sıra 460–855 ms arama | Yavaş anı birleştirme, bakım ve kilitle eşleştir | Nedeni kanıtlı; o dilimler de 10–50 ms bandında |
| 3 | Aramaya denk gelen bozuk belge sonucu hataya çeviriyor | Davranışı kararlaştır: sağlamları döndür ve uyar mı, hata mı | Karar uygulanmış, C ABI'de görünür, testli |
| 4 | Linux'ta sürekli yükte bellek büyümesi (81 → 127 MB) | 30 dakikalık jemalloc koşusu; motorun kısa ömürlü ayırmaları | Motor kaynaklı pay azaltılmış ya da host için README notu |
| 5 | Başlığı bozuk önbellek uyarısız yeniden kuruluyor | — | `INDEX_DAMAGED`/`REPAIRED` geliyor, testli |
| 6 | 1 milyon belgede arama belleği. **Eski kıyas (38 MB; Tantivy ~1, SQLite ~10) veritabanı kapatıldıktan sonra okunmuş**: kapanınca glibc’nin geri vermediği bellek (motorun canlı payı 0,2 MB). Açıkken motor 17,7–31,6 MB tutuyor; rakiplerin açık hali ölçülmedi, tepe RSS 49 / Tantivy 13 / SQLite 40 MB (22 Aralık) | Belleği parça başına kalemlere ayır | Nedeni kanıtlı, büyüme azaltılmış |
| 7 | Aralık filtresi (1 milyonda 136–166 ms; Tantivy 5–19). 0.4.0'dan alındı, biçim istemiyor (22 Aralık, kullanıcı kararı) | Neden kodda görüldü: aralıktaki her farklı değer için ayrı liste toplanıyor, hem de kelimeden önce. Deneme: önce kelime, değer sıralama dosyasından ya da adayın belgesinden | Tantivy bandı; sıralama alanı olmayan filtrede de yavaşlama yok; sonuçlar modelle aynı |
| 8 | Açılış: 1 milyonda sıcak 0,67–0,73 s, soğuk ~1 s; Tantivy/SQLite sıcakta <1 ms (22 Aralık, kullanıcı kararı) | Nedeni profilde görüldü: parçaların anahtar aralıkları çakışınca `open_masks::sweep` bütün anahtarları geziyor. Maskeler türetilmiş dosyada saklanır; tutmuyorsa ya da bozuksa bugünkü gibi hesaplanır | Süre belge sayısıyla artmıyor; bozuk, eksik ve eski dosyada sonuçlar modelle aynı; commit yavaşlamıyor |

En başta, 0.3.5'ten taşınan iş: **birleştirme kuralı**. Üç sorun aynı yere
bağlanıyor: diske yazılan veri (1 milyonluk yüklemede 12 GB, Tantivy 5),
1 milyonda ~%8 yavaşlayan arama (16–18 parça) ve sürekli yükte kalan tek tük
uzun commit (25 dakikada 149 dilimin 11'inde >300 ms, en uzunu 1,6 s; parça
sayısının ~20'ye çıktığı bölümde).

### Çalışma planı

| Sıra | Adım | Karar |
| --- | --- | --- |
| 1 | **Ölçüldü** ([veri](benchmarks/next-0.3.6-20261222/written-by-file.txt)): 300 bin belgelik yüklemede yazılan 2,0 GB'ın yaklaşık yarısı indeks kurulurken yazılıp silinen geçici dosyalar (`spill` %22, `postings` %17, `input` %6, `records` %5, `stream` %2); `.fdb` %23, `.build` (indeks) %19, sözlük %5 | Geçici dosyalar: **yapıldı; Linux ve Windows paketi geçti, Linux'ta zorla kapatma son pakette** ([sonuç](benchmarks/temporary-files-20261223/summary.txt)): yazılan veri −%27–33, 1 milyonda 12,3 → 8,2 GB. Birleştirme kuralı ikinci sırada |
| 2 | **Nedeni kanıtlandı** ([kayıt](benchmarks/next-0.3.6-20261222/recorder-long-commits.txt)): 25 dakikada 12 uzun commit'in hepsinde parça sayısı 20–21, büyük birleştirme sürüyor, küçüğü başlamamış; commit büyüğün bitmesini bekliyor (en çok 2,5 s) | İlk iş. Sınırda küçük birleştirme her koşulda başlayabilmeli (`relieve_runs`); testi, 25 dakikalık yük ve standart paket |
| 3 | Kuralı dene: 8–16 girdi, tekrar birleşemeyecek kadar büyük ama yarı boş çıktı yok ([model](benchmarks/merge-rule-model/README.md): 16 → 14 parça, yeniden yazma 3,1 → 2,0 kat; ölçülmedi) | Aynı makinede 1 milyonluk yükleme ve 25 dakikalık yük, eski/yeni sırayla. Yazılan veri ve arama iyileşmezse bırakılır |
| 4 | **Ölçüldü** ([veri](benchmarks/next-0.3.6-20261222/experiments.txt)), 1 milyon belge: açılış 17,5 MB, tarihe göre sıralama +12 MB (belge başına 12 bayt, kapanana kadar kalıyor), aralık filtresi ~10 MB (işi bitince boş, glibc tutuyor); kelime/önek/alt dize < 1 MB | **Yapıldı, standart paket koşmadı** ([sonuç](benchmarks/open-memory-20261223/summary.txt)): açılış 17 → 6,9 MB, tarih sıralamasından sonra 31 → 7,8 MB. Aralık filtresi (7. iş) de yazıldı ([sonuç](benchmarks/range-filter-20261223/summary.txt)): 105–125 → 0,1–1,4 ms |
| 5 | Alt dize (1. iş). **64 parçacık sınırı neden değil:** 64 ve 4.096 ile fark yok (100 bin, ikişer tur). Silme ve bakım sonrası 0,2–0,7 ms, güncelleme/ekleme sonrası 2–4 ms | Bakımdan önceki parçaların sorgu yolunu profille; yavaşlayan parçaları ayır |
| 6 | Bozuk belge ve bozuk başlık (3. ve 5. iş) | 3. işte davranışı kullanıcı seçer |
| 7 | Bellek büyümesi (4. iş), sonra yük altında aramayı yeniden ölç (2. iş) | 2. işin tarihe göre sıralı bölümü 0.3.5'te çözüldü; kalan varsa sürer |

Her ölçüm bir önceki sürümle aynı gün ve aynı makinede yapılır.

### 0.3.6'ya eklenenler (23 Aralık, kullanıcı kararı)

Ayrı bir ara sürüm yok; bunlar bitmeden 0.3.6 yayınlanmaz.

| # | İş | İlk adım | Bitti sayılması için |
| --- | --- | --- | --- |
| 1 | İki harfli, hiç geçmeyen alt dize (1 milyonda 2,4 s) | Yazıldı: 123 ms (hedef onlarca ms'ydi); tam test bekliyor | Onlarca ms; yaygın iki harfte yavaşlama yok |
| 2 | Üç harfli kimlik parçaları (47–137 ms) | Yazıldı: 11–20 ms; tam test bekliyor | Yaygın hecede kayıp olmadan kazanç |
| 3 | Windows'ta 150–380 ms'lik commit beklemeleri. **Kısmen** ([özet](benchmarks/load-stalls-20261223/summary.txt)): Defender kapanan her dosyayı tarıyor; kapatma arka plana alındı, arama p99 8,8 → 6,6 ms, 150 ms üstü commit 20–25 → 7–20. Kalanın nedeni kesin değil | Aynı yükü hızlı diskte koş (P10 diski 500 yazma/s sınırında) | 150 ms üstü dilim Linux'takine yakın ya da neden Windows'un/diskin kendisi |
| 4 | Yazar çalışırken arama sayısı %13–28 az (0.3.4'e göre). **Ölçüldü** ([özet](benchmarks/load-stalls-20261223/summary.txt)): aynı makinede 1/4/8 okuyucuda fark %11/%5/~0; yeni sürüm aynı sürede ~1,8 kat commit yapıyor. Yazarsız yeni sürüm hızlı. **Kalan fark kabul edildi** (23 Aralık, kullanıcı kararı) | Standart paket | Gerçek pay belli; motordan geliyorsa düzeltilmiş |

## 0.4.0: alaka sıralaması ve yeni varsayılan

**Beta beta çıkar** (24 Aralık, kullanıcı kararı): eski 0.5.0 işlerinin hepsi de
0.4.0'a girer, işler betalara bölünür. Aşağıdaki bölüşüm öneridir:

| Sürüm | İçerik | Tarih |
| --- | --- | --- |
| 0.4.0-beta.1 | Bu bölüm: BM25, hafif WAL varsayılanı, soğuk okuma, üç yavaşlık | Yayınlandı (24 Aralık) |
| 0.4.0-beta.2 | Disk boyutu (bitti), alaka aramasında Tantivy farkı, büyük commit CPU'su ve yükleme hızı, sınırsız tek commit; toplam yazılan veri (öneri, onaylanmadı) girmedi | Yayınlandı (25 Aralık) |
| 0.4.0-beta.3 | Büyük belge sonrası bakım süresi ve bakım RAM'i; kısa parçalı kelime içi alaka araması; açık dosya sayısının veritabanıyla büyümesi (25 Aralık, kullanıcı kararı); alaka aramasında bir hız turu daha: kelime başında üç kelimelik ve başlıktan seçilen sorgular, yalnız belge numarası isteyen aramalar (25 Aralık, kullanıcı kararı). İki harfli parçalı çok kelimeli aramalar 20–98 → 2–8 ms (26 Aralık); isteğe bağlı "hepsini birleştir" çağrısı (26 Aralık, kullanıcı kararı) | Hız işini bekliyordu (26 Aralık, kullanıcı kararı); kod yazıldı, standart paket son kodda geçti. 27 Aralık'ta ön sürüm olarak yayınlandı |
| 0.4.0 | Standart paket, 2 ve 8 saatlik yük, düzeltmeler; otomatik büyük birleştirme (27 Aralık, kullanıcı kararı). Testler geçti | Yayınlandı (28 Aralık) |
| 0.4.1 | C# kütüphanesi ve NuGet paketi (28 Aralık, kullanıcı kararı). Motor değişmedi | Yazıldı, yayınlanmadı |

Eski beta 2 ve 3 birleştirildi (24 Aralık, kullanıcı kararı): dosya biçimi
değişecekse **bir kez, beta 2'de** değişir. Bu yüzden disk boyutu ve sınırsız
commit'in biçim ihtiyacı kod yazılmadan birlikte tasarlanır. Beta 3 ve son
sürüm biçimi değiştirmez.

Takvim sıkışırsa sınırsız tek commit 0.4.0'dan sonraya bırakılır (25 Aralık,
kullanıcı kararı).

Her beta standart paketten geçer.

Ayrıntı: [BM25 yol haritası](ROADMAP-0.4.0-BM25.md).

1. **Tek biçim tasarımı.** BM25 bilgileri (sıklık, uzunluk, başlık). Aynı anda diskteki payların dökümü çıkarılır:
   disk küçültme biçim istiyorsa bu değişikliğe girer. Atılacak denemeyle ek
   disk, RAM ve sorgu süresi ölçülür; kullanıcı onaylar.
2. **BM25**, C ABI ile; sıra bağımsız modelle doğrulanır.
3. **Hafif WAL DLL'de seçenek olur** (C ABI 7, BM25 bayrağıyla birlikte; 6 numarayı 0.3.6 aldı);
   dizinsiz son kısım BM25 puanına girer. **Varsayılan da olur** (24 Aralık,
   kullanıcı kararı; önce 0.4.1'e ayrılmıştı). Şartlar: büyük belgede tepe RAM
   düşer (32 MiB belgede 65 MiB; varsayılan modda 18) ve aynı yazma hızında
   arama yavaşlığı ölçülür; iki modda standart paket. Tutmazsa seçenek kalır. İlk iki şart tuttu, kod
   yazıldı ([özet](benchmarks/light-default-20261224/summary.txt)); paket bekliyor.
4. **0.3.6'dan kalan üç yavaşlık** (23 Aralık, kullanıcı kararı):
   - "En yeni önce", 100–1.000 sonuçlu kelime: 1 milyonda 0,37 → 0,47 ve 0,44 → 1,49 ms. Ölçüt: tarihler belleğe alınmadan 0.3.5'e yakın. Durum: kod dalda; 1.000 sonuçta 1,30 → 1,18 ms ([ölçüm](benchmarks/date-order-20261223/walk-cost-1m.txt)), sonra başka bir veritabanında 1,75 → 0,97 ([ölçüm](benchmarks/search-speed-20261224/summary.txt)); 0.3.5 ile aynı veritabanında karşılaştırılmadı.
   - DLL, kelime başı "ve" anahtar sırasında 0,8–2,3 ms. Gerileme değilmiş: 0.3.5 de veritabanından veritabanına bu aralıkta (dört Windows paketi). Durum: kayıt numaraları sıralanmıyor, bit kümesiyle toplanıyor; Linux'ta 1,86 → 1,30 ms ([ölçüm](benchmarks/search-speed-20261224/summary.txt)), DLL'de iki veritabanında 0,84 → 0,83 ve 1,91 → 1,30.
   - Windows'ta 150–340 ms'lik commit beklemeleri. Önce neden; düzelme sözü yok.

## 0.4.0 betaları: verim (eski 0.5.0)

| # | İş | Bugün (karşılaştırma) |
| --- | --- | --- |
| 1 | Disk boyutu | **Yeterli** (24 Aralık, kullanıcı kararı): 1 milyonda 1.116 MB (beta 1 1.413–1.418; Tantivy 1.035). `grams.idx` küçültmesi yapılmayacak |
| 2 | Büyük commit'te CPU ve yükleme hızı | 10.000 belgede 1,75 s CPU (0,82); 1 milyon yükleme 123 s (105) |
| 3 | Büyük belge sonrası bakım | ~0,8 s (5 ms) |
| 4 | Sınırsız tek commit | Kodu yazıldı (25 Aralık): 1 milyon belge 47,6 s, 92 MB tepe RSS; standart paket geçti (Linux, Windows) |
| 5 | Neredeyse her kelimesi farklı metinde bakım RAM'i | 32 MiB belgede +17 MiB, geçici |

## Sırada değil

- **Gerçek elektrik kesintisi:** SSD'nin kendi önbelleğini kaybetmesi yalnız
  ayrı bir makinenin fişi çekilerek denenir. Donanım kararı kullanıcının.
- **Yeniden ölçülecek eski kayıtlar** (Kasım, eski sürüm): açılıştan ilk sonuç,
  boşta RAM. 0.3.5 sonunda bir kez ölçülür; hâlâ gerideyse bir 0.4.0 betasına girer.
- **İlk sayfa, yaygın kelime:** 0,84 ms (SQLite 0,008, Tantivy 1,0). Yeterince
  hızlı.
- **Tam sayım %7 yavaş, büyük aralıktan sonra kelime araması +0,07 ms:** etkisi
  küçük; 0.4.0 aynı yolu değiştirirken bakılır.
- **İlk bakımdan önce gram listesiz alt dize +%11:** bakımla kendiliğinden
  kapanıyor (17 Aralık kullanıcı kararı).
