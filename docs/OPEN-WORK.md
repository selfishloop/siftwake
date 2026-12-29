# Siftwake açık işler

## 0.4.0 ve 0.4.1 sonucu (28 ve 29 Aralık)

- **0.4.1 sürümünden kalanlar** (29 Aralık): NuGet paketi nuget.org'a yüklenmedi (kullanıcının hesabı gerekiyor; paket GitHub
  sürümünde), yüklenince README ve `bindings/dotnet/README.md` kurulum satırları kısaltılacak. 8 saatlik yük bu kodla koşulmadı.
  Alaka sırası, 600 sorgu, 50 bin belge: 0,093 → 0,107 ms, 1 milyon kısa metin 0,100 → 0,105 ([ölçüm](benchmarks/final-20261229/results.txt));
  çoğu belge açma bedeli, çok dosyada yalnız anahtar 0,028 → 0,034 ms'nin nedeni incelenmedi.

- **Kısa belgelerde disk: 416 → 306 MB** (1 milyon ~311 baytlık belge; Tantivy 270,
  belge anahtarıyla 291). Dolu sözlük + küçük kayıt başlığı + 2.048 bayta kadar
  zstd; depolama biçimi 3. Belge getiren aramalar 0,007–0,018 ms uzadı
  ([ölçüm](benchmarks/short-docs-20261228/README.md)). Standart paket geçti
  (28 Aralık, 0.4.0'a karşı): Linux 546 test, 15 zorla kapatmada (Linux 10,
  Windows 5) kayıp yok, Linux'ta 30'ar dakikalık yüklerde en uzun commit 93 ms.
  C ABI: yüzey aynı (v10), DLL'de tipik arama 0,132 ms ile aynı, 50 bin makale
  134 → 124 MB. Kalan fark: anahtar, kayıt ve sıra dizinleri (45 MB) ile alt
  dize dizini (12,5 MB); Tantivy'de karşılıkları yok.
- **Sayı filtreli arama hızlandı** (28 Aralık; [ölçüm](benchmarks/number-filter-20261228/summary.txt);
  100 bin yapay belge, 1 KB, sıcak, tek okuyucu, 50 sonuç). Üç değişiklik:
  - **Küçük parçadaki 0,3 ms:** 1.024'ten az değerli parçada değer listeleri kelimeye bakılmadan tek tek okunuyordu; sonuçsuz
    aramada bile. Aşağıdaki "bazı veritabanlarında +0,3 ms" maddesinin nedeni buydu. Sonuçsuz filtre 0,30 → 0,008 ms.
  - Aday belge başına iş azaldı. Aynı veritabanında 100 eşleşme 0,90 → 0,50 ms (Tantivy 0,54), 1.000 eşleşme 1,05 → 0,63
    (Tantivy 0,57). 0.4.0 kendi veritabanında 0,41 ve 0,53: belgeyi açmanın (zstd) bedeli kalıyor.
  - Alan `sorted_fields` içindeyse değer sıra önbelleğinden okunuyor: 0,13 ve 0,075 ms. Bedeli belge başına 12 bayt.
  Dosya biçimi değişmedi.
- **Yaygın kelimede tam sayım 7 kat hızlandı; geçici yavaşlama düzeltildi** (28 Aralık; aynı dört 1 milyonluk veritabanı,
  Linux, sıcak, tek okuyucu; [ölçüm](benchmarks/number-filter-20261228/summary.txt)). Filtre değişikliğinden sonra paket, yaygın
  kelimede sayımı %21, kelime başı ve alt dizeyi %30'a kadar yavaş gösterdi. Neden: o kod değişmedi, ama derleyicinin yerleştirdiği
  yer kaydı; 500 bin sayının sıralı olduğunu tek tek denetleyen döngü yavaşladı. Denetim artık parça parça (vektör) yapılıyor, gizli ya da
  silinmiş belgesi olmayan parçada sonuçlar tek tek süzülmüyor. Belgelerin yarısında geçen kelime: sayım 3,58 → 0,50 ms, kelime başı
  0,69 → 0,59, alt dize 0,71 → 0,61. Silinmiş ya da değişmiş belgesi olan parçada sayım kazancı küçük kalır.
- **Çok yaygın kelimede ilk sonuçlar hızlandı** (29 Aralık, 0.4.1, kullanıcı kararı; [ölçüm](benchmarks/number-filter-20261228/summary.txt)).
  Kelimenin listesi ilk sonuç için bile baştan sona açılıyordu ya da (64 KB üstü) belgeler okunuyordu. Tam kelime ve belge
  numarası sırasında artık yalnız gerektiği kadarı açılıyor. 1 milyon belge, belgelerin yarısında geçen kelime: 1 sonuç 0,47 → 0,025 ms,
  100 sonuç 0,55 → 0,10, sayı filtreli 1,02 → 0,53. Tarihe ve alakaya göre sıralama, kelime başı ve alt dize aynı kaldı. Biçim değişmedi.
  64 KB'tan uzun listeli dosya (yaklaşık 520 binden çok belge) bu veritabanlarında yoktu, ayrıca ölçülmedi. Test: `tests/common_words.rs`.
- **0.4.1, `.swdb` koduyla standart paketin tamamı geçti** (29 Aralık; Linux [1](benchmarks/suite/20261229-0910-934201fb-worktree-vm1/),
  [2](benchmarks/suite/20261229-0921-934201fb-worktree-vm2/), [Windows](benchmarks/suite/20261229-0910-934201fb-worktree-windows/)): Linux 556 test, 0 hata;
  iki tarafta 10 zorla kapatma, 30 dakikalık yükler, Linux'ta 2 saatlik yük (yanlış sonuç 0, en uzun commit 292 ms). 0.4.0'dan yükseltme
  gerçek 0.4.0 programıyla denendi ([sonuç](benchmarks/upgrade-20261229/result.txt)): açılıyor, 0.4.0 geri açmayı reddediyor.
  DLL'de 41 sorgunun ortanca farkı yine +%4 (0,131 → 0,134 ms); ölçüm gürültüsü %3 olduğundan küçük bir yavaşlama dışlanamıyor.
  2 saatlik yükte özel bellek hafif arttı (145 → 159 MB). İncelendi (Linux, 30'ar dakika, [ölçüm](benchmarks/suite/20261229-1418-934201fb-worktree-heap/)):
  motorun elindeki 5–20 MB ve düz, artan 70–95 MB glibc'nin elinde tuttuğu boş yer; motorda sızıntı belirtisi yok. 2 saatlik koşunun kendisinde
  bu ayrım ölçülmedi. Çare: `MALLOC_ARENA_MAX=2` ya da motorun büyük geçici tamponlarını glibc dışından alması (açık iş). 8 saatlik yük bu kodla KOŞULMADI.
- **Önceki 0.4.1 kodunda standart paket** (29 Aralık; Linux [1](benchmarks/suite/20261228-2115-d6721db1-worktree-vm1/),
  [2](benchmarks/suite/20261228-2115-d6721db1-worktree-vm2/), [Windows](benchmarks/suite/20261228-2118-d6721db1-worktree-windows/); hafif WAL).
  Linux 552, Windows 560 test, 0 hata; süreç sonlandırma, doğruluk, birleştirme iki tarafta, dolu disk ve ekle/sil Linux'ta, 30 dakikalık yük
  ve 10 zorla kapatma Windows'ta. Linux zorla kapatma, Linux 30 dakikalık yük ve 2/8 saatlik koşular bu kodla KOŞULMADI. 0.4.0'a göre: 100 bin
  belge diskte 110 → 84 MB, 1 belgelik commit'in yazdığı 33,7 → 29,5 KB. Sırasız alanda sayı filtresi %10–17 yavaş (zstd bedeli). DLL'de 41
  sorgunun ortanca farkı +%4 (p50 0,119 → 0,124 ms), 41'in 35'i biraz yavaş. İncelendi: ölçüm gürültüsü sınırında, gerileme
  gösterilemedi ([ölçüm](benchmarks/dll-noise-20261229/summary.txt)).
- **Sayı filtresi C ABI'de ve C#'ta** (28 Aralık, 0.4.1, kullanıcı isteği): `sw_content_search_with` (`sw_abi_version` 11),
  `SearchOptions.MinModified/MaxModified/MinSize/MaxSize`; tarih ve boyut, uçlar dahil. Eski `sw_content_search` aynı.
  32 C ABI (Windows ve Linux) ve 14 C# testi geçti. DLL ([ölçüm](benchmarks/number-filter-20261228/dll.jsonl); 50 bin makale, 41 sorgu,
  sıcak, tek okuyucu, kelime başı, 50 sonuç, p50 / p95 ms), alaka sırası: filtresiz 0,088 / 0,185; tarih belgelerin 1/10'u 1,01 / 1,37,
  1/1.000'i 0,16 / 0,47; boyut 1/10 2,05 / 2,30, 1/1.000 0,07 / 0,39. Yeniden eskiye 0,08–0,35. `size` sıra önbelleğine
  alınmadı (belge başına 12 bayt ister); C# aramaya C ABI'nin üstüne en çok 0,01 ms ekliyor ([ölçüm](benchmarks/dotnet-20261229/)).
- **Kurtarma hatası düzeltildi (0.4.0'da da var, 28 Aralık).** `recover`, log'daki
  bir commit'in ilk baytı bozuksa o commit'i sessizce atlıyordu; şimdi
  bildiriyor. Testi: `commits_in_the_log_are_recovered`.
- **Eksik ölçümler gerçek modda (hafif WAL) yeniden koşuldu** (28 Aralık; [hız](benchmarks/suite/20261228-1543-c6732bb8-worktree-vm1/),
  [bellek ve yük](benchmarks/suite/20261228-1543-c6732bb8-worktree-vm2/); Linux, 4 çekirdek, yapay belge, ısınmış). 0.4.0 → yeni: 1 belgelik
  commit 1,63 → 1,60 ms (Tantivy 33,5, SQLite 2,0), 1.000 belge 65,8 → 64,0 (Tantivy 133,8), 100 bin belge diskte 110 → 84 MB
  (Tantivy 106). 1 milyon belge 799 MB (Tantivy 1.035, SQLite 1.979). Sayı filtresi 100 eşleşme 0,41 → 0,57 ms, 1.000 eşleşme
  0,52 → 0,73. Karışık yükte özel bellek (glibc) en çok 73 MB, ayırıcı tek arenayla 21. 1 milyonluk ekle/sil yükünün sonunda
  özel bellek 300 MB, süreç tepesi 522; doğruluk denetimi hatasız. 0.4.0'ın bellek ve ekle/sil ölçümü bu modda yapılmadı.
- **Belge dosyalarının uzantısı `.fdb` → `.swdb`** (29 Aralık, 0.4.1, kullanıcı kararı). Yeni run ve günlük dosyaları `.swdb`;
  eski `.fdb` dosyaları okunur ve birleştirme ya da boşaltma yenileriyle değiştirir, ad değiştirme yapılmaz. Hangi dosyanın eski
  adlı olduğu manifestte yazılı (manifest sürümü 5; 0.4.0 ve öncesi `FormatTooNew` ile reddeder), diskte tahmin edilmez.
  Belge başına manifest sürümü 4 işareti gereksiz kaldı, çıkarıldı. Test: `src/engine/old_names_tests.rs`. `.idx` ve `.ready` aynı.
- **Kapanışta kalan eski dosya düzeltildi** (29 Aralık). Birleştirme kurulurken henüz kapanmamış girdi dosyaları sonraki bakım
  çağrısına kalıyordu; çağrı gelmeden kapatılan veritabanında diskte kalıyordu (Windows'ta standart pakette çıktı; belge kaybı yok).
  Kapanış artık onları siliyor. Test: `inputs_open_at_the_install_are_gone_once_the_database_is_closed`.
- **Eski yazma modu (doğrudan commit) koddan çıkarıldı** (29 Aralık, 0.4.1, kullanıcı kararı): `Options::streamed_wal_layer`,
  `SW_OPEN_DIRECT_COMMITS`, C# `DirectCommits`. Küçük commit her zaman hafif günlüğe yazar; 128 satırı ya da 8 MiB'ı aşan commit
  dosyayı doğrudan yazar, o kod kalır. Birim testleri gerçek moda taşındı; büyük commit yolunu küçük veriyle deneyen testler
  bunu açıkça ister (`streamed::RunCommits`). Eski sonuçlardaki `default` klasörü ve `new`/`old` satırları eski moddur.

Standart paket son kodda iki commit modunda geçti: Linux 539 ve Windows 547 test, 30
zorla kapatma, 0 kayıp. 2 ve 8 saatlik yükler iki modda ilk kez koşuldu, hepsi PASS
([sürüm notları](RELEASE-0.4.0.md)). C ABI: v9 (`SW_OPEN_NO_LARGE_MERGES`), testleri geçti;
DLL aramaları beta 3 ile aynı, 500'lük commit 110–112 → 103–104 ms.
Üç motor: [rapor](THREE-ENGINE-50K-20261227.md); 50 bin ve 1 milyon belgede alaka
sırası: [ölçüm](benchmarks/final-20261228/results.txt).

- [x] **Kapatıldı, düzeltilmedi (28 Aralık, kullanıcı kararı: eski mod bırakılıyor).** Eski modda (doğrudan commit) büyüyen veritabanında uzun commit. 2 saatlik yükte, Linux, 200 → 510 bin belge: 718 dilimin 8'inde 300 ms üstü, en uzunu **1.572 ms**; çoğu son 3 dakikada, disk %34 meşgul. Hafif modda (varsayılan) aynı yükte en uzun 110 ms; boyutu sabit 8 saatte eski modda 112, hafif modda 277 ms. Nedeni bilinmiyor.
- [ ] **Windows, 1 milyon belge yükleme: nadir 0,70 s'lik commit** (3 koşunun birinde; beta 3 0,43–0,48). `run.source` içinde bekledi, disk boştu; nedeni bilinmiyor. Kullanıcının görüşü: Azure kaynaklı; DovetailDB'de aynı tür Azure diskinin yük altında yavaşladığı ölçüldü. Burada disk o anda boştu, yani kanıtlanmadı; Azure dışı bir Windows makinesinde denenmedi ([ölçüm](benchmarks/speed-20261227/README.md#uzun-commitin-nedeni-ve-düzeltmesi)). İşlemciyi dolduran 8 okuyucunun yanında en uzun commit 1,5–1,7 s.
- [ ] **Yazarken bellek arttı** (büyük kısmı otomatik büyük birleştirmeden). 1 milyon belge yükleme: Windows'ta özel bellek tepesi 48–50 → 103–147 MB; Linux'ta tepe RSS (eşlenmiş dosyalar dahil) beta 2'de 101, şimdi 210, bakımda 352 MB, bakım sonrası özel bellek 56 → 119 MB. 2 saatlik büyüyen yükte özel bellek 180–190 MB, 60. dakikadan sonra sabit.
- [x] **Aralık filtresi:** +0,3–0,4 ms bu sürümde 500 bin belgede de görüldü (0,48 → 0,88 ms); nedeni bilinmiyor (beta 2 maddesi aşağıda).
- [ ] **Bitmemiş kıyaslar:** soğuk önbellek, 5 ve 10 milyon belge, 1 milyon *uzun* gerçek belge (corpus 50 bin; 1 milyonluk ölçüm aynı metinlerin 300 baytlık parçaları), dörtten az çekirdek.

## 0.4.0-beta.3 sonucu (26 Aralık)

Standart paket son kodda, iki commit modunda geçti: Linux 527 ve Windows 534 test,
30 zorla kapatma, 0 kayıp ([sürüm notları](RELEASE-0.4.0-beta.3.md)). 2 ve 8 saatlik
yük koşulmadı. Beta 2 ile aynı koşuda, 100 bin yapay belge, sıcak, 72 aramanın 7'si
%10'dan çok yavaşladı (en çok 0,015 ms), 24'ü hızlandı.

C ABI: yeni `sw_content_merge_all` (`sw_abi_version` 8), testleri geçti. DLL ile
50 bin gerçek belge, sıcak, en yeni önce, ortanca, beta 2 → 3: kelime 0,11–0,12 → 0,11,
önek 0,15–0,16 → 0,14, alt dize 0,23–0,25 → 0,25 ms; 500'lük commit 97–99 → 97–106 ms.

- [x] **Kapatıldı (eski mod kaldırıldı).** **Windows'ta en uzun commit bu koşuda 873 ms** (doğrudan mod; hafif modda 519). Beta 3'ün önceki dört koşusunda 357–489, beta 2'nin iki koşusunda 431–435 ms. Doğrudan modda 176 dilimin 66'sında 150 ms üstü commit var. Nedeni bilinmiyor.
- [ ] **Linux, glibc: sabit yük altında bellek birkaç MB arttı.** Dört eski, dört yeni koşu, 10 dakika, varsayılan mod: özel bellek 68–74 → 73–76 MB; motorun kullandığı aynı (6 MB), artan ayırıcının elinde tuttuğu boş yer. Artış bakımı kısaltan değişiklikle geldi (`30272079`). `MALLOC_ARENA_MAX=2` ile 23 MB, işlem sayısı %2 az ([ölçüm](benchmarks/allocator-20261226/results.txt)). Motorda düzeltilmedi.
- [x] **1 milyon belgede yalnız arama yapan programın belleği** (26 Aralık; [döküm](benchmarks/ram-1m-20261226/results.txt)). Özel bellek 14 MB, Tantivy 1 MB. En büyük kalemler: terim sayfa dizini 3,9; belge uzunlukları 2; süzgeçler 1,1; sıkıştırma sözlükleri 1,1; ayırıcıda boş 3,5 MB. Deneme: 17 parça tek parçaya inince 6 MB; 50 bin gerçek belgede 600 alaka araması belgelerle %13, yalnız anahtarla %23–27 hızlı ([ham veri](benchmarks/one-run-20261226/)). Denemenin bedeli 44 s ve 3,7 GB yazmaydı.
  - Yapıldı (26 Aralık, kullanıcı kararı): `merge_all` / `start_merge_all`, C ABI'de `sw_content_merge_all` (`sw_abi_version` 8). Kendiliğinden başlamaz. 1 milyon yapay belge, Linux ([ölçüm](benchmarks/merge-all-20261226/results.txt)): 17 → 1 parça, 18–20 s, 1,35 GB yazma, özel bellek 14 → 5,8 MB (Tantivy 1 MB; fark sürüyor). Yanındaki yazarda commit ortancası 13 → 20 ms, en uzunu 147–325 ms; Windows'ta 46–52 → 62–69 ms, en uzunu 351–546 ms.
  - Kalan: büyük parçada eskiyen belgelerin yeri ancak sonraki çağrıda boşalıyor. Birleştirme sürerken kapatmak 0,2–1,6 s sürebiliyor (veri kaybı yok).
  - Çağrının kendisiyle 50 bin gerçek belge, 600 alaka araması, ortanca, 2 → 1 parça: belgelerle 0,128 → 0,112 ms (Tantivy tam kelime 0,213); tam kelime yalnız anahtar 0,031 → 0,023 (0,026). Sonuçlar aynı.
- [x] **Windows: bakım çağrısı "dosya kullanımda" hatası verebiliyordu** (26 Aralık'ta standart pakette çıktı, düzeltildi; aynı kod beta 2'de de var, orada denenmedi). Bir okuyucu birleşmiş parçanın dosyalarını kapatırken bakım onları silmeye kalkınca hata programa dönüyordu; veri etkilenmiyor. Kullanımdaki dosya artık atlanıyor ve yeniden deneniyor. Test: `maintenance_goes_on_past_a_file_still_being_closed`.

## 0.4.0-beta.2 sonucu (25 Aralık)

Standart paket iki commit modunda geçti: Linux 505 ve Windows 513 test, 50 zorla
kapatma, 0 kayıp ([sürüm notları](RELEASE-0.4.0-beta.2.md)). 2 ve 8 saatlik yük
koşulmadı. C ABI: yüzey aynı, DLL'de altı arama türü de beta 1'den hızlı.
Üç motor 50 bin belge ölçümü: [rapor](THREE-ENGINE-50K-20261225.md).

Yeni açık kalanlar:

- [x] **Aralık filtresi bazı veritabanlarında +0,3 ms.** **28 Aralık: nedeni bulundu, düzeltildi (yukarıda).** Sonucu az ya da hiç olmayan filtre 100 bin belgede 0,01 → 0,30 ms (aynı koşudaki beta 1 veritabanı 0,008); 500 bin ve 1 milyonda yok, başka 1 milyonluk veritabanlarında var (0,42–0,48). 0.3.6'nın bir koşusunda da görülmüş (0,33), yani beta 2'nin gerilemesi değil; dosya düzenine bağlı görünüyor. Nedeni bulunmadı.
- [ ] **Bellek 0.3.6'ya göre arttı** (Windows, private commit): yükleme tepesi 23–25 → 27–30 MiB, büyük belge sonrası bakım 5,6 → 9,6 MiB. İkincisi beta 3'ün bakım RAM'i işinde.
  - 26 Aralık, beta 3 kodu ([ölçüm](benchmarks/large-maintain-20261226/results.txt); Linux, motorun ayırdığı bellek, süreç toplamı değil): bakım tepesi 0.3.6'da 4,0, beta 2'de 7,2–7,4, şimdi 4,9–5,3 MiB. Yükleme tepesine bakılmadı; Windows ölçülmedi.
- [ ] **Çok okuyuculu yükte en yavaş aramalar:** 64 okuyucu, 4 çekirdek: ortanca 2,5 → 0,15 ms, saniyede arama 13.900 → 20.200, p99 23 → 46 ms. Beta 1 başka (daha hızlı) bir makinedeydi; neden incelenmedi, aramaların artık sistem çağrısı yapmadan sırasını uzun tutması olabilir.

## 0.3.6 sonucu (23 Aralık)

Standart paket son kodda geçti: Linux ve Windows, 30 zorla kapatma, 0 kayıp
([sürüm notları](RELEASE-0.3.6.md)). 2 ve 8 saatlik yük koşulmadı. Aynı makinede
0.3.5 ile ikişer koşu, 1 milyon belge, sıcak ([ham veri](benchmarks/suite/ab-1m-20261223/)):
yükleme 97–100 → 96–97 s, tepe RSS 101 → 78 MB, sorguların ortanca oranı 0,99.

Yeni açık kalanlar (ilk üçü 0.4.0'da; 23 Aralık, kullanıcı kararı):

- [ ] **En yeni önce, 100–1.000 sonuçlu kelime yavaşladı** (tarihler dosyadan okunuyor): 1 milyonda 0,37 → 0,47 ve 0,44 → 1,49 ms (Tantivy 4,7). Çok yaygın kelimede hızlandı: 20 → 2,8 ms.
  - 23 Aralık, `0.4.0` dalı, commit edilmedi ([ölçüm](benchmarks/date-order-20261223/walk-cost-1m.txt); 1 milyon yapay belge, sıcak, ortanca). 1.000 sonuç 1,30 → 1,18 ms: az. 100 sonuç aynı (0,45). Ayrı bir 1 milyonluk veritabanında ~10 bin sonuçlu kelime 2,6 → 1,2 ms. Kalan sürenin nedeni bulunmadı.
  - 24 Aralık: nedeni kısmen bulundu; tarih sırasında kelimeyi içermeyen kayıtlar tek tek işlev çağrısıyla geçiliyordu. Şimdi tek döngüde: 1.000 sonuç 1,75 → 0,97 ms (27 koşulu başka bir 1 milyonluk veritabanı; 0.3.5 bu veritabanında ölçülmedi), 100 sonuç aynı 0,63 ([ölçüm](benchmarks/search-speed-20261224/summary.txt)).
  - Yol üstünde: kelime listesi artık sekizer sekizer çözülüyor. Belgelerin yarısındaki kelimede tarih sırası 2,25 → 1,89, kelime başı 1,53 → 1,31, ilk sonuç 0,84 → 0,77 ms. Eski döngü hiç değişmeden, yalnız derlemede yeri kayınca iki kat yavaşlıyordu (0,87 → 1,66); yenisi ölçülen iki derlemede de hızlı.
  - C ABI: aynı motor yolu, yüzey değişmedi. DLL ölçümü, C ABI testleri ve standart paket bu değişikliklerle koşulmadı.
- [ ] **DLL, kelime başı "ve", anahtar sırası: 0,8–2,3 ms, veritabanından veritabanına değişiyor.** 0.3.6'da gerileme sanılmıştı, değil: 0.3.5'in on koşusunda 0,79–2,30, 0.3.6'nın iki koşusunda 1,97 ve 2,03 (50 bin belge). Tam kelimede iki sürüm de 0,14 ms.
  - 24 Aralık: sürenin bir kısmı, "ve" ile başlayan bütün kelimelerin kayıt numaralarını sıralamaktı; artık bit kümesiyle. Linux, Rust API, 50 bin gerçek belge: 1,86 → 1,30 ms ([ölçüm](benchmarks/search-speed-20261224/summary.txt)). DLL, Azure Windows, iki veritabanı: birinde 0,84 → 0,83, ötekinde 1,91 → 1,30 ([tablo](benchmarks/search-speed-20261224/dll/table.txt)). Yavaş olan hızlandı; veritabanından veritabanına neden değiştiği bulunmadı.
- [ ] **1 milyon belgede iki kelimelik arama, varsayılan (anahtar) sıra: 15–92 ms.** İlk 50, kelime başı, Linux, sıcak, ortanca: "ve bir" 78–84, "ol ka" 78–83, "ve k1at" 49–53, "istanbul fatura" 25–26, "fatura rapor" 15; tek kelime "ve" 1,1–1,3. Eski bir durum: deneme kodu girmeden önceki motorda da 87 ms. Profilde "ve bir" süresinin yarısından çoğu sayı sıralama; en olası yer, ikinci kelimenin bütün listelerini toplayıp sıralayan `WordIndex::slots_within` (düzeltmeyle doğrulanmadı).
  - 24 Aralık: yer doğrulandı, kod 0.4.0 dalında: sıralama yerine bit kümesi. "ve bir" 85 → 20, "ol ka" 82 → 20, "ve k1at" 51 → 9,4, "istanbul fatura" 25 → 8,6, "fatura rapor" 15 → 7,2 ms; 50 bin gerçek belgede "ve bir" 7,5 → 3,0 ([ölçüm](benchmarks/search-speed-20261224/summary.txt)). Hâlâ alaka sırasından yavaş ("ve bir" 6,4). Tam testler geçti: Linux 486, Windows 497. DLL ile 1 milyon belge ölçülmedi; standart paket bu kodla koşmadı.
  -  [Ham veri](benchmarks/bm25-engine-20261223/1m/exact-bounds) (`today_first50_ms`).
- [x] **Kapatıldı (eski mod kaldırıldı).** **Windows'ta 150 ms üstü commit:** 30 dakikada 179 dilimin 66'sı (0.3.5'te 95), en uzunu 337 ms (610). Hızlı disk gidermedi.
  - 24 Aralık, 0.4.0 kodu: 179 dilimin 88'i, en uzunu **2.777 ms**; sürenin 2.715 ms'si `merge.install` içinde, manifest yazımı 12 ms. İki 30 dakikalık tekrarda çıkmadı (en uzun 411 ms); nedeni kesin değil. Dosya silme arka plana alındı (150 ms üstü commit 29 / 27 → 26 / 18). Hafif WAL varsayılan olunca aynı yazma hızında p99 79 → 34 ms ([özet](benchmarks/light-default-20261224/summary.txt)).
- [ ] **Soğuk önbellekte ilk aramalar yavaş** (24 Aralık; 0.4.0'da, kullanıcı kararı). 1 milyon belge, alaka sırası: 99–248 ms, Tantivy 25–44; "k t" 1,6 s. Koşular sırayla, küçük okumalarla okunuyor ([ölçüm](ROADMAP-0.4.0-BM25.md)). Kod yazıldı: açılış 70 → 18 ms, açılış + ilk alaka araması yaklaşık yarıya indi; Tantivy hâlâ önde. Açık: diğer sıralar, "k t" gibi kısa parçalar, Windows, standart paket.
- [ ] **Az ya da hiç sonuç vermeyen aramalar** 1 milyonda ~0,005–0,01 ms uzun.

## Sıradaki sürümler (19 Aralık; yol haritası 21 Aralık kullanıcı kararı)

Bütün açık işlerin sırası ve bitiş ölçütleri: [yol haritası](ROADMAP.md) (22 Aralık).

- **0.3.4: elektrik kesintisi, veri bütünlüğü, bozulma** ([plan](DURABILITY-PLAN-0.3.4.md)). Kesinti benzetimi yapıldı, dört açılmama durumu düzeltildi, onaylı belge kaybı bulunmadı ([rapor](POWER-LOSS-20261219.md)). Disk dolması ve okuma/yazma hatası sınandı, beş sorun düzeltildi ([rapor](DISK-FAULTS-20261219.md)). Açıkken tam denetim yapıldı, C ABI 5 ([rapor](INTEGRITY-CHECK-20261221.md)). Açıkken yedek ve kurtarma yapıldı; bozuk belge artık oturumu kapatmıyor ([rapor](BACKUP-RECOVERY-20261221.md)). Açık: bozuk belgeye denk gelen aramanın hata dönmesi, gerçek kesinti, gerçek dolu disk, Linux'ta koşu. Commit ve açılış hızı 0.3.3 ile kıyaslandı, gerileme yok ([rapor](VERSUS-0.3.3-20261221.md)). 22 Aralık: son motor koduyla güvenlik bölümü Linux'ta geçti (434 test, 208 süreç öldürme, 270 dolu disk, 20 zorla kapatma; onaylı belge kaybı yok), Windows paketi de geçti (444 test, 80 öldürme, 10 zorla kapatma). 22 Aralık'ta GitHub'da ön sürüm olarak yayınlandı ([not](RELEASE-0.3.4.md)); ana sürüm 0.3.3.
- **0.3.5: yalnız yazma hızı.** Küçük commit, sonra birleştirmenin yazdığı veri ve en yavaş commit'ler (aşağıda). BM25 her commit'e veri ekleyeceği için ondan önce. Beklenen kazanç çıkmazsa olduğu yerde bırakılıp 0.4.0'a geçilir; bu sürüme başka iş girmez.
- **0.4.0: alaka sıralaması, BM25** ([yol haritası](ROADMAP-0.4.0-BM25.md)). Sürüyor. İki kelimelik aramada deneme kodu 1 milyon yapay belgede başlık + metinde Tantivy'yi geçti; başlıksızda Tantivy'nin yalnız metin araması 4–10 kat önde. Dosya biçimi onaylandı; kod yazıldı, standart paket iki modda geçti (24 Aralık, `long` hariç). 0.3.6'ya göre 100 bin belgede disk +%4, 1.000 belgelik commit'te yazılan veri +%11 ve p95 +%13. Açık: ilk 50 sonuçta ve kısa parçalı sorgularda hız.
- **0.4.0: hafif WAL katmanı varsayılan olsun** (kullanıcı kararı; 22 Aralık'ta 0.4.1'e ayrılmıştı, 24 Aralık'ta geri alındı). **Kod yazıldı** ([ölçüm](benchmarks/light-default-20261224/summary.txt)): aynı yazma hızında tipik arama +0,1–0,3 ms, p99 %9–18 kısa, CPU %16–38 az; 31 MB belgede tepe 121 → 76 MB. C ABI: varsayılan hafif, `SW_OPEN_DIRECT_COMMITS` kapatır. Standart paket iki modda geçti (24 Aralık). Açık: soğuk önbellek ve 1 milyon belge.
- **0.3.6'ya alındı: aralık filtresi** (22 Aralık, kullanıcı kararı). Kod yazıldı ve ölçüldü; aşağıdaki maddeye bakın.
- [x] **0.4.0-beta.2: büyük commit CPU'su ve yükleme hızı: yayınlandı** (25 Aralık). Gram listeleri birleştirmede çift çift sıralanıyordu, yükleme CPU'sunun en büyük kalemiydi (%32); artık listeler bellekte gram gram toplanıyor, büyük sözlükte sıralı parçalar hâlinde taşıyor. Dosya biçimi aynı. Gerçek 50 bin belge, Linux VM, 3 tekrar: 500'lük commit'te CPU 26,7 → 21,8 sn, en uzun commit 217–293 → 97–123 ms, yükleme sonrası bakım 3,5–4,2 → 1,3–2,2 sn, duvar süresi 7,8 → 7,3; 10 binlik commit'te CPU 11,9 → 10,7 sn, duvar süresi aynı (4,6–4,9). Tantivy tek koşu: 13,2 ve 7,5 sn. 1 milyon yapay belge, 1000'lik commit, tek koşu: yükleme 103 → 93 sn.
  - İkinci adım (25 Aralık): büyük commit'te kelimeler iki iş parçacığında toplanıyor, belgeler ayrı bir iş parçacığında sıkıştırılıyor. Ortanca 10 binlik commit 0,92 → 0,74 sn, 50 bin belgenin yüklemesi 4,6 → 3,7 sn (Tantivy tek koşu 7,5); bedeli %15 daha çok toplam CPU (10,7 → 12,4 sn). 500'lük commit değişmedi. En az 4 çekirdekli makinede ölçüldü; daha az çekirdekte ölçülmedi. Açık: Windows, C ABI DLL.
- [x] **0.4.0-beta.2: alaka aramasında Tantivy farkı: yayınlandı, kalanlar aşağıdaki maddede** (25 Aralık; [ham veri](benchmarks/beta2-20261225/), [600 karışık arama](benchmarks/beta2-20261225/mixed-600/)).
  - Kıyas: gerçek 50 bin Vikipedi belgesi, metinden rastgele 600 farklı arama, sırayla dönüyor, ilk 10, sıcak, Linux VM. Tantivy yalnız tam kelime arıyor. Medyan ve öne geçilen arama: tam kelime, belgelerle 0,16 → 0,11 ms (Tantivy 0,21), 583/600; varsayılan (kelime başı), belgelerle 0,24 → 0,15 (0,21), 370/600; tam kelime, yalnız anahtar 0,09 → 0,04 (0,03), 180/600.
  - Yapılan: türetilmiş dosyalar Linux'ta da eşleniyor (kullanıcı kararı, [ARCHITECTURE](ARCHITECTURE.md)); üç ve daha çok kelimede kademeler yerine en seyrek terimden daraltma; sözlük aramasında kilit ve kopya yok; kayıt sayfasının yeri hatırlanıyor. Süreç RSS'i 10 → 34 MB (eşlenen dosya sayfaları), özel bellek 4,3 → 2,3 MB.
  - Geride: yalnız anahtar getirme; varsayılan modda üç kelime ve başlık aramaları. Üç kelimeli kelime içi aramada tek tek yavaşlama var ("dis baglantilar ngc" 0,8 → 1,7 ms; 100 aramanın ortalaması 1,33 → 1,17).
  - Önceki adım: Neden: Linux'ta 128 belgelik her grup ayrı `pread` idi ("bir futbolcu" ~300 okuma, sürenin yarısı) ve belge uzunlukları her aramada yeniden okunuyordu. Artık tek tek okumalar listenin tamamı kadar tutunca liste bir kez okunuyor; uzunluklar bellekte kalıyor (belge başına 2 bayt, sözlük başına en çok 2 MiB). Gerçek 50 bin belge, ilk 10, belgelerle, sıcak, tam kelime: `bir futbolcu` 0,43 → 0,20 ms (Tantivy 0,33), `istanbul` 0,20 → 0,12 (0,10), `futbolcu` 0,15 → 0,09 (0,05). Tantivy açtığı belge bloklarını bellekte tutuyor: aynı arama tekrarlanmazsa belge getirmede geride. Açık: Windows ölçümü, C ABI DLL ölçümü, standart paket. Yeni kelime listelerinin (SWWRD007) bedeli: belgelerin yarısındaki kelimede tek sonuç 1,16 → 1,31 ms.
- [x] **0.4.0: kısa parçalı kelime içi alaka araması: beta 3'te yapıldı, aşağıda (a)** (24 Aralık, kullanıcı kararı; beta 2'nin disk işlerinden sonra). `Sort::Relevance` + `Match::Substring`, gerçek 50 bin Vikipedi belgesi, ilk 10 belge, belgeler dahil, sıcak: `ve` 28, `ve bir` 29, `ka mi` 64, `ol ka` 70 ms; uzun kelimelerde 0,3–5 ms. Kelime başı modunda `ka mi` 4,5, `ol ka` 11,7 ms. Tam kelimede 0,2–0,5 ms (Tantivy 0,03–1,4). Sebebi incelenmedi, hedef süre konmadı; sıralamasız kelime içi arama ve 1 milyon belge bu testte ölçülmedi.
- [ ] **Kalan arama yavaşlıkları** (0.4.0 (a) ve (b) ile çıktı; kalan: tek tam kelimede yalnız anahtar, varsayılan modda başlıktan gelen aramalar, geniş kısa parçalı çok kelimeli aramalar) (26 Aralık, kullanıcı kararı: "hız konusunu çözmeden final sürümünü çıkarmak istemiyorum"). Yalnız anahtar getiren alaka aramaları (varsayılan mod 0,062 / birleştirilmiş 0,047 ms, Tantivy 0,026) ve iki harfli parçalı çok kelimeli kelime içi aramalar (20–70 ms). Sınır: dosya biçimi beta 2'den beri değişmeyecek.
  - **(a) İki harfli parçalar: kod yazıldı, standart paket geçti** (26 Aralık; [ham veri](benchmarks/short-terms-20261226/)). İki harf artık hazır üç harfli listelerden bulunuyor; geniş parçalarda önce yalnız yüksek puan alabilecek belgeler aranıyor. Dosya biçimi aynı, 330 aramanın ilk 10 sonucu eskiyle aynı. Linux, 50 bin gerçek belge, sıcak: `ve bir` 19,8 → 1,8 ms, `ka mi` 45 → 5,3, `ol ka` 65 → 7,9, `an ve su` 98 → 7,6; 130 rastgele parça aramasının ortalaması 36 → 10 ms, en yavaşı 120 → 55 ms. Kalan: üç geniş parça (10–55 ms); dört ve daha çok geniş parça eski yolda.
  - **(b) Yalnız anahtar: önceki kıyas eşit iş değildi** (26 Aralık; aynı ham veri). Tantivy'nin 0,026 ms'si yalnız tam kelimeyi arıyor ve yalnız iç belge numarası veriyor; varsayılan mod kelime başlarını da arıyor. Aynı iş, ortalama ms, Siftwake / Tantivy: tam kelimede tek kelime 0,013–0,023 / 0,005–0,009 (geride), iki kelime 0,057 / 0,087, üç 0,060 / 0,081, başlıktan 0,028 / 0,033; kelime başında 0,017–0,19 / 0,21–1,01. Kod değişmedi. Kelime başı sorgusunu Tantivy'de biz kurduk, daha hızlısı olabilir.
  - **Final'den önce hızlara yeniden bakılacak** (27 Aralık, kullanıcı kararı). Ölçülmemiş olanlar: 1 milyon belgede alaka araması, Windows'ta alaka aramasında Tantivy kıyası; 41 sorgu üç motorla yinelenecek. Hâlâ geride: tek tam kelimede yalnız anahtar, varsayılan modda başlıktan gelen aramalar; yavaş: üç geniş parça (10–55 ms).
    - 27 Aralık ölçümü ([sonuç](benchmarks/speed-20261227/README.md)): 600 arama, belgelerle, tam kelime, ortanca ms, Siftwake / Tantivy. 1 milyon kısa gerçek belge, Linux: birleştirilmemiş 0,158 / 0,269, birleştirilmiş 0,054 / 0,160. Windows: 50 bin belge 0,083 / 0,162; 1 milyonda birleştirilmiş 0,050 / 0,110, birleştirilmemiş Siftwake 0,184 (birleştirilmemiş Tantivy orada ölçülmedi).
    - Geride: tek tam kelimede yalnız anahtar, ikisi de birleştirilmişken 0,019 / 0,007 ms. Parça sayısı 1 milyonda en büyük bedel (13 parça, arama başına sözlüğe 13 kez bakılıyor).
    - Otomatik büyük birleştirme (27 Aralık, kullanıcı kararı): sekiz dolu dosya birikince bakım kendisi birleştiriyor (`Options::large_merges`, C ABI v9 `SW_OPEN_NO_LARGE_MERGES`). 1 milyon kısa belgede 14–15 → 7–8 dosya, belgelerle tam kelime ortancası 0,167 → 0,106 ms; yükleme %3 uzun, %8 fazla yazma, bellek tepesi 51–54 → 72–76 MB. Standart paket Linux ve Windows'ta PASS (`20261227-0130`, `20261227-0058`, `20261227-0131-…-windows`; zorla kapatma 20/20 ve 10/10); Windows'ta 1 milyon belgelik yüklemede en uzun commit 393–481 → 744–984 ms olmuştu; aynı gün kısaltıldı (yukarıda) ([ölçüm](benchmarks/speed-20261227/README.md)).
    - Kod: gizli belge yoksa maske kurulmuyor; 1 milyonda arama ortalaması %5–8 kısa, sonuçlar aynı. Standart paket ve DLL ölçümü 0.4.0 koduyla yapıldı.
  - C ABI kelime içi aramada üç harften kısa parçayı reddediyor (`SW_TERM_TOO_SHORT`); iki harflideki hızlanma DLL'den görünmez, geniş üç harflilerdeki görünür.
- [x] **0.4.0-beta.3: alaka aramasının ikinci hız turu: yayınlandı, kalanlar yukarıdaki maddede** (26 Aralık; [ham veri](benchmarks/relevance-20261226/)). Dosya biçimi aynı.
  - Kıyas: aynı 600 arama, gerçek 50 bin Vikipedi belgesi, ilk 10, sıcak, Linux VM, 3 tur, medyan, beta 2 → şimdi. Tantivy yalnız tam kelime arıyor. Bütün aramalarda ilk 10 sonuç beta 2 ile aynı.
    - Kelime içi, belgelerle 0,63 → 0,33 ms; üç kelime 1,79 → 0,75; yalnız anahtar 0,52 → 0,26.
    - Kelime başı (varsayılan), belgelerle 0,146 → 0,138 (Tantivy 0,215), 399/600 aramada önde; üç kelime 0,286 → 0,270 (Tantivy 0,259).
    - Tam kelime, belgelerle 0,104 → 0,097 (Tantivy 0,215), 593/600 aramada önde; yalnız anahtar 0,038 → 0,034 (Tantivy 0,028), 248/600.
    - Kısa parçalı kelime içi: `ve` 26 → 0,10 ms, `ve bir` 27 → 20, `ka mi` 56 → 45, `ol ka` 107 → 68.
  - Yapılan: kelime içi parçalar ancak tam kelimeler sayfayı dolduramazsa aranıyor; dağınık kelimelerde aradaki baytlar okunmuyor; ikinci aşama ilk aşamada bakılan belgeleri eliyor; kayıt sayfası önbelleği yer açarken bütün listeyi her seferinde taramıyor.
  - Son tur (26 Aralık, kullanıcı isteği; [ham veri](benchmarks/relevance-20261226/second/results.txt)): kayıt sayfaları eşlenen dosyadan doğrudan okunuyor, kelime parçaları yalnız sayfaya girebilecek belgelerde aranıyor, az belgede koşu boyunda yer ayrılmıyor. Aynı makinede, sonuçlar aynı: varsayılan mod belgelerle 0,139 → 0,130 ms, 391 → 419/600 aramada önde; tam kelime yalnız anahtar 0,034 → 0,031 (Tantivy 0,027), 215 → 267/600.
  - Açık: varsayılan modda başlıktan gelen aramalar (0,113; Tantivy 0,103), bir de tek kelimede yalnız anahtar getirme (nadir kelime 0,013; 0,006) hâlâ Tantivy'nin gerisinde. İki harfli parçalar içeren çok kelimeli aramalar 20–70 ms: iki harf için hazır liste yok, bütün sözlük taranıyor; liste eklemek dosya biçimini değiştirir. Standart paket Linux ve Windows'ta geçti, DLL ölçüldü (yukarıda); alaka aramasının 1 milyon belgede hızı ölçülmedi.
- **0.4.0'ın sonraki betaları** (24 Aralık, kullanıcı kararı; bölüşüm yol haritasında): disk boyutu, büyük commit'te CPU, büyük belge sonrası bakım, sınırsız toplu yükleme. Yeni bulunan işler listeye yazılır; veri kaybı veya yanlış sonuç değilse sırayı değiştirmez. **Disk dökümü çıktı** ([rapor](DISK-BREAKDOWN-20261224.md)): 1 milyonda 1.412 → ~1.043 MB hesaplandı (Tantivy 1.035), hepsi türetilmiş dosyada; hız etkisi ölçülmedi.

## 0.3.4'ten sonraki ilk iş: varsayılan modda küçük commit (21 Aralık, kullanıcı kararı)

- [x] **Küçük commit: 0.3.5'te, standart paket geçti** (22 Aralık; [ham veri](benchmarks/commit-pauses-20261222/m2-results.txt)). İzlemeye göre tek belgelik commit ön planda sırayla ~10 kez diski bekliyordu (eski koddan sayım sıra dosyasını yanlış saymıştı; o bellekte kuruluyor). Artık kaynak, dizin, kelime, WAL ve yayın dosyasının beklemeleri aynı anda yapılıyor (`durable::Together`), hepsi yayından önce bitiyor; silinen eski dosyaların ardından yapılan ikinci klasör beklemesi kalktı.
  - Google VM, 10 bin belgelik taban, 4 tur, p50: 1 belge 14,0–15,7 → 8,4–9,8 ms; 10 belge ~16 → ~9,6; 100 belge ~23 → ~16; 1.000 belge ~81 → ~72.
  - Kanıt: bütün kesinti durumları ve dolu disk testleri geçti; ortak bekleme çıkarılınca üç kesinti testi kalıyor. 435 test geçti.
  - SQLite hâlâ önde (1 belge ~2 ms); onu hafif WAL geçiyor (0.4.0).
- [ ] **Uzun commit takılmaları: çoğu 0.3.5'te kapandı, standart paket geçti; kalan 0.3.6'nın ilk işi** (22 Aralık; [ham veri](benchmarks/commit-pauses-20261222/m1-results.txt)). Nedenler: 20 parça birikince commit süren birleştirmeyi bekliyordu; iki arka plan işi ortak bellek payını doldurunca commit'e yer kalmıyordu. Büyük birleştirme sürerken küçük parçaları ikinci bir birleştirme (en çok 4 MiB) topluyor; çalışma payı 20 → 24 MiB, liste payı 2 → 3 MiB.
  - Büyük yüklemenin ardından en uzun commit: 1 belge 982–1.104 → 58–83 ms, 100 belge 923–968 → 77–105 ms.
  - Bedel: 50 bin belge yüklemede tepe RAM ~36 → ~40 MB, yazılan veri 917 → 1.019 MB (+%11). Yükleme hızı aynı.
  - Büyük veritabanında kalan 2 s'lik commit: 20 sınırı artık birleşemeyecek kadar dolu parçaları (64 MiB / 100 bin belge) da sayıyordu, commit boş yere bekliyordu. Kanıt, 1,2 milyon belge, aynı makine: sınır 20 iken 59 commit 220 ms'yi geçti, en uzunu 2.340 ms; 200 iken hiçbiri, 188 ms ([kayıt](benchmarks/commit-pauses-20261222/slow-commits-1.2m.txt)). Artık yalnız birleşebilecek parçalar sayılıyor; yeni test eski sınırla kalıyor.
  - Yüklemede RAM: her commit yeni iş parçacığı açınca glibc belleği daha çok yığına dağıtıyordu; diski bekleyen dört iş parçacığı artık veritabanı açık kaldıkça duruyor. 100 bin belge, 3 tur, bitişte özel bellek: 0.3.4 31–35, önce 36–44, şimdi 30–41 MB. Fark azaldı, tam kapandığı kanıtlanmadı; tepe 38–43 / 44–51 / 42–47 ([ham veri](benchmarks/commit-pauses-20261222/ram-kept-threads.txt)).
- [ ] **Ardından: birleştirmenin yazdığı veri ve en yavaş commit'ler.** 0.3.6'nın başında. Daha seyrek birleştirme; arama hızı ve disk aynı koşuda ölçülür.
- [ ] **Sürekli yükte takılma: aramalar 0.3.5'te düzeldi, standart paket geçti; tek tek uzun commit kaldı (son kodda en uzunu 2,9 s)** (22 Aralık; [ham veri](benchmarks/commit-pauses-20261222/load-recorder/)). 100 bin belge, ekle/güncelle/sil, 3 okuyucu, sentetik metin, sıcak, Linux.
  - Yavaş aramaların hepsi tarihe göre sıralıydı: temizlenen parça tarih sırasını almıyordu. Artık girdisinden alıyor. 25 dakikada p99'u 150 ms'yi aşan dilim 53 → 0.
  - Yavaş commit'lerin hepsi gizli belge hesabındaydı: 4'ten çok parçanın birleşmesinde baştan yapılıyordu. Artık yeniden kullanılıyor. 300 ms'yi aşan dilim 70 → 11.
  - Kalan: 11 dilimde tek tek uzun commit, en uzunu 1,6 s; parça sayısı ~20'ye çıkınca. Neden kanıtlandı (12 kaydın 12'si): sınırda küçük birleştirme başlamıyor, commit büyüğünü bekliyor. 0.3.6'nın ilk işi.
- [ ] **Geçici dosyalar: kod yazıldı; standart paket geçti** (23 Aralık; [özet](benchmarks/temporary-files-20261223/summary.txt), [dosya türüne göre](benchmarks/temporary-files-20261223/written.txt)). İndeks kurulurken yazılıp silinen listeler artık sıkışık yazılıyor (anahtarın yalnız değişen sonu, sayıların farkı), küçükken bellekte kalıyor; gram listeleri ara dosya yerine doğrudan yerine yazılıyor. Kalıcı dosya biçimi değişmedi.
  - Toplam yazılan veri, bakım dahil: 100 bin belge 1.412 → 994 MB (1.000'lik commit), 2.106 → 1.480 MB (100'lük); 300 bin 3.591 → 2.615 MB; 1 milyon 12,3 → 8,2 GB (tek koşu; Tantivy önceki ölçümde 5).
  - Yükleme süresi: 100 bin / 1.000'lik −%8, ötekilerde −%0–4. Tepe RSS: 100 binde +2,5–4 MB (koşular arası oynama 6–11 MB), 300 bin ve 1 milyonda artış yok. Bellek payını dörtte bire indirmek RAM'i düşürmedi.
  - Google VM, sentetik 1.000 baytlık metin. Kalan geçici veri: büyük gram sıralaması, `input` ve `stream`.
- [ ] **Sınırda uzun commit: kod yazıldı, standart paket geçti** (23 Aralık; [ham veri](benchmarks/next-0.3.6-20261222/ab-soak.txt)). Sınırda bekleyen commit artık sığan herhangi komşu küçük parçaları birleştiriyor; eski belge temizliği yalnız yeniden yazacağı parçaları tutuyor. 25 dakika, aynı makine: en uzun commit sabit boyutta 2.595 → 358 ms, büyüyende 1.084 → 328 ms; arama ve RAM aynı.
  - Kalan: 250 ms üstü 13 commit, hepsinde gizli belge maskesi baştan kuruluyor (`snapshot.mask`). **Kod yazıldı, standart paket geçti** (23 Aralık; [özet](benchmarks/load-stalls-20261223/summary.txt)): birleştirme işçisi hangi belgenin nereden geldiğini söylüyor, maske anahtar okunmadan taşınıyor. Linux'ta 10 dakikalık yükte en uzun commit 233 → 80 ms (birer koşu).
- [ ] **Parça düzeni koşudan koşuya değişiyor; aramayı etkiliyor** (23 Aralık; [özet](benchmarks/next-0.3.6-20261222/suite-summary.txt)). 50 bin belgede bakım sonunda iki düzen çıkıyor, biri alt dizede ~%15 yavaş; 0.3.5'te de var. Zamanlamaya bağlı.
- [ ] **Windows'ta uzun commit: saniyelik takılma düzeltildi, standart paket geçti** (23 Aralık; [özet](benchmarks/load-stalls-20261223/summary.txt)). Commit az önce yazdığı kaynağı yeniden açarken ara sıra ~0,8 s bekliyordu. Artık dosyayı boşken açılmış tutamaktan okuyor; değiştirilemez kılan ikinci açılış arkada yapılıyor, o zamana kadar her aramada dosyanın değişmediği denetleniyor. 15 dakikada en uzun commit 911 → 383 ms (birer koşu).
- [ ] **Windows'ta 150–380 ms'lik commit beklemeleri** (23 Aralık, kullanıcı kararı: 0.3.6'da). 15 dakikalık yükte 10 saniyelik 89 dilimin 41'inde 150 ms aşılıyor; Linux'ta hiç. Tek neden yok: kayıtlarda `run.index` (100–136 ms), `stream.words_finish` (100–189), `manifest.publish` (75–144), `merge.install` (52–74) ayrı ayrı öne çıkıyor. İlk adım: bu evrelerde CPU, dosya açma/silme ve disk beklemesini ayırmak. Ölçüt: 150 ms'yi aşan dilim Linux'takine yakın. **Ek:** Defender her kapanan dosyayı tarıyor (commit başına ~8, ortanca 6 ms, en uzun 292 ms). Kapatma arka plana alındı: arama p99 %25 iyi, birleştirme kurulumundaki beklemeler görülmedi, 150 ms üstü commit 20/25 → 7/20; tipik commit aynı. Kalanın nedeni kesin değil; hızlı diskte ölçülmedi. ([özet](benchmarks/load-stalls-20261223/summary.txt))
- [ ] **Arama belleği, veritabanı açıkken: kod yazıldı, standart paket geçti** (23 Aralık; [özet](benchmarks/open-memory-20261223/summary.txt); önceki: [Windows](benchmarks/next-0.3.6-20261222/ram-open-windows.txt), [Linux](benchmarks/next-0.3.6-20261222/ram-open-linux.txt)). Google VM, 1 milyon sentetik belge, özel bellek (toplam proses belleği değil), üçer koşu: açılış 17 → 6,9 MB, tarihe göre sıralamadan sonra 31 → 7,8, koşu boyunca en çok 32 → 9,9; tepe RSS 45 → 23 MB. Önceki ölçümde Tantivy 0,4–1 (mmap sayfaları hariç), SQLite 0,5–35.
  - Neden: terim sayfalarının ilk/son terimi ayrı metinler olarak tutuluyordu (tek tampon oldu); tarih sırası tümüyle belleğe alınıyordu (1 KB'lik, denetim toplamlı parçalarla dosyadan okunuyor). Dosya biçimi değişmedi.
  - Bedeli: ısınmış aramada tarihe göre sıralama 1.000 sonuçta 0,31 → 0,78 ms, 10.000'de 0,58 → 1,29, 500.000'de 15 → 17; soğukta ~%10 hızlandı.
  - Yazma yükünde Linux: birleştirme işçisi bitince boşalan bellek işletim sistemine geri veriliyor (`malloc_trim`, dakikada en çok bir; [özet](benchmarks/load-stalls-20261223/summary.txt)). 5 dakika sonunda özel bellek 74 → 60 MB, hız aynı. Bedeli: host'un kendi yığını büyükse işlem onu kısa süre bekletir (dağınık 1 GB'ta ~60 ms, en çok 172). Arena sayısını 2'ye indirmek 28 MB veriyor ama arama ~%15 yavaşlıyor; host kararı.
  - Açık: Windows'ta yeniden ölçülmedi.
- [ ] **Aramaya denk gelen bozuk belge: kod yazıldı, standart paket geçti** (23 Aralık, kullanıcı kararı: atla ve uyar). Arama gövdesi bozuk belgeyi dışarıda bırakıp sayısını `Page.damaged_skipped` ile bildiriyor; C ABI 6 `SW_WARNING_DOCUMENT_SKIPPED` veriyor. Belge okunmadan yanıtlanan aramalar (sözlük + yalnız anahtar) bozukluğu görmez. `get` ve yedek hâlâ `Damaged` dönüyor; disk okuma hatası ve bozuk indeks verisi aramayı durduruyor. Belge yeniden yazılınca kapanır.
- [ ] **1 milyon belgede açılış: kod yazıldı, standart paket geçti** (22 Aralık; [ham veri](benchmarks/next-0.3.6-20261222/open-saved-masks.txt)). Neden: parçaların anahtar aralıkları çakışınca mühürlü açılış da bütün anahtarları geziyordu (`open_masks::sweep`). Artık gizli belge maskeleri türetilmiş `run-N.masks.idx` dosyasında (SWMSK001; bakımda, `poll_maintenance`/`sw_content_tick` boşa düşünce ve kapanışta yazılır, parça listesi ve CRC ile doğrulanır). Sıcak açılış 655 → 12 ms.
  - Dosya yoksa, eskiyse ya da bozuksa anahtarlar bugünkü gibi okunur; sonradan eklenen parçalar tek tek aranır. Testler: 446 geçti, 0 hata (Linux).
  - Davranış farkı: çakışan parçalarda bozuk kayıt sayfası (`records04`) artık açılışta değil, o sayfa okununca hata veriyor; ayrık parçalarda zaten böyleydi. `Strict` açılış onarıyor. 0.3.6'nın 3. işiyle birlikte ele alınacak.
  - 200 bin güncellemeden sonra 730 → 18 ms; açık okuyucuyla (DLL gibi) 870 → 21 ms. Eksik: hiç arama ya da okuyucu olmadan yalnız `poll_maintenance` ile yazan Rust programında dosya yazılmaz, ilk açılış eski süresindedir.
- [ ] **Durmadan yazan yazar varken arama sayısı %13–28 az** (22 Aralık, 0.3.4'e karşı farklı günlerde, 100 bin belge, sıcak; 8 okuyucuda saniyede 5.146 → 4.116). Yazarsız ölçüm de %8–14 düşük, yani bir kısmı makine. Commit aynı anda hızlandı (8 okuyucuda p50 50 → 41 ms). Aynı gün, aynı makinede A/B ile ayrılacak (0.3.6). **Ek:** aynı makinede, tarih sırası düzeltmesinden sonra fark 1/4/8 okuyucuda %11/%5/~0; yeni sürüm aynı sürede ~1,8 kat commit yapıyor, en uzun commit 166–367 → 45–71 ms. ([özet](benchmarks/load-stalls-20261223/summary.txt))
- [ ] **Çok yaygın kelimede en yeni 10:** 17,6 ms, Tantivy 14,4 ms.

## Rakiplerin önde olduğu yerler (21 Aralık, 0.3.4 adayı)

Google VM (4 vCPU, pd-ssd), 1 KB belge, 10 bin belgelik taban, 4 tekrarın
medyanı; Siftwake varsayılan mod. Arama satırları 22 Aralık: 1 milyon belge,
sıcak, tek iş parçacığı, tek koşu.

- [ ] **Küçük commit, varsayılan mod (SQLite önde).** 1 belge 17,1 ms (SQLite 2,1), 10 belge 18,3 (5,4). PC'de de böyleydi (17,4–18,7 / 1,6–2,0, [rapor](THREE-ENGINE-50K-20261218.md)). Neden: varsayılan commit birkaç dosya yazıp eşitliyor, SQLite tek günlüğe ekliyor. Hafif WAL katmanı 1,8 ve 2,7 ms ile önde ama kapalı geliyor. Karar: varsayılan olsun mu; engeli 32 MiB belgede ~65 MiB tepe RAM.
- [ ] **Diske yazılan toplam veri (Tantivy önde).** Commit başına 1.000 belgede 10,6 MB (Tantivy 3,4; 0.3.3 6,7), 10.000 belgede 80 MB (13). Yeni birleştirme kuralı 0.3.3'e göre artırdı; SSD ömrü ve commit uçları için bakılacak.
- [ ] **En yavaş commit'ler (Tantivy önde).** 1 belgede dört turun ikisinde p99 ~450 ms ve en uzun commit ~1 s (Tantivy p99 ~50; 0.3.3 p99 21–73, en uzun 143 ms). 10 ve 100 belgede p95 ve p99 0.3.3'ten iyi: p95 ~22 ve ~33 ms (0.3.3 ~40 ve ~76). 1.000 belgede tur başına ~50 commit var, p99 güvenilir değil; 10.000 belgede p95 1.154 ms (667). Google VM, 4 tur, `perf-final/commit.jsonl`.
- [ ] **Büyük commit'te CPU (Tantivy önde).** 10.000 belgede 1,75 s (0,82).
- [x] **Disk: beta 2 küçültmesi yeterli** (24 Aralık, kullanıcı kararı; 1 milyonda 1.116 MB, 50k wiki'de 129). Eski durum: 100 bin adet 1 KB belgede 134 MB (106); 1 milyonda 1.359 (1.035; SQLite 1.979); 50k wiki'de 134 (128).
- [ ] **Aralık filtresi, çok farklı değerli alan: kod yazıldı, standart paket geçti** (23 Aralık; [özet](benchmarks/range-filter-20261223/summary.txt)). Aralıktaki değer listeleri kelimeden önce okunmuyor; önce adayın kendi alanına bakılıyor, aday çoksa listeler okunuyor. Google VM, 1 milyon sentetik belge, ısınmış, üçer koşu: kelime + `size >= X` 105–125 → 0,1–1,4 ms (Tantivy önceki ölçümde 5–19). Yarısı eşleşen kelime ve değerlerin yarısında tam sayım 9.576 → 123 ms. Sonuçlar eskiyle ve modelle aynı.
  - Kalan: kelimesiz tam sayım değişmedi (%50 aralıkta 296 ms); seyrek kelime + dar aralıkta (%1–10) kazanç az (6–7 ve ~26–29 ms). Belge başına sayı sütunu ister (biçim değişikliği).
- [ ] **İlk sayfa (SQLite önde).** 1 milyonda, belgelerin yarısında geçen kelime, ilk 10: 0,84 ms (Tantivy 1,0; SQLite 0,008). Olmayan kelime 0,07 (0,001 / 0,006).
- [ ] **1 milyon belge yükleme (Tantivy önde).** 123 s (105; SQLite 193); bakım dahil 132 (139; 205).
- [ ] **Büyük belge sonrası bakım (Tantivy önde).** ~0,8 s (5 ms), PC, 0.3.3.
  - 26 Aralık, beta 3 kodu ([ölçüm](benchmarks/large-maintain-20261226/results.txt); Linux, 4 çekirdek, 50 bin gerçek belge + 2/8/32 MiB, sıcak, ortanca). `maintain_idle`: 0.3.6 814 → beta 2 568 → 306 ms. C ABI'nin kullandığı `poll_maintenance` yolu: 844 → 484 → 407 ms (Rust API ile ölçüldü, DLL ile değil). Yapılacak iş yokken 247 → 41 ms.
  - Yapılan: üç harfli parça listeleri önceki kelimeyle ortak parçaları yeniden aramıyor ve daha küçük dilimlerde kuruluyor (dosya bayt bayt aynı); kontrol koşuları yan yana okuyor; `maintain_idle` yalnız yeni yazılmış (mühürsüz) koşuları doğruluyor (26 Aralık, kullanıcı kararı). Eski dosyalardaki bozulma okunurken ya da `check_now` / `start_check` ile bulunur; README'de yazıyor.
  - Kalan: sürenin çoğu büyük belgelerin dosyalarını birleştirmek (~220 ms); Tantivy bu adımda birleştirme yapmıyor. Linux testleri 515 geçti (C ABI dahil, yüzey aynı); sonra standart paket Linux ve Windows'ta geçti. Bu iş DLL üzerinden ölçülmedi.
- [x] **Üst üste iki bakım çağrısı birbirinin dosyasını silebiliyordu** (26 Aralık'ta bulundu, düzeltildi). `maintain_idle` arama önbelleklerini arka planda kurmaya başlayıp döner; hemen ardından gelen ikinci çağrı, süren kurulumun geçici dosyalarını çökme artığı sanıp siliyordu. Sonuç: çağrı "dosya yok" hatası verebiliyor ya da önbellek o turda kurulmuyordu. Belgeler etkilenmiyordu. Test: `maintenance_leaves_the_files_of_a_running_build`.
- [ ] **Yükleme tepesi ve boşta RAM (SQLite önde).** PC, 0.3.3: 25,5–27,8 MiB (17,9) ve 1,3–1,4 MiB (0,8).

## Bilinen sorunlar (sonraya bırakıldı)

- [ ] **Linux'ta glibc'nin tuttuğu boş bellek (70–95 MB)** (29 Aralık). Motorun kullandığı 5–20 MB. Denenecek: birleştirme ve boşaltmanın büyük
  geçici tamponlarını `mmap` ile almak, `malloc_trim` aralığını kısaltmak (bugün 60 s). jemalloc 18 MB (glibc 67), hız kaybı yok (4 dakika, 4 çekirdek, tek koşu); kütüphane
  ayırıcıyı kendisi seçmiyor. Hangi tamponların payı büyük, ölçülmedi. 0.4.1'e girmedi.

- **Linux, glibc: sürekli yük altında özel bellek büyüyor** (22 Aralık). 30 dakika sabit yükte 81 → 127 MB, gittikçe yavaşlayarak; belge sayısı sabit. Sızıntı belirtisi yok: 4 dakikalık koşuda jemalloc 17–19 MB ve mimalloc 34–39 MB düz, `MALLOC_ARENA_MAX=2` ~37 MB; Windows 30 dakikada 18–21 MB. Kütüphane ayırıcıyı değiştirmiyor; host için öneri README notu. 30 dakikalık jemalloc koşusu yapılmadı.
- **Belge sayısıyla büyüyen RAM.** Arama belleği için yukarıdaki "Arama belleği, veritabanı açıkken" maddesine bakın. Yüklemede de RAM belge sayısıyla büyüyor: 1 milyonda 0.3.4 tepe 84 MB (SQLite 50, Tantivy 262). 0.3.6.
- **Yük altında ara sıra yavaş arama** (22 Aralık, Linux, 30 dakikalık yük). 10 saniyelik dilimlerde arama p99 genelde 10–50 ms, bazı dilimlerde varsayılan modda 460, hafif modda 855 ms. Nedeni ayrılmadı.
- **Nadir alt dize, 1 milyon belgede güncelleme/silmeden sonra: kod yazıldı, standart paket geçti** (23 Aralık; [özet](benchmarks/rare-substring-1m-20261223/summary.txt)). Neden kanıtlandı: 64'ten çok aday kelimesi olan terim yaygın sayılıp belgeler okunuyordu. Artık eşleşen belge sayısına bakılıyor: 216 → 0,7 ms, 402 → 0,7 ms. Bedeli: çok yaygın hecelerde ~0,6 ms (`lar` 0,9 → 1,6).
  - Sonra (0.3.6): arama belgelerden başlıyor, karşılığını almadan yeterince belge okuyunca sözlüğe geçiyor (`Late`). Hiç geçmeyen iki harf 2,4 s → 123 ms, üç harfli kimlik parçaları 50–143 → 11–20 ms; yaygın hecelerde fark yok, istisna `e1` 8,3 → 11,6 ms. 1 milyon belge, sıcak; standart paket geçti. Aşağıdaki 50 binlik "dağınık silme" kaydı aynı nedene benziyor, yeniden ölçülmedi.
- **Büyük aralık filtresinden sonra aynı süreçte kelime araması ~0,07 ms uzuyor** (22 Aralık, 100 bin, 50 bin sonuç: 0,07 → 0,15). Filtresiz koşuda fark yok; ayırıcının (glibc) bellek durumundan olduğu tahmin, kanıtlanmadı.
- **Tam sayım ~%7 yavaş** (22 Aralık, 100 bin, 50 bin sonuç: 0,776 → 0,830 ms; dört tekrar). Aynı koşuda önek ve alt dize %11 hızlı.

- **Başlığı bozuk önbellek uyarısı: kod yazıldı, standart paket geçti** (23 Aralık, kullanıcı kararı: 0.3.6'dan önce). `words`/`grams`/`order` dosyasının başlığı bozuk ya da dosya kesikse açılış bunu hasar sayıyor: host `INDEX_DAMAGED`, kurulunca `INDEX_REPAIRED` alıyor. Eksik dosya ve başka parçanın ya da sürümün sağlam başlıklı dosyası uyarı vermiyor. Alan sıralama dosyaları (`sort-*`) kapsam dışı: bozuksa sessizce yeniden kuruluyor.

- **Sınırsız toplu yükleme** (21 Aralık, kullanıcı kararı: 0.3.4'ten sonra). Tek atomik commit en çok 10.000 işlem, 64 MiB kodlanmış veri, 1 MiB anahtar metni ve 24 MiB dizin tahmini alıyor (sonuncusu 0.3.4 adayında 4 MiB'tan çıkarıldı; ölçümü sürüyor). Rakiplerde sabit belge sınırı bilmiyoruz. Fikir: büyük commit'in koşularını parça parça diske yazıp hepsini son adımda tek seferde yayınlamak; RAM düşük kalır. Gereken: sürümün hepsinde aynı olması, 10.000'den fazla anahtarda tekrar ve guard denetimi, yarım kalan parçaların açılışta temizliği, C ABI yolu (tek paket sınırı da 10.000), kesinti/öldürme/dolu disk testleri. Kapanış ölçütü: 1M belge tek commit'te, tepe RAM sınırlı, kesintide ya hepsi ya hiçbiri.
  - **25 Aralık: kodu yazıldı, standart paket geçti.** Bir parçayı aşan commit yayımlanmamış birkaç koşu olarak yazılır, tek manifest hepsini birden yayımlar; dosya biçimi değişmedi. C ABI toplu ekleme ve silmedeki 10.000 sınırı da kalktı (yüzey aynı; 25.000 kayıtla denendi).
  - Ölçüm ([ham veri](benchmarks/beta2-20261225/one-commit/results.txt); Linux, 4 çekirdek, 1 milyon yapay belge, tek commit, tek koşu): 47,6 s, tepe RSS 92 MB, diske yazılan 4.657 MB, son boyut 942 MB. Tantivy (tek yazma iş parçacığı, 50 MB bellek ayarı) 56,7 s, 400 MB, 1.398 MB, 808 MB. Eşleşmenin bedeli: 3,3 kat fazla yazma, %28 fazla CPU.
  - 800 bin belgede zorla kapatıldı: açılışta belge yok. Artık parçalar (~800 MB) sonraki yayına kadar diskte kalır (test: `parts_of_a_crashed_commit_go_with_the_next_publication`).
  - Linux testleri 502 geçti, 1 kaldı (eski 64 MiB sınırını bekliyordu; güncellendi, o dosya Linux'ta yeniden geçti). Sonra standart paket Linux ve Windows'ta geçti. Ölçülmedi: gerçek belgeler, 1 milyondan büyük commit, DLL üzerinden.
- [x] **Linux: başarısız açılıştan hemen sonra veritabanı "zaten açık" diye reddedilebiliyordu** (25 Aralık, standart pakette bir disk hatası testinde çıktı; en az 0.3.4'ten beri var). Program o sırada başka bir süreç başlatıyorsa, yarıda kalan açılışın kilidi o süreç çalışana kadar kalıyordu. Kilit artık her hata yolunda açıkça bırakılıyor. Test: `a_failed_open_does_not_keep_the_directory_locked`; önce 3.000 denemede ~2.500 ret, şimdi 0. C ABI: aynı açılış yolu, yüzey değişmedi.
- [ ] **0.4.0'dan sonra: başka programlardan salt okunur erişim** (25 Aralık, kullanıcı kararı). Klasör kilidi bütün veritabanını tek programa ayırıyor; ikinci program okumak için bile açamıyor. Tantivy ve SQLite'ta yazan varken başka programlar okuyabiliyor. Zor yanı: arka plandaki dosya silme başka programın okuduğu dosyaları bilmiyor; okuyucuların kaydı (çöken okuyucu dahil) gerekir. C ABI'ye de salt okunur açılış eklenir.
- [ ] **0.4.0'dan sonra: `siftwake-server`** (25 Aralık, kullanıcı kararı). Veritabanını tek başına açan, HTTP/JSON ile arama, okuma, ekleme ve silme sunan ayrı paket; motor paketine bağımlılık eklenmez. Öneri: axum; aramalar `spawn_blocking` içinde kendi okuyucusuyla, yazmalar tek yazıcıya sırayla (küçükler tek commit'te toplanabilir), boşta bakım. Giriş, yetki ve TLS'in kapsamı henüz belirlenmedi.
- [x] **0.4.0'dan sonra: C# wrapper'ı** (26 Aralık, kullanıcı kararı; 0.4.1'de yapıldı). Bugün C#'tan yalnız DLL fonksiyonları elle tanımlanarak kullanılıyor. Hazır sınıflar bunu üstlenir: açma, ekleme, arama, bellek geri verme, hata kodlarını istisnaya çevirme, boşta bakım. Motor değişmez. Öneri: wrapper ve Windows x64 DLL'i tek NuGet paketinde; Linux ayrıca bakılır (C ABI bugün yalnız Windows x64 için belgeli). **Yazıldı (28 Aralık, 0.4.1):** `bindings/dotnet`, .NET 8+, Windows x64 DLL'i içinde. Belgeyi geri okuma eklendi (kullanıcı kararı): C ABI'de yeni `sw_content_get` (`sw_abi_version` 10), C#'ta `Get`; motor ve dosya biçimi değişmedi. 13 C# ve 31 C ABI testi geçti; paketten kurulan .NET 10 programı çalıştı. NuGet'te yayınlanmadı. Eksik: anahtar yalnız sayı; Linux yok; C#'tan arama ve yazma hızı ölçülmedi.
- [x] **Açık dosya sayısı veritabanıyla büyüyordu** (beta 3, 25 Aralık). Linux'ta motor artık sürecin izninin (`ulimit -n`) çeyreğini hep açık dosyalara, çeyreğini sırayla açılıp kapananlara ayırıyor; yarısı programın. Yeniden açılan dosya aynı ve değişmemiş olmalı, yoksa okunmuyor. Windows'ta sınır olmadığı ve tutamaçlar yazanları engellediği için davranış aynı. Dosya biçimi aynı. 1 milyon belge 64 dosya izniyle açılıp aranıyor (önce açılmıyordu); 300 bin belge 128 izinle yükleniyor. 64 izinle yükleme hâlâ hata veriyor: birleştirmenin geçici dosyaları (veritabanıyla büyümüyor). 40 izinle 1 milyonluk arama ölçüm aracında hata verdi, nedeni incelenmedi. 10 milyon belge denenmedi. Test: `tests/open_files.rs` (Linux; beta 2'de kalıyor), `src/segment/handles.rs`. Standart paket Linux ve Windows'ta geçti. C ABI: yüzey aynı, testleri geçti, DLL ölçüldü.
- [x] **Yaygın kelimede sonuç sayısı iki kat hızlı** (beta 3, 25 Aralık). Her belge için koleksiyon üyeliği soruluyordu; koşunun bütün belgeleri o koleksiyondaysa artık sorulmuyor. 1 milyon belge, Linux, sıcak, beta 2 → şimdi: belgelerin %50'si 7,1 → 3,6 ms, %10'u 1,55 → 0,83, %1'i 0,28 → 0,20; öbür arama türleri aynı. Aynı anda 1 ve 64 okuyucuda saniyede arama ortalama ~%10 arttı ([ham veri](benchmarks/open-files-20261225/)).

- **Dağınık silmelerden sonra alt dize 8–12 ms'de kalabiliyor** (18 Aralık, 50k; normal ~1 ms). Bakım bitse de, yeniden açılsa da sürüyor; sonuçlar doğru, önek/kelime normal. 0.3.2'de de aynı, gerileme değil. Nedeni bulunmadı; kurulamayan önbellek olmadığı görüldü ([rapor](DELETE-KILL-50K-20261218.md#yan-bulgu-dağınık-silmeden-sonra-alt-dize-812-ms)). Tekrarı: `delete-kill` bench'i, `BENCH_KILL_REFILL=1`, tur 23/26/29.

- **Gram listesi olmayan alt dize taraması SWWRD005 ile +%11** (15 Aralık; SWWRD005 ile gelen C ABI alt dize +%5–8 gerilemesi aynı gün kapandı, [rapor](SUBSTRING-DECODE-50K-20261215.md)). İlk bakımdan önce, gram listeleri kurulmadan 37 alt dize sorgusu SWWRD004'te 2,71–2,97 s, yenide 3,20–3,31 s (C ABI, 50k, üç eşli oturum). Geçici bir durum: ilk bakımdan sonra gram listeleri devreye giriyor. Yol: `scan_containing` (tek tamponda kelime yeniden kurma). Bakılmadı. 17 Aralık kullanıcı kararı: öncelik değil, bakım gelince kendiliğinden kapanıyor; şimdilik zaman harcanmayacak.

- **Çok farklı kelimeli metinde bakım RAM tepesi** (13 Aralık, kullanıcı kararı: şimdilik ciddi değil, sonra bakılacak). Neredeyse her kelimesi farklı 32 MiB belgeden sonra bakım (sözlük merge'ü) heap'te +17 MiB tutuyor; normal Türkçe metinde 50k bakım tepesi 6–7 MiB. Geçici RAM, bakım bitince serbest kalıyor; disk değil. Bellek kopyadan değil farklı kelime sayısından büyüyor, sabit üst sınırı yok (UUID/hash'li log, base64, kod gibi içerik). Muhtemel kaynak: merge yolunda sözlüğün ofset tablosu (kelime başına 4 B) bellekte bütün tutuluyor; yığın iziyle doğrulanmadı. Ölçüm: `PROBE_WORDS=2000000 cargo test --release --test maintain_peak_probe -- --ignored --nocapture` ([rapor](BORROWED-COMMIT-50K-20261213.md)). Sözlük dosyasının diskteki boyutu bu durumda ölçülmedi.

18 Aralık — **Silme sırasında süreç sonlandırma: 420 öldürmede kayıp, yarım silme ya da geri gelen belge yok** ([rapor](DELETE-KILL-50K-20261218.md)). C ABI testi `process_kill_during_deletes` ve 50k bench modu `delete-kill`. Açık: güç kesintisi, Linux, 50k üstü.

18 Aralık — **Üç motor kıyası 0.3.3 ile yenilendi** ([rapor](THREE-ENGINE-50K-20261218.md)). Önek ilk sayfa 19,5 ms (Tantivy 36,4, SQLite 63,8), 41/41 en hızlı; disk 134,0 MB. Yükleme tepesi 22,0–25,2 → 25,5–27,8 MiB. Açık: büyük belge sonrası bakım ~0,8 s (Tantivy 5 ms); soğuk cache, Linux, 50k üstü.

18 Aralık — **Bozuk önbellekle eşzamanlı yük: doğru, ama bozuk koşuda arama tam taramaya düşüyor** ([rapor](CONCURRENT-LOAD-50K-20261217.md#bozuk-önbellekle-eşzamanlı-yük-18-aralık)). Bench: `BENCH_DAMAGE_MS` (motor açıkken words/grams/order önbelleğinde 200 ms'de bir bayt) ve `damage-probe`. 50k, 1/4 okuyucu, karışık yazar: ~1.150 bayt bozuldu, hiçbir yanlış sonuç ya da `SW_REBUILD_REQUIRED` yok. Açık (performans): ana indekste gram yok; `words`/`grams` hasarlı koşuda sorgu başı 0,2–0,7 s (normal ≤6 ms) bakım onarana kadar; tespit edilmemiş hasar bakımdan sonra ilk okumada çıkıyor; yeniden açılış hasarı bilmiyor (ilk tur 7,5–92 s). **Düzeltildi:** tick açılıştaki önbellekleri arka planda tarıyor (sağlam 50k: +7 tick, +2 ms), hasarlı önbellek merge'lerden önce yeniden kuruluyor; aramasız tick senaryosunda ilk tur 51 s → 0,12 s. C ABI 4: `sw_content_next_warning` (`SW_WARNING_INDEX_DAMAGED`/`_REPAIRED`) ve stats `damaged_index_runs`. Açık: tick'ten önce yapılan aramalar onarıma kadar yavaş; blok düzeyinde hasar yok; kontrol edilmiş bloğa motor açıkken dışarıdan yazılması yanlış sonuç veriyordu (testle üretildi), Windows'ta dosya kilidiyle kapatıldı (`651764f`; tarama ve onarım `c03ba32`); Linux'ta ve diskin kendi bozmasında açık sürüyor; soğuk disk tarama ölçülmedi.

18 Aralık — **Karışık yazar (ekleme/silme/yeniden yazma) eşzamanlı okuyucularla doğru** (commit `c761043`; [rapor](CONCURRENT-LOAD-50K-20261217.md#karışık-yazar-18-aralık-ekleme-silme-yeniden-yazma)). C ABI bench'ine `mixed` ve `mixed-paced` yazarları eklendi; okuyucular her sayfayı, arama sırasında durumu bilinen belgelere göre kontrol ediyor. 50k, 1/4 okuyucu, 23.900–30.600 silme+ekleme: hata yok, sondaki `verify` temiz. Bedeli: kirli fazda okuma %26–30 yavaş (alt dize p50 1,25 → 1,98 ms). Ayrıştırma: silmesiz aynı yazar daha yavaş, yani kaynak silme değil, tick'siz biriken commit koşularındaki belge sayısı (bekletilen "commit koşularının gram listesi" kalemi), stres tick p95 7,5 → 10,8 ms; bakımdan sonra fark yok. Açık: tekrar, büyüyen/küçülen belge sayısı (silme sırasında süreç sonlandırma yapıldı, yukarıda).

17 Aralık — **0.3.3 öncesi kontrol: bozuk önbellek artık `SW_REBUILD_REQUIRED` değil; 0.3.2 ile çapraz açma temiz; ilk açılış gerilemesi düzeltildi** ([rapor](RELEASE-CHECK-0.3.3-20261217.md)). Commit `3e7bec8`; testler 389 geçti, 0 hata. (1) Gövdesi bozuk `words.idx`/`grams.idx`/`order.idx` aramayı `Corrupt` ile düşürüyordu (C ABI: `SW_REBUILD_REQUIRED`), `words.idx`te bakım da düşüyordu; artık önbellek hasarlı işaretleniyor, sorgu önbelleksiz tekrar koşuyor, bakım yeniden kuruyor. (2) 0.3.2 ↔ yeni DLL, 50k, iki yön 12/12 adım temiz. (3) CLI `--format`. (4) Bugünkü `4d05460` merge çıktısının açılış mührünü atlatıyordu: yüklemeden sonraki ilk açılış 5–7 → 225–390 ms; düzeltildi (7,0 ms). Gerileme (0.3.2’ye karşı): yazma 6,2–8,8 → 5,6–5,8 s, bakım 3,9 → 2,5 s, disk aynı, sorgular aynı. Yükleme RAM’i +4–7 MiB idi (`edf633c`, merge gram listeleri); 18 Aralık: sıralayıcı bütçesini kapasiteye uygular, gram listeleri parça parça yazılır, kelime paketleri büyümez → tepe ~36,5 → ~35 MiB, yazma ve bakım hızı aynı (0.3.2: ~30,5). 512 KiB merge bütçesi 2,5 MiB daha düşürüyordu ama yazmayı %11 yavaşlattı; kullanıcı kararıyla 2 MiB kaldı. Kalan ~4,5 MiB kabul (commit `d59be8b`). Ayrıca `mtime_order` testindeki yetim merge dosyası hatası düzeltildi. Diğer açıklar: karışık yazar, bozuk önbellekle eşzamanlı yük, soğuk cache, Linux.

17 Aralık — **Yazarken mtime sıralı sorgu kuyruğu kapandı: p95 10–21 → 1–3 ms** ([rapor, bulgu 6](CONCURRENT-LOAD-50K-20261217.md)). Commit `4d05460`; testler 386 geçti, 0 hata. Neden: mtime sıra önbelleği olmayan koşuda sıralı sorgu eşleşen her belgeyi açıyordu; commit koşuları ve merge çıktıları bu önbelleği yalnız bakımda alıyordu. Artık yazar her yeni koşuya bellekte sıra sütunları veriyor, merge çıktının dosyasını girdilerin sütunlarından belge okumadan yazıyor. DLL ABBA (C ABI, 50k, 1/4 okuyucu): önek/mtime ve kelime/mtime p95 yazarken 7–21 → 1,1–2,7 ms; yazarken sorgu/s ~2×, kirli fazda 2–3×; yazar ve boşta aynı aralıkta (makine dalgalıydı). C ABI: yüzey ve `sw_abi_version` aynı, yeni tick'li mtime testi. Açık: alt dize/mtime p95 7–11 ms (alt dize planının kendi maliyeti), SWSRT001 alanları için aynı iş, yeniden açılıştan sonraki ilk merge eski yolda; yazma/bakım, RAM/disk, 8+ okuyucu, soğuk cache, Linux ölçülmedi.

17 Aralık — **Commit'te dosya açma maliyeti düştü: stres yazar +%20, tick p95 ~2 ms** ([rapor, bulgu 5](CONCURRENT-LOAD-50K-20261217.md)). Commit `021f251`; testler 383 geçti, 0 hata. Neden: Defender bu makinede boş olmayan her dosya açılışında ~0,55–1 ms tarıyor; commit yazdığı dosyaları yoldan yeniden açıyordu (yazar zamanının %32'si). Yazıcı tutamaçları yeniden kullanılıyor, WAL okuma tutamacı WAL boşken açılıyor, `.fdb` kilidi indeks kurulurken paralel açılıyor, commit içi iki gereksiz geri kazanım turu kalktı. 8 commit'te bir geri kazanım denendi, tick/commit p95'i yükselttiği için bırakıldı. DLL, 50k: stres belge/s r1 ~2.000 → ~2.435, r4 ~1.900 → ~2.240; commit p50 −%22–25; tick p95 r1/r4 stres ~12 → ~2,5 ms; r4 stres yazarken sorgu/s 1.217 → 1.658; boşta/kirli/bakım sonrası aynı. Kalan: geri kazanımın silmeleri ve manifest okuması; son DLL tabanla aynı saatte ABBA'lanmadı.

17 Aralık — **4 okuyucuda yazar kaybı kapandı: ortak sayfa önbelleği kilidi küçültüldü** ([rapor, bulgu 4](CONCURRENT-LOAD-50K-20261217.md)). Commit `f0a91ce`; testler 380 geçti, 0 hata. Örnekleme: yazar ve okuyucular zamanın ~%27'sini `paged::Cache` kilidinde bekliyordu (kilit sayfa okuma, checksum ve çözmeyi de kapsıyordu). Artık yalnız arama/ekleme kilit altında, sayfalar `Arc` ile paylaşılıyor. ABBA, DLL, 4 okuyucu: stres yazar belge/s 1.460 → 2.000 (`820f9b6`: 1.813), commit p50 62 → 41 ms, tempolu tick p95 4–17 → 1,2–1,7 ms, boşta sorgu/s 5.720 → 7.070, bakım sonrası 5.440 → 6.540. 1 okuyucuda boşta/bakım sonrası %0–3 düşük. Kirli faz (tick yok) 4 okuyucuda düşük görünüyor ama nedeni veritabanı durumu: yazar durduğunda yeni merge çıktısının mtime sırası henüz kurulmamış (klasör listesiyle doğrulandı). Disk biçimi, C ABI yüzeyi, `sw_abi_version` aynı. **Açık:** commit'te dosya açma yazarın %32'si; merge çıktısının mtime sırası bakımı bekliyor; 8+ okuyucu, karışık yazar, soğuk cache, Linux, 50k üstü ölçülmedi.

17 Aralık — **Merge gram listelerini kendisi yazıyor: yazarken alt dize 5,9–12 → 0,8–2,9 ms** ([rapor, bulgu 3](CONCURRENT-LOAD-50K-20261217.md)). Commit: `edf633c`; tam test paketi geçti, 0 hata. Neden: merge/revizyon çıktısı gram listesiz yayınlanıyordu; alt dize o koşularda bütün kelimeleri tarıyordu (çağrı başına ~1,2 ms, sorgu başına ~7 çağrı). İlk deneme (sırayla, sözlükle aynı dosyada) stres yazarı −%31 yavaşlattı (koşu sayısı 20 sınırında, commit merge'ü 148 kez bekledi); son hâli: gram dosyası sözlük yazılırken aynı geçişte, küçük sözlükte bellekte, merge'de kopya/indeksle paralel thread'lerde. Okuyucusuz stres yazar eski hızında (2.135 belge/s, bekleme 12 → 14). ABBA, DLL: tempolu kirli fazda alt dize p50 12,4 → 0,8 ms, sorgu/s 153 → 434; stres yazarken alt dize 9,7–12,6 → 2,7–2,9 ms, sorgu/s 188 → 279 (4 okuyucu 742 → 1.067). Bedel: stres 1 okuyucu belge/s −%3,5; **4 okuyucuda belge/s −%18, commit p50 47 → 61 ms, tempolu tick p95 0,9 → 12,8 ms** — okuyucuların CPU'su düştüğü ve okuyucusuz yazar etkilenmediği için kilit çekişmesi şüphesi, ölçülmedi; RAM tepesi +1–7 MiB. Disk biçimi, C ABI yüzeyi, `sw_abi_version` aynı; Rust `WordIndexReport.with_grams` eklendi; C ABI ve süreç öldürme testleri eklendi. **Açık:** 4 okuyucu yazar kaybının nedeni; commit koşuları gram listesini hâlâ bakımdan alıyor (stres kirli fazda alt dize ~2 ms).

17 Aralık — **Eşzamanlı yük ölçüldü (C ABI, 50k): iki bakım hatası düzeltildi** ([rapor](CONCURRENT-LOAD-50K-20261217.md)). Commit: `45b5405`, `820f9b6`; testler 377 geçti, 0 hata. (1) Merge sürerken türetilmiş önbellekler (gram listesi, mtime sırası) hiç kurulmuyordu; sürekli yazmada yeni koşular gram'sız kalıyordu. Artık merge/revizyonun girdisi olmayan koşular için yanında kuruluyor. (2) Arka plan revizyonu çıktısını kelime sözlüğü olmadan yayınlıyordu; tick gelmezken her sorgu ~2.000 adayı gövdeden doğruluyordu (kelime/ID dahil ~24 ms). Artık sözlük girdinin sözlüğünden eşleniyor. ABBA, DLL: tempolu yazar sonrası kirli fazda sorgu/s 44 → 170 (4 okuyucu 176 → 648), p50 24,7 → 0,53 ms; stres yazarken sorgu/s 109 → 197 (4 okuyucu 428 → 733), p95 42 → 20 ms, alt dize p50 21 → 9,5 ms. Bedel: yazarken RAM tepesi +3–10 MiB; 4 okuyucu + streste commit p50 +%12, belge/s −%10. C ABI yüzeyi ve `sw_abi_version` aynı; host tick yolu ve C ABI testi eklendi. **Açık:** yazarken alt dize hâlâ 5–10 ms (boşta 0,2); kirli fazda gram'sız alt dize 11–15 ms (merge/revizyon sözlüğü gram listesiz yazıyor; üstteki işte düzeltildi). Ölçülmeyenler: 8+ okuyucu, ekleme/silme karışık yazar, büyük belgeli yazar, soğuk cache, Linux, 50k üstü.

16 Aralık — **Depolama biçimi sürümü: `sw_format_version`, `sw_content_probe_format`, `SW_FORMAT_TOO_NEW`; C ABI 3** ([rapor](FORMAT-VERSION-20261216.md)). Commit `12579d7`; testler 374 geçti, 0 hata. Biçim 1 = 0.3.1'e kadar, 2 = 0.3.2'den beri (FDBLOG05). Yoklama klasörü açmadan ve kilitlemeden okuyor, açık oturumda da çalışıyor. Daha yeni manifest sürümü/magic'i artık `Corrupt` → `SW_REBUILD_REQUIRED` değil `FormatTooNew` → `SW_FORMAT_TOO_NEW`; dosyalar değişmiyor (testli). Kural: yeni biçim manifest sürümünü de artırır. Manifest sürümü bu iş için artırılmadı (0.3.2 boşuna reddederdi). Performans yolu değişmedi, DLL ile yeniden ölçülmedi. Açık: 0.3.1/0.3.2 DLL'leri bunu bilmiyor (0.3.1 hâlâ `SW_REBUILD_REQUIRED` döner, README uyarıyor); JSON Lines arayüzünde yoklama yok; 0.3.3 sürüm notu yazılmadı.

16 Aralık — **Gram listesi kesişimi akışlı: C ABI alt dize/ID −%3 (medyan toplamı), geomean 0,935–0,946** ([rapor](GRAM-STREAM-50K-20261216.md)). Commit: `de263f4`; testler 369 geçti, 0 hata. Profil: gram listeleri küçük (çoğu 1–12 bin kelime) ve adaylar yoğun; atlama tablolu SWGRM002 neredeyse her bloğu yine çözeceği için yapılmadı. Asıl maliyet kesişimin biçimiydi (listeyi diziye açıp her aday için ikili arama). Değişiklik: liste çözülürken adaylarla tek geçişte yürüme, son adayda durma; kesişim tur başına 2,79 → 1,99 ms, plan 3,85 → 3,05 ms. 64 kuralı değiştirilmedi (ilk sayfa kararını da belirliyor). Disk biçimi, C ABI yüzeyi ve `sw_abi_version` aynı; DLL ile ölçüldü. Açık: plan hâlâ ~3 ms/tur (bitpack gram listeleri ya da daha uzun gramlar biçim değiştirir); gram'sız tarama +%11; eşzamanlı yük, soğuk cache, Linux, 50k üstü ölçülmedi.

15 Aralık — **C ABI alt dize gerilemesi kapandı: SWWRD004'e göre alt dize/ID 1,066–1,077 → 0,981, kelime/ID 0,846, önek/ID 0,956** ([rapor](SUBSTRING-DECODE-50K-20261215.md)). Commit: `08a1572`; testler 368 geçti, 0 hata. Profil: C ABI aramaları yalnız ID döndürdüğü için kelime yolu görünür; tur başına ~25 ms'nin 4,3 ms'si gram listeleri (427 bin numara çözülüp 3,2 bin aday kalıyor), 0,36 ms'si blok çözme. Değişiklik: sıralı liste çözümünde tek bayt hızlı yolu (gram + belge listeleri −%12–13) ve alt dize adaylarında bloğu son adaya kadar çözme (−%25). Disk biçimi, C ABI yüzeyi ve `sw_abi_version` aynı; DLL ile ölçüldü. Açık: gram'sız tarama +%11 (yukarıda), gram listesi çözümü hâlâ kelime yolunun en büyük kalemi (16 Aralık: kesişim akışlı yapıldı, yukarıda). Ölçülmeyenler: eşzamanlı yük, soğuk cache, Linux, 50k üstü.

15 Aralık — **0.3.2 yayımlandı** (kullanıcı onayıyla): ortak gövde sözlüğü, SWWRD005, büyük belgeler parça parça, tembel mtime sırası; [sürüm notu](RELEASE-0.3.2.md), [üç motor kıyası](THREE-ENGINE-50K-20261215.md). 50k: disk 134,0 MB (Tantivy 127,6–128,4), 41/41 en hızlı ilk sayfa, 32 MiB commit payı 18 MiB. Açık: C ABI alt dize +%5–8; büyük belge sonrası bakım 1,4 s (Tantivy 8 ms); açılış → ilk sonuçta SQLite önde (4,0–7,5 / 7,8–8,6 ms); light WAL 32 MiB commit 65 MiB; eşzamanlı yük, soğuk cache, Linux, 50k üstü ölçülmedi.

15 Aralık — **Kelime sözlüğü blokları (SWWRD005): `words.idx` 31,1 → 23,8 MB, disk 141,3 → 134,0 MB** ([rapor](WORD-BLOCKS-50K-20261214.md)). 16 kelimelik önek paylaşımlı bloklar, blok tablosu, belge listeleri ayrı bölümde; eski dosyalar bakımda yeniden kuruluyor. 367 test. Motor araması gürültü içinde; C ABI kelime −%6–8, önek aynı. **Açık:** C ABI alt dize (bakımdan sonra) +%5–8 (4 çiftte tutarlı; kullanıcı kararı: sonra bakılacak); gram'sız alt dize +%15 (2,06 → 2,37 s, ilk bakıma kadar); seed CPU +0,5–1 s. Commit: `c7862bd`. Diğer açıklar: belge listelerinin bitpack'i (~−2 MB); +17 MiB bakım probu yeniden ölçülmedi; eşzamanlı yük, soğuk cache, Linux.

14 Aralık (akşam) — **Ortak sözlük: bakım bedeli +1,6 → +0,3 s, CPU önceyle aynı; disk 141,3 MB** ([rapor](BODY-DICTIONARY-50K-20261213.md)). `diag::payload_recodes` saydı: run başına sözlükte 50k belgede 69.989 gereksiz yeniden kodlama vardı; tek ortak sözlükle 0. Açık: sözlüğün uzun ömürde eskimesi ölçülmedi. 363 test.

14 Aralık — **Gövde sözlüğü + kendi LZ4 kodlayıcıları: disk 169,6 → 140,8 MB, arama önceyle aynı, bakım +~1,6 s** ([rapor](BODY-DICTIONARY-50K-20261213.md)). Kendi sıkıştırıcı (`payload/dict_lz4.rs`, 2^15 tablo run başına bir kez, 6 baytlık anahtar) `lz4_flex`'ten %32 hızlı, 7,9 MB küçük ve açması %7 hızlı. Tantivy farkı +42 → +13 MB. Açık: sorgu başına 64 KiB sözlük kopyası, bakımın kalan +1,6 s'si; C ABI matrisi bu turda gürültülü. 362 test. Önceki adım: 13 Aralık — disk 169,6 → 149,3 MB; okuma bedeli medyan +%2, en kötü +%5. `lz4_flex`'in sözlüklü çözücüsü yerine kendi çözücü (`src/payload/prefix_lz4.rs`) ve sıcak yollarda kopyasız okuma (`payload::Inflater`); 359 test. Aynı koşullarda: `lz4_flex` +%18–21, kendi çözücü + kopya +%3–4, kopyasız +%1–3. Açık: ilk sözlüğü kuran bakım +~1,7 s / CPU +~2,3 s (50k; sıkıştırma hâlâ `lz4_flex`); miras alınan sözlükle sonraki merge süresi ölçülmedi. Bakımın yazdığı run'lar FDBLOG05 (run başına ≤64 KiB sözlük) ve OFZ2 payload'lar; commit/WAL değişmedi; C ABI yüzeyi aynı, `tick` yolu testli. 50k: motor `.fdb` 116,2 → 95,9 MB (toplam −20,3), C ABI 166,1 → 152,1 MB. Bedel: tam belge döndüren motor matrisi +%18–23 (ilk sayfa medyanı +%10; iki harfli/sık alt dize doğrulaması), C ABI alt dize +%5, önek/kelime aynı; sözlüğün kurulduğu bakım +~2 s, CPU +~3 s. Commit edilmedi. Diğer açıklar: `words.idx` 31 MB (önek paylaşımı/blok ofset ~−11 MB, ölçülmedi); eşzamanlı yük, soğuk cache, Linux ölçülmedi; her kelimesi farklı metinde bakım +17 MiB.

13 Aralık — **Disk probu: 170 → ~138 MB yolu** ([rapor](DISK-PROBE-50K-20261213.md)). Yalnız ölçüm, motor değişmedi. Gövdeler belge başına LZ4 + run başına 64 KiB paylaşılan sözlük: 113,1 → 94,4 MB (−18,7), sayfa +0,05 ms, sıkıştırma 50k'da +1,1 s CPU. `words.idx` 31,1 MB: kelime metni 8,8 (önek paylaşımıyla 3,6), ofset tablosu 3,9 (blok ofsetle ~0,25), slot listeleri 16,3 (bitpack 14,3) → ~20 MB. Her belgenin kendine bağlantısı `.idx`'te 2,6 MB. Toplam tahmin ~138 MB (Tantivy alt dize şeması 137,8, kelime 127,6); gerçek motorda ölçülmedi. Sıradaki karar: önce hangisi (gövde sözlüğü en büyük, format değişir). Diğer açıklar: alt dize `sanat`/`toplam` 6–9 ms; eşzamanlı yük, soğuk cache, Linux ölçülmedi; her kelimesi farklı metinde bakım +17 MiB.

13 Aralık — **mtime sıralı arama sık terimlerde 8–12× hızlı** ([rapor](MTIME-LAZY-50K-20261213.md)). Kapsamlı yol (kelime, önek, bakımdan sonra alt dize) her adayın anahtarını okuyup hepsini sıralıyordu; artık (rank, slot) yığını, doğrulama ve anahtar yalnız sayfaya girenlere. C ABI 50k, medyan toplamı: önek 84–97 → 14–21 ms, kelime 86–95 → 10–15 ms, alt dize 82–87 → 35–46 ms; mtime/ID oranı 3–21× → 1,4–2,3×; `ve` 25,5 → 2,0 ms. Açık: alt dize `sanat`/`toplam` ID sırasında da 6–7 ms (alt dize doğrulaması); artan sıra ve Tantivy mtime kıyası ölçülmedi. Diğer açıklar: disk 170 MB (Tantivy 128–138); eşzamanlı yük, soğuk cache, Linux ölçülmedi.

13 Aralık — **Büyük belge commit'i C ABI'de 65 → 19 MiB** ([rapor](BORROWED-COMMIT-50K-20261213.md)). DLL metni kopyalamıyor (`commit_borrowed`, `DocumentRef`/`MutationRef`); motor büyük belgeyi stage'e parça yazıyor, push'ta index'liyor, run'a parça kopyalıyor; `doc_stat` yalnız alanları okuyor (`get_fields`). Kelime tablosu belge ortasında da taşıyor: her kelimesi farklı 32 MiB belgede heap +239 → +16 MiB. 50k, 32 MiB commit payı: C ABI 65,0–65,3 → 18,7–18,8, Rust API 32,8–32,9 → 18,3–18,5 MiB; yükleme, bakım, disk aynı. **Açık (yeni, ölçüldü):** her kelimesi farklı metinde bakım +17 MiB (sözlük merge'ü). Diğer açıklar: mtime sırası ID sırasından 3–20× yavaş; disk 170 MB (Tantivy 128–138); eşzamanlı yük, soğuk cache, Linux ölçülmedi; light WAL kolu yeniden ölçülmedi.

13 Aralık — **Bakım tepesi büyük belgede 34 → 6 MiB** ([rapor](MAINTAIN-STREAM-50K-20261213.md)). 256 KiB üstü gövdeler 64 KiB parçalarla okunuyor: merge/revizyon kopyası, sıkı mühürleme kontrolü ve sıra önbelleği; CRC ve UTF-8 akışla, disk biçimi aynı. 50k + 2/8/32 MiB: motor 34,5–34,6 → 6,2–6,3 MiB, C ABI `tick` 34,2–34,3 → 7,4 MiB (Tantivy 3,5, SQLite 3,4–3,5), süre aynı. Bozulma, süreç sonlandırma ve mutasyon testleri. **Açık (yeni, ölçüldü):** C ABI'de 32 MiB commit motor payı 66,5–66,9 MiB (Rust API 33,1); DLL metni bir kez daha kopyalıyor — **kapatıldı aynı gün**, 18,7–18,8 MiB ([rapor](BORROWED-COMMIT-50K-20261213.md)). Diğer açıklar: mtime sırası ID sırasından 3–20× yavaş; disk 170 MB (Tantivy 128–138); eşzamanlı yük, soğuk cache, Linux ölçülmedi.

5 Aralık — **0.3.1 yayımlandı** (kullanıcı onayıyla): C ABI 2 ve tick düzeltmesi, [sürüm notu](RELEASE-0.3.1.md). Linux derlemesi ve mtime sırasının Tantivy kıyası sonraya.

5 Aralık — **C ABI v2 ve alt dize kıyası** ([rapor](CAPI-50K-20261205.md)). Arama bayrakları: önek, kelime, mtime azalan/artan. `tick` türetilmiş önbellekler bitmeden IDLE dönüyordu; düzeltildi (C ABI alt dize 1.480 → 37 ms, mtime önek 952 → 64 ms). Alt dize Tantivy'ye karşı ilk sayfa 20×, kesin sayım 15× hızlı. Açık: mtime sırası ID sırasından 3–20× yavaş; bakım tepesi ~34 MiB; eşzamanlı yük ve soğuk cache ölçülmedi; Linux derlemesi yok.

27–28 Kasım — **Yazma, açılış ve okuma yolları netleşti** ([plan](PATHS-PLAN-20261127.md), [ilerleme](PATHS-20261127.md)). Bu bitmeden yeni özellik yok.
- Adım 1 yapıldı: her yazma × okuma × durum kombinasyonunu kaba kuvvet modeline karşı sınayan `tests/paths.rs`; 90 test çağrısı `commit_owned`'dan ürün `commit`'ine geçti.
- Adım 2 yapıldı: bir commit belgelenen 10.000 mutasyonu gerçekten alıyor (önce ~1.900'de reddediliyordu); 10.000'lik commit tepe RAM 8,1–8,7 MiB. SEG05 repack test aracı olarak kaldı.
- Adım 3 yapıldı: `commit_owned` ve bellekteki delta silindi (−1.116 satır). 50k: okuma medyan toplamı 0,963, sayfalar ve indeks baytları aynı; ingest +%2,3 gürültü sınırında.
- Adım 4 yapıldı: `Check::Deferred`, `record_reads` ve REF01 adres haritaları silindi (−1.047 satır); `Check` artık `Sealed`/`Strict`. 50k: okuma medyan toplamı 1,010, ingest aynı, sayfalar ve indeks baytları aynı.
- Adım 5 yapıldı: tek tam arama yolu. `search_cancellable` (C ABI) tam sayımda 6,6–9,1× yavaş ayrı bir yol kullanıyordu ve 4096 üstü ofsetleri reddediyordu; artık `search` ile aynı kod, iptal destekli. 50k: tam sayım ve ilk sayfa aynı (0,992), sayfalar aynı.
- Adım 6 yapıldı: kalıcı yol tablosu [PATHS.md](PATHS.md) — her çağrının varsayılan yolu ve onu sınayan testler. Kapsanmayanlar: iptal gecikmesi, eşzamanlı yük ölçümü, C ABI `tests/paths.rs` dışında.
- Her zaman 0 olan `Stats::resident_documents` / `resident_text_bytes` silindi (kullanıcı kararı); protokol `stats` çıktısında artık yoklar. Sürüm notunda kırıcı değişiklik olarak yazılacak.

28 Kasım — **Büyük belge kıyası (Prefix, Word) yapıldı** ([plan](LARGE-COMPARISON-PLAN-20261128.md), [rapor](LARGE-COMPARISON-50K-20261128.md)).
- Prefix ve Word aramada Tantivy ~2 kat önde (Prefix ilk sayfa medyan toplamı 59,1'e karşı 33,2 ms). Fark iki kelimeli sorgularda (Siftwake ~2 ms taban, Tantivy 0,1–0,6 ms) ve çok sık kelimede tam sayımda ("ve" 8,3'e karşı 1,7 ms). **Yapılacak:** posting kesişimi ve sayım.
- Büyük belge içeren sayfalarda Siftwake 2,4 kat önde; 32 MiB'lık belge yazarken motor payı 37 MiB'a karşı 250 MiB.
- Disk (301'e karşı 128 MB) ve yükleme (22–23'e karşı 10,8 s) açığı sürüyor.
- Karar 4 verisi: hafif WAL katmanı tekli güncellemeyi 40 ms'den 1,7 ms'ye indiriyor; 8–32 MiB'lık belgelerde flush maliyeti var. Varsayılan olup olmayacağı kullanıcı kararı.
- Ölçülmedi: SQLite, soğuk cache, eşzamanlı yazma altında arama.
- Döküm ([rapor](QUERY-BREAKDOWN-50K-20261128.md)): fark belge okumadan değil, her sorguda eşleşme sayısıyla büyüyen sabit işten geliyor (tek sonuç bile 0,7–2,2 ms; Tantivy 0,03–0,4 ms). Sözlük slot listeleri bütünüyle çıkarılıyor ve sayfa dolunca durulmuyor. Belge okumada Siftwake daha hızlı. **Yapılacak:** tembel kesişim, kapsanan terimde trigram kontrolünü atlamak, sayım hızı.
- Karar verildi: `Stats::resident_*` sürümden önce silinecek. Hafif WAL katmanı şimdilik opt-in (kullanıcı emin değil).
- Aşama ölçümü: asıl maliyet sözlükteki küçük okumalar (sorgu başına 500–1.300, sürenin %70–85'i); kesişim önemsiz. Toplu okuma + pencereli önek araması ile okuma 140–550'ye indi; probe varyantlarında %20–55 hızlanma, ilk sayfa+50 belge medyan toplamı 53,2 → 38,2 ms, sonuçlar aynı. Tantivy hâlâ önde (limit 1: 0,02–0,4 ms'ye karşı 0,1–2,2 ms).
- Kelime sözlüğü (SWWRD003) yapıldı ([plan](WORD-DICTIONARY-PLAN-20261128.md), [rapor](WORD-DICTIONARY-50K-20261128.md)): Prefix ilk sayfa+50 belge toplamı 35,4 → 16,0 ms, Word 34,1 → 12,6; aynı oturumda Tantivy 23,1 ms — Siftwake önde. Tek sonuç/anahtar sorgularında Tantivy hâlâ önde (0,02–0,11'e karşı 0,07–0,36 ms). Disk 301 → 270 MB (Tantivy 128). Sonuçlar üç modda aynı.
- Büyük belge kıyası SWWRD003 ile yeniden koşuldu (aynı oturum, makine sabahtan yavaş): 41 sorgu ilk sayfa toplamı Prefix 27,5 / Tantivy 38,8 ms, Word 24,7 / 34,6 (sabah 59,1/33,2 ve 57,7/26,7); büyük belgelerle 460 / 1.109 ms. Siftwake önde olduğu vaka Prefix 60/82, Word 52/82.
- Yükleme aşamaları ölçüldü ([rapor](INGEST-STAGES-50K-20261128.md)): 21 Kasım motoruna göre regresyon yok (aynı oturumda 29,1 → 26,6 s). Yazmanın ~%60ı her commit için trigram indeksi kurup yazmak (add_builder 5,4 s + finish_delta 5,9 s); arka planda 34 merge 15,7 s. Yavaşlama makine durumundan.
- Commit kaynağı artık yeniden okunmuyor (kayıtlar yazılırken toplanıyor, çerçeve CRCsi yazılanla karşılaştırılıyor): 50k yazma 14,65 → 13,71 s (−%6,4), disk aynı. Kalan: yazılan indeksin yeniden açılması 1,34 s (bağımsız kontrol, kullanıcı kararı); merge politikası.
- Merge politikası denendi ([rapor](MERGE-POLICY-50K-20261128.md)): 8li birleştirme ve 128 MiB sınır; fark makine gürültüsünün içinde (aynı ayar 18–28 s), varsayılan değişmedi. 128 MiB sınırı 2 run bırakıyor, aramayı %7–12 hızlandırıyor ama sözlük kurulumu 3,6 → 6,5 s uzuyor. Önce ölçüm ortamı sabitlenmeli (fiş, Yüksek performans planı).
- Commit boyu denendi ([rapor](COMMIT-SIZE-50K-20261128.md)): 1.000 belgelik commit 500e göre yüklemeyi %29 kısaltıyor (20,5 → 14,6 s), RAM aynı, mevcut 4 MiB bütçeye sığıyor; 2.000/5.000 daha hızlı değil. Tantivy büyük committen daha çok kazanıyor (9,7 → 5,4 s). Karar: kıyas hangi commit boyunda yapılacak; commit_chunked parça boyu (32) toplu yükleme için küçük.
- Dizin kayıtlarını bellekte tutma (RAM bütçesi) denendi, geri alındı (kullanıcı kararı): yazma −%10,5 ama tepe RAM 19 → 29 MiB (4 MiB bütçe), 39 MiB (16 MiB). Yeniden denenirse: tek bayt tamponu, gerçek bellek = bütçe ([rapor](COMMIT-SIZE-50K-20261128.md#ek-commit-boyu-aynı-ram-bütçesi-büyük)).
- 0.2.0 hazırlandı: sürüm numarası, [sürüm notu](RELEASE-0.2.0.md), [doğrulama](VALIDATION-0.2.0.md), README/PERFORMANCE/ENGINE güncel; 305+8 test geçti. Tag ve push kullanıcı onayı bekliyor. Bulgu: CLI `--version` bayrağı yok, argümanı veritabanı klasörü sanıp `--version/` klasörü oluşturuyor.
- Üç motor aynı oturum ve düzenekte ölçüldü ([rapor](THREE-ENGINE-50K-20261128.md)): kıyas aracına SQLite FTS5 kolu eklendi (kelime/önek, aynı bağımsız model). Önek ilk sayfa 22,8 / 32,9 / 63,8 ms (Siftwake / Tantivy / SQLite), 41 sorgunun 32sinde en hızlı Siftwake. Yükleme 20,4–21,5 / 10,0–10,2 / 10,7–10,8 s; disk 270,5 / 128,4 / 223,3 MB; tepe 18,0–20,6 / 42,4–43,2 / 17,8 MiB; açılış→ilk sonuç 26,0 / 6,1 / 5,2 ms. SQLite yazmada, açılışta ve boşta bellekte bizden iyi.
- Merge dökümü ve trigram'sız commit ölçüldü ([rapor](MERGE-TRIGRAM-50K-20261129.md)): metin trigram'ı kalkınca yükleme + bakım 18,1 → 11,1 s, yazma 11,9 → 6,0 s, disk 270,5 → 229,7 MB. Merge'ün %60'ı posting birleştirme (çoğu trigram); kaynağı geri okuma 0,8 s ve belge kopyalama ~2,8 s trigram'dan bağımsız. Kullanılabilmesi için sözlüğün commit'te kurulması gerekiyor; bunun maliyeti ölçülmedi. Disk için asıl kaldıraç kaynak sıkıştırma (171 MB). Kullanıcı kararı (29 Kasım): geriye dönük uyumluluk aranmıyor.
- Sözlüğü commit'te ve merge'de kurmak ölçüldü ([ek](MERGE-TRIGRAM-50K-20261129.md#ek-sözlük-her-committe-ve-her-mergede-kurulursa)): bugünkü kurucuyla kayıp; trigram'sız + sözlük commit'te toplam 32–33 s (normal 18–20 s). Commit başına sözlük ~133 ms, merge'lerde 22 s. Kazanç için hızlı bellek içi commit sözlüğü ve yeniden tokenlamadan sözlük birleştirme gerekiyor; ikisi ölçülmedi.
- Prototip commit sözlüğü (bellekten, gram listesiz, merge'de yeniden tokenlamadan birleştirme) ölçüldü ([ek 2](MERGE-TRIGRAM-50K-20261129.md#ek-2-prototip-commit-sözlüğü-bellekten-gram-listesiz)): doğru (model ile aynı); trigram'sız + prototip normalden %22–37 kısa (gürültülü oturum: 16,0–19,9 s, normal 24,8–25,5 s). Sözlük birleştirme 34 merge'de 3,4–4,3 s. Kalan maliyet commit'te kelime toplama (2,6–3,6 s) ve yazma (1,8–2,6 s). Arama ve noktalamalı terimler ölçülmedi.
- **Karar (29 Kasım):** varsayılan yolda trigram olmayacak; trigram opsiyon olacak ve bakımda arka planda kurulacak. 1. adım (commit ve merge kelime sözlüğü, SWWRD004) yazıldı, commit edilmedi ([rapor](COMMIT-DICTIONARY-50K-20261129.md)): testler geçti, arama aynı, yükleme 20,7 → 25,0 s (trigram hâlâ yazılıyor), disk 270,5 → 256,3 MB. Sırada: commit sözlüğünü ucuzlatmak (~70 ms/commit), trigram'ı commit'ten çıkarmak, gram listelerini bakımda ayrı dosya.
- 2. adım (doğruluk kısmı) yazıldı, commit edilmedi ([rapor](NO-TRIGRAM-50K-20261129.md)): metin trigram'ı yazılmıyor. Aynı oturumda base'e göre yükleme + bakım 24,5 → 20,4 s (−%17), CPU −%34, disk 270,5 → 215,5 MB, tepe 19,5 → 17,8 MiB. Önek/kelime ilk sayfa %6–10 yavaş; **alt dize 50× yavaş** (tarama). Sırada: sözlükte alt dize taraması, noktalamalı terimler için aday, ilk sayfa farkı, trigram opsiyonu.
- Alt dize sözlük taraması, commit kelime tablosu ve sözlüğü doğrudan yazma eklendi, commit edilmedi ([döküm ve ekler](COMMIT-PROFILE-50K-20261129.md)). Aynı oturumda base'e göre yükleme + bakım 25,0 → 18,1 s (−%28), CPU −%42, disk −55 MB, tepe RAM aynı. Önek/kelime aynı; alt dize 1,8 / 2,5 s (base 0,12 / 1,17 s). Sırada: gram dosyası (alt dize), tablonun dökülmeden sığması, sabit commit maliyeti (~8,5 s).
- Bakımda gram dosyası (SWGRM001) eklendi: alt dize base hızında (124–129 / 1.165 ms). Aynı oturumda base'e göre yükleme + bakım 24,6 → 19,0 s (−%22), CPU −%34, disk 270,5 → 229,7 MB; üç arama modu base düzeyinde. Sırada: kelime tablosunun dökülmeden sığması (~0,8 s), sabit commit maliyeti, noktalamalı terimler için aday, trigram opsiyonu.
- Sıkı kelime tablosu (ilk slot kayıtta, ek slotlar ortak havuzda; sınır 3 MiB, kullanıcı kararı): yazma 14,5 → 11,7 s, commit p50 149 → 123 ms. Bugünkü başlangıca göre yükleme + bakım 24,0 → 16,8 s (−%30), CPU −%39, disk −41 MB; tepe RAM 19,9 → 20,8 MiB (+0,9). Sırada: sabit commit maliyeti, noktalamalı terimler için aday, trigram opsiyonu.
- Sözlük iş parçacığı (commit'te katlama + kelime tablosu ayrı iş parçacığında). Üç motor aynı oturumda ([ek](COMMIT-PROFILE-50K-20261129.md#ek-sözlük-iş-parçacığı-ve-üç-motor-aynı-oturumda)): ön plan yazma 8,6–8,8 s (Tantivy 10,3, SQLite 10,2), commit p50 84–86 ms (Tantivy 99–101); toplam 12,9–13,0 s (Tantivy 10,4, SQLite 11,0) — kalan fark bakım (~3,5 s) ve gram dosyaları (~0,85 s). Tepe RAM 21,5 MiB (Tantivy 42). Arama önek/kelime Tantivy'den %31/%33 kısa. Sırada: bakım/merge maliyeti, kaynak tek yazım + sıkıştırma, yeniden açmayı kaldırma kararı.
- Merge'de sözlük birleştirme bellek ayırmadan ([ek](COMMIT-PROFILE-50K-20261129.md#ek-bakım-ve-merge-dökümü-sözlük-birleştirmeyi-hızlandırma)): toplam 15,2 → 14,4 s, Tantivy'ye oran 1,28 → 1,21 (aynı oturum). Bakımın ~3 s'si son merge'leri beklemek; merge içinde kaynak yeniden yazma 1,8 s, kaynağı geri okuma 0,8 s, indeksi yeniden açma 0,6 s.
- **Sıradaki tasarım (konuşularak başlanacak):** yeni kaynak formatı — belgeler geliş sırasıyla tek kez yazılır, ~16 KiB bloklar halinde sıkıştırılır (LZ4), anahtar sırası kayıt tablosunda; büyük commit'lerde WAL yok, kalıcılık sınırı manifest yayımı; merge'de belge bloklarını çözmeden kopyalama veya değer ayırma (WiscKey tarzı, çöp toplama revizyon geri kazanımına bağlı). Ayrı karar: yazılan indeksi yeniden açmayı kaldırıp CRC ile doğrulamak (~1 s ön plan + 0,6 s merge).
- **Kullanıcı kararları (29 Kasım):** sıkıştırma belge başına LZ4 (`lz4_flex`), en iyi oran gerekmiyor, hızdan ödün yok ([ölçüm](COMPRESSION-PROBE-50K-20261129.md): 175 → 116 MB, 50 belgelik sayfa +0,08 ms; 16 KiB blok +0,40 ms). İndeksler sıkıştırılmıyor. Commit/merge'in yazdığı run dosyaları (kaynak, indeks, kayıtlar, sözlük) tek dosyada; bakımın kurduğu önbellekler (gram, sıralama, mühür) ayrı.
- Kaynak biçimi tasarımı yazıldı ([tasarım](SOURCE-FORMAT-DESIGN-20261129.md)): A sıkıştırılmış yük (`OFZ1`, kayıt/MET04/mühür değişmez, ≥256 KiB ham), B merge'de ham kopya, C geliş sıralı ve WAL'sız büyük commit, D run başına tek dosya. Sırada: A'nın yazımı.
- A yazıldı ve commit edildi (`151eef3`; belge başına LZ4, `OFZ1`) ([rapor](COMPRESSED-PAYLOAD-50K-20261129.md)): testler geçti (bozulma, süreç öldürme, bütün okuma yolları). Aynı oturumda disk 229,7 → 169,6 MB (−%26; Tantivy 128,4), yükleme + bakım 12,4 → 14,5 s (+%17; Tantivy 10,3), önek/kelime ilk sayfa +%17/+%21 (hâlâ Tantivy'den %22/%19 kısa), alt dize ilk sayfa +%55, tepe RAM aynı. unsafe çözücü %1–3 hızlı, güvenli kalındı. Yazma kaybı: belge commit'te iki kez, her merge'de yeniden sıkıştırılıyor — sırada B (merge'de ham kopya).
- B yazıldı (merge'de saklanan baytların çözülmeden kopyası, kayıtlar yazarken, yeni kaynak geri okunmuyor), commit edildi (`1a9c9bd`) ([rapor](MERGE-COPY-50K-20261129.md)): aynı oturumda yükleme + bakım A'ya göre 14,5 → 12,5 s (−%14; sıkıştırmasız base 12,4–13,0, Tantivy 10,4), CPU 21,0 → 18,4 s, tepe RAM 24 → 21 MiB, disk 169,6 MB, arama A ile aynı. Kalan: ön plan yazmada çift sıkıştırma (C), revizyon geri kazanımında geri okuma, alt dize ilk sayfa +%55.
- C'nin ilk adımı yazıldı ve commit edildi ([rapor](SINGLE-WRITE-50K-20261129.md)): büyük commit aşama dosyasındaki saklanan baytları çözmeden run'a kopyalıyor (tek sıkıştırma) ve WAL çerçevesi yazmıyor (commit sınırı manifest yayımı; hata dönen commit artık sonradan görünmüyor). Gürültülü oturumda 4 tur: ön plan yazma her turda B'den kısa (medyan 10,4 → 9,7 s), CPU 21,7 → 19,9 s, yükleme + bakım medyanı 14,5 → 13,5 s (Tantivy 12,6); arama/disk/RAM aynı. Sessiz makinede tekrar ölçülmeli. Kalan: aşama dosyasız geliş sıralı yazım.
- Commit dökümü ([ek](SINGLE-WRITE-50K-20261129.md#ek-büyük-commitin-dökümü-cnin-kalanından-önce)): aşama dosyası %6, yazılan indeksi yeniden açma %14–19, kelime sözlüğü yazımı %13. Kullanıcı kararı (30 Kasım): aşamasız yazım yerine önce yeniden açma.
- Yazılan run geri okunmadan açılıyor, commit edildi ([rapor](NO-REOPEN-50K-20261130.md)): kaynağın CRC'si, kaynağın yeniden oynatılması ve indeksin tam CRC'si kalktı (Strict açılış ve kapalı veritabanı açılışı aynen kontrol ediyor). 4 turda her tur kısa: yükleme + bakım medyanı 13,97 → 13,19 s (Tantivy 12,6), CPU 20,7 → 19,2 s; ön plan yazma yalnız −%2. Kalan: dizin ayrıştırma/sayfa hazırlığı (indeksi kurucunun belleğinden açmak).
- Yeni run'ın indeksi kurucunun durumundan ve yazıcıların kendi dosya tanıtıcılarından açılıyor, commit edildi ([rapor](MEMORY-OPEN-50K-20261130.md)): dizin ayrıştırma, MET04 karşılaştırması ve yeni yazılmış dosyanın taze açılışı (bu makinede commit başına ~11 ms, süreç dışı) kalktı. 4 turda her tur kısa: yükleme + bakım medyanı 14,54 → 13,35 s (Tantivy 14,30; oran 0,93), ön plan yazma 10,61 → 9,55 s; CPU, arama, disk, RAM aynı. Sırada: diğer yeni dosyaların (kelime/gram/sıra/mühür) taze açılışları.
- Commit kelime sözlüğünün kayıtları ayrı thread'de, run'ın kaynağı ve indeksiyle aynı anda yazılıyor; run'a bağlayan başlık indeksten sonra. Commit edildi ([rapor](COMMIT-WORDS-THREAD-50K-20261130.md)). Prob: yeni dosyaların açılışları artık küçük; asıl kalem sözlük yazımıydı (commit başına ~18 ms CPU). 4 turda her tur kısa: ön plan yazma medyanı 8,62 → 7,10 s (−%18), yükleme + bakım 12,25 → 11,19 s (Tantivy 12,42 s, oran 0,90). CPU, arama, disk aynı; tepe RAM ~+0,5 MiB. Ölçülmedi: yüklü/tek çekirdekli makine, soğuk cache, eşzamanlı yük, Linux.
- Aşama dosyasına girişler 128 KiB'lık sabit tamponla toplu yazılıyor (belge başına seek + write yerine). Commit edildi ([rapor](STAGE-BATCH-50K-20261130.md)). Prob: büyük commit ~88 ms; giriş 30 ms (yazma 4,9 ms), run yazımı 34 ms (finish_delta 9,5, kaynak 7,5, açma 7,4 ms). Eşli 4 seed'de her eş kısa: giriş aşaması 30,5 → 26,8 ms/commit, ön plan yazma 8,74 → 8,34 s (−%5); RAM artışı yok. 4 turluk tam koşu gürültüde sonuçsuz kaldı (Tantivy 12,0–14,6 s); sakin makinede tekrar edilmeli.
- Kurucunun kayıt ve posting spool'ları 128 KiB'a kadar bellekte; commit'te spool dosyası oluşmuyor. Commit edildi ([rapor](MEMORY-SPOOL-50K-20261130.md)). Eşli 4 seed'de run yazımı her eş kısa (30,0 → 28,5 ms/commit), ön plan yazma 8,15 → 8,05 s (−%1, gürültü düzeyinde), RAM aynı. Kazanç küçük; finish_delta'nın açıklanmayan ~4 ms'si spool'lardan değil (geçici indeks dosyası, yeniden adlandırma, MET04 yan dosyası adayları).
- Run yazımındaki dosya işlemleri problandı; aşama okuma penceresi denendi, eşli 4 seed'de fark yok (run yazımı 24,0 → 24,3 ms), geri alındı ([rapor](STAGE-READ-WINDOW-50K-20261130.md)). Kalan kalemler tek tek ≤ 2 ms. Karar gerektiren: türetilmiş dosyaların (indeks, MET04, kelime sözlüğü) fsync'ini kaldırmak (~2–2,7 ms/commit; çökme sonrası yakalama ve yeniden kurma tasarımı ve testleri gerekir).
- Açılıştan sonraki ilk snapshot yayımı, görünürlük maskelerini bütün anahtarları birleştirerek sıfırdan kurmak yerine yazıcının açılışta kurduğu önbellekten alıyor ([rapor](WRITER-MASKS-OPEN-50K-20261201.md)). Eşli 10 tur, 50k, sıcak: açılış 22,3 → 5,3 ms (Tantivy 4,1), açılış → ilk sonuç 24,8 → 7,8 ms (Tantivy 6,6). Ölçülmedi: soğuk cache, önbellek sınırını aşan çok silmeli veritabanı. Kalan açılış: kaynak kirası (run başına ~0,75 ms), eski dosya taraması (~2 ms). Yazmada ikinci yarı uzaması ölçüldü: seed başına 0,4–0,6 s (~%7).
- Kaynak kirasının yol kontrolü, her üst dizin için iki kez metadata okumak yerine açılan tanıtıcının gerçek yolunu tek çağrıyla karşılaştırıyor; var olan dizinde `create_dir_all` çağrılmıyor ([rapor](OPEN-LEASE-50K-20261201.md)). Eşli 12 tur, 50k, sıcak: açılış 5,44 → 4,14 ms (Tantivy 4,07), açılış → ilk sonuç 8,03 → 6,64 ms (Tantivy 6,54). Kalan, format değişikliği isteyen: MET04 tam CRC'si (~0,55 ms), mühür JSON'u (~0,45 ms); ayrıca eski dosya taraması (~0,58 ms). Ölçülmedi: soğuk cache, UNC, Linux.
- Mühür v3 (ikili gövde, MET04 kök CRC'si): mühürlü açılış MET04'ün tam CRC'sini okumuyor, kökü mühürle kontrol ediyor (sayfalar okunurken kendi CRC'leriyle); açılışta okunan bozulma run'ları strict yeniden açıyor; yazıcının toplaması yayımı bir kez okuyor ([rapor](SEAL-V3-OPEN-50K-20261201.md)). Blok eşli 16+16 açılış, 50k, sıcak: açılış 4,21 → 3,02 ms (Tantivy 4,15), açılış → ilk sonuç 6,79 → 5,41 ms (Tantivy 6,65). Ölçülmedi: soğuk cache, anahtar paylaşan çok run, Linux, commit yoluna etkisi.
- Üç motor yeniden ölçüldü, `c0863c9` ([rapor](THREE-ENGINE-50K-20261201.md)); makine 28 Kasım'dan yavaştı (Tantivy yazma 11,6–15,0 s). Yazma kısmı en kısa (7,25–7,59 s; Tantivy 11,6–14,3, SQLite 10,7–10,8), yükleme + bakım en kısa ya da eşit, önek/kelime ilk sayfa en kısa (önek 28,2 / 37,0 / 65,4 ms, 34/41 sorgu), açılış → ilk sonuç önekte en kısa (5,3 ms). Geride: disk 1,32× Tantivy (169,6 / 128,4 MB), yalnız açılış ve bellek SQLite'ta düşük, büyük belge sonrası bakım ~1 s, varsayılan görünürlük 28 ms. Arama oranının Tantivy'ye göre kötüleşmesi (önek 0,69 → 0,76, kelime 0,69 → 0,86) 2 Aralık'ta ayrıldı ([rapor](SEARCH-REGRESSION-50K-20261202.md)): farkın tamamı 29 Kasım'da kabul edilen LZ4 gövdeleri (`151eef3`). Dört ikili aynı oturumda ölçüldü. İlk sayfa önekte 26,9 / 27,0 / 29,7 / 30,6 ms, kelimede 22,1 / 21,7 / 24,7 / 25,3 ms (28 Kasım / LZ4 öncesi / LZ4 / şimdiki). Tantivy'ye oran ~0,74. Sıkıştırmasız değişken farkı tamamen geri alıyor (26,0 ms), unsafe çözücü almıyor (29,4 ms). Yan bulgu: düzenekte Tantivy de özellik birleşimiyle güvenli çözücüde (~%3 yavaş). **Kullanıcı kararı (2 Aralık):** olduğu gibi kalsın — güvenli LZ4 çözücü, önbellek yok; 29 Kasım takası (disk −60 MB, ilk sayfa ~+0,08 ms/sorgu) geçerli. Üç motor ölçümlerinde Tantivy'nin güvenli çözücüyle koştuğu (~%3) raporlarda belirtilir.
- Sıcak okuyucular Windows'ta eşlenmiş görünümden okuyor ([rapor](MMAP-READS-50K-20261202.md); kullanıcı kararıyla "mmap kullanılmaz" kuralı değişti). Kapsam: kira altındaki belge gövdeleri, kelime sözlüğü ve gram dosyası, MET04 sayfaları; dosya başına 64 okumadan sonra eşleniyor. Aynı oturumda ilk sayfa kelimede 26,4 → 16,4 ms (Tantivy'ye oran 0,76 → 0,48), önekte 28,9 → 19,5 ms (0,73 → 0,50). Tantivy'nin önde olduğu sorgu kelimede 13 → 0, önekte 1 (2 µs). Açılış → ilk sonuç değişmedi (6,27 / 5,88 ms; Tantivy 6,90). Tekrarlı sorgulardan sonra private commit değişmedi (46,2 / 45,6–47,2 MiB, harness dahil), working set +26 MiB (eşlenmiş dosya cache sayfaları; 77 / 50–51 MiB, Tantivy 74,5). **Ölçülmedi:** bellek baskısı altında davranış, soğuk cache, eşzamanlı yük, üç motor ölçümünün tamamı.
- Disk dökümü ([rapor](DISK-BREAKDOWN-50K-20261202.md)): Siftwake 169,6 MB, Tantivy kelime şeması 127,6 MB. Fark +42 MB: gövdeler belge başına LZ4 +16,2 (29 Kasım kararı), gram dosyası +11,9 (Tantivy'nin kelime şemasında alt dize yok), alan posting'leri ve kayıtlar +10,4 (Tantivy şemasında karşılığı yok), kelime sözlüğü +3,5. Run dosyalarını birleştirmek (tasarım D) diski küçültmez (~6 KiB/run); Tantivy 50k'da 58 dosya, Siftwake 19. D için kazanç açılışta ve fsync sayısında, ölçülmedi.
- Açık: noktalamalı terimler belgeler üzerinde doğrulanıyor, tarama (ölçülmedi); disk açığı (Tantivy'nin 1,33 katı); büyük belgelerden sonra bakım ~1 s (Tantivy ~5 ms); görünürlük ~27 ms (SQLite 2,3 ms); eşzamanlı yük, soğuk cache ve Linux ölçülmedi. (Yükleme artık üç motorun en hızlısı, 3 Aralık.)
- Üç motor yeniden ölçüldü, 3 Aralık ([rapor](THREE-ENGINE-50K-20261203.md)); Tantivy kendi lz4_flex ayarıyla. Önek ilk sayfa 19,6 ms (Tantivy 33,4, SQLite 65,8), kelime 16,6 ms (30,0 / 35,2); 40/41 sorguda en hızlı. Yükleme + bakım 10,3–11,8 s (Tantivy 11,9–13,0, SQLite 14,0–14,4). Açılış → ilk sonuç 5,4 ms (6,4 / 5,5).
- 0.2.0 veritabanı 0.3.0 ile ([rapor](UPGRADE-020-50K-20261203.md)): açılıyor ve doğru; SWWRD003 sözlükleri reddediliyor, ilk bakıma kadar arama tarıyor (41 sorgu 25 s → bakımdan sonra 20 ms); 0.2.0 gövdeleri merge'de de sıkıştırılmamış kalıyor. Öneri: göç kodu yok, sürüm notunda yazılı (kullanıcı kararı bekleniyor). 0.2.0, 0.3.0 veritabanını Corrupt ile reddediyor, dosyalara dokunmuyor.
- **Açık (yeni):** 32 MiB belge commit'inde motorun bellek tepesi 38 MiB (0.2.0, 28 Kasım) → 65 MiB (1 ve 3 Aralık); commit daha hızlı (695–709 → 494–587 ms). Kaynağı bulundu ([rapor](LARGE-PEAK-50K-20261203.md)): `ef349c5` (commit anında kelime sözlüğü); kelime iş parçacığına giden metin kopyası ve katlanmış tam kopya. **Düzeltildi (3 Aralık, ölçümlü):** kelime yolu metni 64 KiB'lık parçalarla alıyor; 32 MiB commit'te motor payı 65,3 → 33,3 MiB, 8 MiB'ta 18,1 → 9,6 MiB (0.2.0: 37,8 / 11,9), commit 590–952 → 610–617 ms, 50k yükleme ve disk değişmedi. Eşli, aynı oturum, iki tur.
- Üç motor bellek düzeltmesinden sonra yeniden ölçüldü, aşama aşama RAM ile ([rapor](THREE-ENGINE-RAM-50K-20261203.md)). Önek ilk sayfa 19,4 ms (Tantivy 34,6, SQLite 64,9), kelime 17,1 ms (29,5 / 35,7); 41/41 sorguda en hızlı. RAM (private, MiB): 32 MiB commit motor payı 33,0 (250,3 / 141,5), 8 MiB 9,5 (77,5 / 45,8), matristen sonra 47,5 (53,8 / 49,0), yükleme tepesi 24,7–25,0 (42,5–43,9 / 17,8), boşta 1,1 (1,0 / 0,8). **Açık (yeni, ölçüldü):** büyük belgelerden sonra bakımın tepesi 66,5 MiB (Tantivy ve SQLite 3,5; Tantivy kolunda bu adımda iş yok) — **düzeltildi** ([rapor](MAINTAIN-PEAK-50K-20261203.md)): kaynak mtime sıra önbelleğinin belgeyi tam okuması; `read_fields` ile 66,8–67,2 → 34,8–34,9 MiB, eşli iki tur, süre ve dosyalar aynı. Kalan ~34 MiB açılış, merge, mühürleme ve sıra önbelleğinde belgenin saklanan baytlarının birer tam kopyası; light WAL kolunda 32 MiB payı 96 MiB; yükleme sırasında WS 140 MiB (Tantivy ~70; private 25). Kaynakları ölçülmedi.
- 0.3.0 hazırlandı: sürüm numarası, [sürüm notu](RELEASE-0.3.0.md), [doğrulama](VALIDATION-0.3.0.md), README/PERFORMANCE/ENGINE. Linux derlemesi denenmedi (hedef kurulu değil).
- 0.3.0 yayımlandı (3 Aralık, kullanıcı onayıyla): `main` = `b729e02`, tag `v0.3.0`, [GitHub release](https://github.com/selfishloop/siftwake/releases/tag/v0.3.0). Linux derlemesi denenmedi.
- **Yapıldı 13 Aralık** ([rapor](MAINTAIN-STREAM-50K-20261213.md), 34 → 6,2–6,3 MiB; açılışta tepe yoktu). Eski plan: büyük belgede bakımın ~34 MiB tepesini düşürmek ([rapor](MAINTAIN-PEAK-50K-20261203.md)). Dört yol 32 MiB gövdenin saklanan baytlarını tek parça okuyor: açılış (33 MiB, kaynağı önce bulunacak), merge (ham kopya, CRC için tam okuma), mühürleme (sıkı CRC + UTF-8 kontrolü), sıra önbelleği (alanlar için tam okuma). Plan: gövdeyi 64 KiB parçalarla okuyup CRC'yi akışla hesaplamak; merge oku-CRC-yaz, sıra önbelleği yalnız başlık + alanları çözer, mühürleme CRC ve UTF-8'i akışla doğrular. Disk biçimi değişmez. Her yol için bozulma testi; ölçüm: bakım tepesi, süresi, 50k yükleme. Karşılaştırma notu: bu adımda Tantivy kolu iş yapmıyor; SQLite optimize gövdeye dokunmuyor, checkpoint sayfa sayfa.

25 Kasım — **Kod temizliği başladı** ([plan](CLEANUP-PLAN-20261125.md), [ilerleme](CLEANUP-20261125.md)).
- Adım 1 yapıldı: 5 deney bayrağı, 18 eski bayrak adı ve `rkyv` bağımlılığı silindi (3.005 satır). Varsayılan motorun makine kodu aynı.
- Adım 2 yapıldı: 22 eski örnek ve 259 eski betik silindi (24.175 satır).
- Adım 3 yapıldı: 18 yapı taşı bayrağı `bounded-engine`e katlandı; Cargo bayrakları 22 → 3, test profilleri 5 → 3.
- Adım 4 yapıldı: referans motor silindi (2.003 satır); test profilleri 3 → 2 (varsayılan, C ABI). Kesilme ve süreç sonlandırma testleri geçti.
- Adım 5 yapıldı: tanı bayrakları ve modülleri silindi (2.316 satır); Cargo bayrağı kalmadı.
- Adım 6 yapıldı: `search_into` (sonuç tamponu) ve `query_visibility_pruning` deneyleri silindi.
- **Toplam:** `src` 39.752 → 33.815 satır; Cargo bayrağı 45 → 0; test profili 5 → 2. Her adımda gerileme yok, sayfalar aynı.
- 27 Kasım, başlangıç–son okuma kıyası (`7a89dd8` → `5d2b263`): 16 kollu üç koşuda medyan toplamı 1,014 / 1,001 / 0,975, fark yok, sayfalar aynı. p95 toplamı o gün makine takılmaları yüzünden 0,946–1,101 arasında oynadı.
- **Açık kalan:** başlangıç–son ingest kıyası; makine ölçüm boyunca yavaşladı (aynı ingest 23 → 32 s), sabit hızda tekrar edilmeli. ARCHITECTURE.md sadeleştirmesi ve "opt-in" işaretli ayarlar (`streamed_wal_layer`, light WAL, SEG05 repack) için karar ayrı iş.

25 Kasım — **Uygulandı ve ölçüldü: `Prefix` ve `Word` terimleri sözlükten.**
- Disk biçimi aynı. İki harfli terimler ve noktalamadan sonra başlayan
  kelimeler artık sözlükten kesin bulunuyor.
- **50k, normal:**
  - Varsayılan `Prefix` + `Full` p95 toplamı 183,2 → 82,7 ms.
  - `Substring` 165,1 ms, değişmedi.
  - `Word` 570,7 → 78,6 ms.
  - Sayfalar aynı.
- **En kötü durum:** `Prefix` + `Keys` 440 → 71 ms, RAM 49 → 36 MiB.
- [Rapor](PREFIX-BOUNDARY-50K-20261125.md)
- **Açık kalan:**
  - önek olarak yaygın, kelime olarak nadir terimlerde `Word` (örnek "ol")
    ölçülmedi;
  - tek harfli `Prefix` / `Word` terimleri belge doğrulamasında;
  - sözlük planının sabit maliyeti yaklaşık 0,5 ms ("ve" 1,1 → 1,8 ms).

24 Kasım — **Uygulandı ve ölçüldü: eşleşme biçimi ve metinsiz sonuç.**
- **Yeni sorgu alanları:**
  - `q.matching`: `Prefix` varsayılan, `Word`, `Substring`;
  - `q.hits`: `Full` varsayılan, `Keys`.
- **Sonuç tipi:** `Hit { key, version, document: Option<Document> }`.
- **50k, normal belgeler:** `Substring` + `Full` (eski davranış) 0,979,
  sayfalar aynı. `Prefix` + `Full` +%12, `Prefix` + `Keys` aynı.
- **En kötü durum (büyük belgeler önde):** `Keys` ile 1.349 → 427–458 ms;
  RAM 116 → 49 MiB.
- [Rapor](MATCH-AND-HITS-50K-20261124.md)
- **Açık kalan:**
  - **Akıtarak doğrulama (plan adım 3, yapılmadı):** kalan yaklaşık 270 ms
    ve 31 MiB, sözlüğün kapsamadığı terimlerde büyük belgelerin tamamen
    okunmasından geliyor.
  - ~~İki harfli `Prefix` / `Word` terimleri ve 64 kelime eşiği~~: 25 Kasım
    yapıldı (yukarıda).
  - **Kısaltılmış alıntı (snippet):** ayrı iş.

24 Kasım — **Uygulandı ve ölçüldü: büyük belge desteği (32 MiB).**
- Belge sınırı 256 KiB → **32 MiB** ve her yolda aynı. Sınır aşılınca
  `Invalid` döner; mesaj anahtarı, boyutu ve sınırı söyler; hiçbir şey
  yazılmaz.
- 2 MiB'tan büyük bir belge alan veritabanı manifest sürüm 4 olur; eski
  sürümler onu açılışta reddeder.
- **Normal belgeler, 50k:** bütün kalemler `14a8b5a`'ya göre %5 içinde.
- **32 MiB'lık tek belge:**
  - commit 723 ms, tepe RAM 73 MiB (37 MiB'ı çağıranın belgesi);
  - önbellek kurulumu 2,45 s, tepe 95 MiB.
- **Testler:** beş profilde temiz. Eski sürüm uyumluluğu iki CLI ile
  denendi.
- [Rapor](LARGE-DOCUMENTS-50K-20261124.md)
- **Bu işten açık kalan:**
  - **Büyük belgeler aramayı yavaşlatıyor.** Aday bir belge doğrulanırken
    tamamı okunuyor. En kötü durumda (2, 8 ve 32 MiB'lık belgeler anahtar
    sırasında önde):
    - 41 ilk sayfanın p95 toplamı 156 → 1.330 ms;
    - okuma RAM'i 18 → 116 MiB.

    Yapılacak: büyük belgede doğrulamanın tüm belgeyi okumaması; örneğin
    sözlükte tam kelimesi bulunan terimlerde doğrulamayı atlamak ya da metni
    bloklar halinde akıtarak aramak.
    **Plan, onay bekliyor:** [MATCH-AND-HITS-PLAN-20261124.md](MATCH-AND-HITS-PLAN-20261124.md).
    Bulgu: maliyetin çoğu doğrulamadan değil, sonuç sayfasının tam metni
    okumasından geliyor (38/41 sorguda sabit +45 ms).
  - **Sonuç sayfası belgelerin tam metnini döndürüyor.** Yapılacak: metni
    dönmeyen ya da kısaltılmış sonuç seçeneği.
  - Büyük belgelerle churn, eşzamanlı yazma ve soğuk açılış ölçülmedi.

23 Kasım — **(24 Kasım'da kapandı) ZORUNLU, öncelikli (kullanıcı kararı): büyük belge desteği.**
Tek `commit` akış yolunu kullanıyor ve akış yolu belge başına en çok
**256 KiB** kabul ediyor (`INPUT_ENTRY_LIMIT`, `src/engine/streamed.rs`).
Motorun genel belge sınırı 2 MiB; eski sahipli yol bunu kabul ediyordu.
- 256 KiB yaklaşık 230 bin Türkçe karakter. Uzun PDF raporlar, fon
  izahnameleri ve kitaplar sığmıyor.
- Bu sınır geçici olarak kabul edildi; sonraki işlerde mutlaka kalkacak.
- **Hedef (24 Kasım, kullanıcı kararı): belge başına 32 MiB.**
  - 32 MiB, 64 MiB'lık WAL çerçevesine sığdığı için disk biçimi değişmiyor.
  - Motorun genel 2 MiB metin sınırı da 32 MiB'a çıkacak.
- **Sınır aşılınca:** `Error::Invalid` döner ve commit'in hiçbir parçası
  yazılmaz. Mesaj sınırı ve belgenin boyutunu söyler, örneğin "document
  0042 is 40.1 MiB; the limit is 32 MiB". `commit_chunked`'ta önceki
  parçalar yazılmış kalır, hata onları raporlar.
- Sistem sınırları [ENGINE.md → Limits](ENGINE.md#limits) tablosunda;
  32 MiB gelince orası güncellenecek.
- **Plan, onay bekliyor:** [LARGE-DOCUMENTS-PLAN-20261124.md](LARGE-DOCUMENTS-PLAN-20261124.md).
  Bulgu: dört ayrı sınır var (2 MiB metin, 4 MiB kodlanmış belge — okuma
  tarafında da —, 256 KiB akış girdisi, 4 MiB indeks kabulü). Okuma
  tarafındaki 4 MiB kontrolü yüzünden eski sürümler büyük belgeyi
  okuyamıyor; uyumluluk işareti gerekiyor.
- Yalnız sayıyı artırmak yetmez: akış yolunun yaklaşık 4 MiB tahmini indeks
  kabulü büyük bir belgeyi yine reddeder. Gereken tasarım: büyük belgenin
  bekletilmeden kendi run'ına yazılması gibi ayrı bir yol.
- Doğrulama: 2 MiB'a kadar belgelerle yazma, kesilme ve süreç sonlandırma
  testleri; RAM ve yazma ölçümü.

23 Kasım — **Yapılacak: kod tabanı temizliği (kullanıcı gözlemi).** Önceki
çalışmalardan kalan prototip fonksiyonları, deney özellikleri ve yalnız
ölçüm için yazılmış yollar kodda duruyor.
- Envanter: deney ve teşhis feature'ları, ölçüm dışında kullanılmayan iç
  yollar, eski karşılaştırma script'leri.
- Her biri için karar: sil, `diag`'a taşı ya da tut.
- Kural: ölçüm ve kanıt olmadan silinmez; varsayılan yolların davranışı
  değişmez.

23 Kasım — **Uygulandı ve ölçüldü:** arama dışındaki API yüzeyinin
sadeleştirilmesi.
- **50k, 8 kol, 4 kol medyanı:**
  - açılış, arama ve okuma RAM'i değişmedi;
  - `commit(Vec)` akış yoluna geçti: ingest RAM 79 → 19 MiB, commit p95
    446 → 197 ms;
  - 100 commit toplamı **+%5,2**, %5 kabul sınırını 0,2 puan aşıyor; ingest
    toplamı +%4,1.
- **Testler:** varsayılan 294, sıralamasız 258, SEG06 + sözlük 275,
  bayraksız 121, C ABI 8; hepsinde kalan 0.
- **Açık:**
  - 256 KiB belge sınırı (yukarıdaki zorunlu madde);
  - akış yolunun toplam yazma hızı.
- [Rapor](RUNTIME-API-50K-20261123.md) · [Plan](RUNTIME-API-PLAN-20261123.md)

Plan özeti:
- **Açılış:** 8 fonksiyon (`open`, `open_with_options`, `open_strict`,
  `open_strict_with_options`, `open_deferred`, `open_record_reads`,
  `open_sealed`, `open_for_search`). Hedef: tek `open(dir, options)`,
  doğrulama biçimi (`sealed` / `strict` / `deferred`) `Options` içinde.
  `open_for_search` ayrı bir tip döndürdüğü için ayrıca tasarım istiyor.
- **Bakım:** yaklaşık 14 fonksiyon (`flush`, `compact`, `start_compaction`,
  `poll_compaction`, `wait_for_compaction`, `maintenance_step`,
  `prepare_word_indexes`, `reclaim_obsolete`, `start_revision_reclamation`…).
  Hedef: uygulamaya `poll_maintenance`, `maintain_idle` ve
  `wait_for_derived_indexes` kalsın; diğerleri `diag`'a ya da içeriye insin.
- **Yazma:** `commit` (Vec) ve `commit_streamed` (akış) tek `commit` olabilir.
  `commit_streamed_chunks` bilinçli olarak atomik olmadığı için ayrı kalır.
- **Ayarlar:** açtıktan sonra çağrılan `set_wal_sync`,
  `set_streamed_wal_layer`, `set_derived_indexes`,
  `set_revision_reclamation`, `set_query_visibility_pruning` `Options`'a
  taşınmalı.
- **Teşhis:** `diagnostic_*`, `*_for_diagnostics`, `start_write_profile`,
  `index_memory_layout`, `attach_payload_benchmark`, `acquire_timed` →
  `diag` modülü.
- **Okuyucu:** `snapshot_reader` → `acquire` → `search` / `get` yeterli; ayrı
  iş gerekmiyor.

23 Kasım — **Uygulandı ve ölçüldü:** tek arama fonksiyonu ve bildirilen
sıralama alanları.
- **50k hız kontrolü, 8 kol:** p95 toplamları, yeni/eski oranı:
  - ilk sayfa 1,006;
  - tam sayım 0,958;
  - en yeni 0,995;
  - en küçük 0,968.

  Dördü de %5 içinde. Sonuçlar 8 kolda eskisiyle aynı. Tepe private commit
  17,8 MiB, değişmedi.
- **Testler:**
  - varsayılan 289;
  - sıralamasız 254;
  - SEG06 + sözlük 270;
  - bayraksız 116;
  - C ABI 8.

  Hepsinde kalan 0. Clippy her profilde temiz.
- [Rapor](SEARCH-API-50K-20261123.md)

Değişiklikler:
- `search(&q)` + `q.sort` (`Key` / `Field`) + `q.count` (`Fast` / `Exact`).
- Kalkanlar:
  - `search_first*`, `search_recent*`, `search_sorted*`;
  - gizli alan kaydı;
  - `Options::mtime_order`.
- Önbelleği kurulacak alanlar `Options::sorted_fields` ile açılışta
  bildirilir. Varsayılan `["mtime"]`.
- Listede olmayan alana göre sıralama `Invalid` döner.
- `Count` varsayılanı `Fast`; alan sınırı 8.
- Disk formatı değişmiyor. BM25 bundan sonra `Sort::Relevance` olarak gelecek.
- **Eskiden kalan açıklar:**
  - `zx` gibi kısa terimler;
  - ondalıklı alanlar;
  - C ABI'de sıralı arama;
  - disk 300,85 MB (Tantivy 137,8 MB);
  - açılış 24 ms (Tantivy 3,8 ms);
  - churn, eşzamanlı yük ve soğuk açılış ölçülmedi.

[Plan](SEARCH-API-PLAN-20261123.md)

22 Kasım — `search_sorted(&q, field, Asc|Desc)` ve otomatik SWSRT001 alan
önbelleği (en çok 8 alan, `drop_sorted_field`). 50k, `size` alanı, 8 kol:
- önbellekle tur 13.450 → 1.580 ms (8,5×), sık kelimelerde 25–370×; azalan
  36/41, artan 37/41 vaka hızlı;
- önbellek 0,6 MB; sonuçlar 8 kolda aynı.

Testler dört profilde temiz. Açık:
- `zx` önbellekle yavaş (323 → 760 ms);
- ondalık değerler (2. sürüm);
- C ABI;
- BM25 tasarımı.

[Rapor](SORTED-FIELDS-50K-20261122.md)

22 Kasım — mtime sıralama önbelleği açılış seçeneği oldu (`Options::mtime_order`).
Aşağıdaki ölçümden sonra kullanıcı kararıyla varsayılanı `true`. Kapatmak için
`mtime_order: false`. `Options::with_delta_limits` eklendi.

`search_recent` ölçümü, 50k, 8 kol:
- önbellekle tur 4.976 → 594 ms (8,4×), sık kelimelerde 25–400×, 39/41 vaka
  hızlı, sonuçlar aynı;
- maliyet 0,60 MB ve ~0,5 s kurulum; ek diskin %99'u sözlüğün;
- `zx` önbellekle yavaş (232 → 491 ms).

Açık: `zx` gibi kısa terimler; C ABI'de `search_recent` karşılığı 5 Aralık'ta eklendi (`SW_ORDER_MTIME_DESC`).
[Rapor](RECENT-ORDER-50K-20261122.md)

21 Kasım — Tantivy kıyası, yeni varsayılan profil (SEG06 + sözlük + sıralama +
mühürlü açılış):

| Ölçüm | FDB | Tantivy |
| --- | ---: | ---: |
| Sorgu p95, FDB'nin hızlı olduğu vaka | ilk sayfa 40/41, exact 41/41 | — |
| 82 sorguluk tur | 1,35 s | 16,8 s |
| Ingest tepe private commit | 18,5–19,5 MiB | ~38 MiB |
| Ingest + bakım | 20,3–20,5 s | 14,3–15,0 s |
| Disk | 300,85 MB | 137,8 MB |
| Açılış | 24 ms | 3,8 ms |

Açık işler:
- disk (sözlük ~71 MB ekliyor, kaynak sıkıştırmasız);
- bakım + sözlük kurulum süresi;
- açılış;
- kısa terimler (`ve`/`if`/`id` exact, `zx`);
- Tantivy'nin Windows OS 5 hatası (10 seed'in 2'si tamamlandı).

[Rapor](TANTIVY-COMPARISON-50K-20261121.md)

21 Kasım — Kapandı:
- `seals_of_merged_runs_are_reclaimed` testi kararlı;
- `--no-default-features` derleniyor ve Clippy'de temiz;
- küçük indeksi kaynaktan yeniden kurmak 155 → 15 ms (yeniden açılan spill
  dosyası bekletiyordu).

Dört profilde paket temiz. [Not](TEST-BUILD-REBUILD-FIXES-20261121.md)

21 Kasım — SEG06 varsayılan (kullanıcı onayı). 8 kol, bayraksız SEG05'e
karşı: disk −%26 (indeks −%59), yazma/CPU/commit p95/RAM aynı, toplam ingest
+%1,4 (tek yavaş koldan). 41 sorgu p95 ilk sayfa +%1,2, exact +%1,5, eşik
aşan vaka 0, sonuçlar aynı. Nadir AND ve bazı exact vakaları +%5–9 (uzun
liste çözme). Açık:
- exact okuma bedeli;
- `--no-default-features` derlemesi önceden de bozuk (`BACKGROUND_LANE`,
  `wal_delta`);
- `seals_of_merged_runs_are_reclaimed` aralıklı kalıyor;
- küçük indeksi yeniden kurmak ~150 ms;
- geri dönüş eski bir yayımlanmış sürümle denenmedi.

[Rapor](COMPRESSED-POSTINGS-DEFAULT-50K-20261121.md)

21 Kasım — SEG06 testleri: karışık sürüm (SEG05 run'ları + SEG06 run'ları,
compact ve `maintain_idle` merge, sonuç SEG06), kesilmiş/bit'i değişmiş SEG06
önbelleği (strict yeniden kuruyor, mühürlü açılış doğru sonuç veya `Corrupt`),
CRC'si geçerli bozuk posting (panik yok, yanlış pozitif yok), bayraksız
derlemenin SEG06 önbelleğini kaynaktan yeniden kurması. Hepsi geçti. Sürüm ve
geri dönüş önerisi onay bekliyor. Yan bulgu: küçük indeksi yeniden kurmak
~150 ms (SEG05'te de); incelenmedi. [Not](COMPRESSED-POSTINGS-TESTS-20261121.md)

21 Kasım — SEG05 ve blok yazımlı SEG06, aynı commit, 8 kol 50k ingest: SEG06
toplam −%1,8, CPU −%2,3, commit p95 ve OS tepe RAM aynı, disk −%26. İlk
ölçümdeki +%6 ingest bedeli bu koşuda yok (makine o koşuda yavaştı; ayrılmadı).
Nadir AND +%4,7. Varsayılan için açık: karışık sürüm ingest/merge, SEG06
kesme/bozulma/süreç sonlandırma testleri, sürüm ve geri dönüş planı onayı.
[Rapor](COMPRESSED-POSTINGS-SEG05-VS-BLOCKWRITE-50K-20261121.md)

21 Kasım — SEG06 kodlayıcı blok başına tek yazım: 8 kol, eski/yeni SEG06.
İndeks baytları aynı; ingest −%2,6, CPU −%3,2 (SEG05'e kalan +%10 CPU farkının
~dörtte biri geri geldi), OS tepe RAM aynı. Açık: SEG05 ile aynı koşuda kalan
fark, karışık sürüm testleri, varsayılan kararı. Ayrıca
`seals_of_merged_runs_are_reclaimed` testi varsayılan profilde de aralıklı
kalıyor (ilk koşu geçiyor, sonrakiler kalıyor; `maintain_idle` grup
bulmuyor) — incelenmeli. [Rapor](COMPRESSED-POSTINGS-BLOCKWRITE-50K-20261121.md)

21 Kasım — SEG06 8 kol + 41 sorgu: disk 308,3 → 229,5 MB (indeks −%59),
sorgu p95 toplamı ilk sayfa +%0,8, exact +%3, 1,2× üstü yavaş vaka 0,
sonuçlar aynı. Ingest +%6 (CPU +%10, p50 +22 ms), RAM +0,3 MiB. Kodlayıcıda
toplu yazım, karışık sürüm testleri ve varsayılan kararı açık.
[Rapor](COMPRESSED-POSTINGS-ABBA-50K-20261121.md)

21 Kasım — SEG06, 2. aşama: bayrak açıkken yeni run'lar sıkıştırılmış posting
yazıyor, tüm okuma yolları ve merge SEG05/SEG06 okuyor. 50k tek koşu: disk
308,3 → 229,5 MB, indeks 133,3 → 54,5 MB. Blok önbelleğiyle nadir AND SEG05'in
%5 üstünde (önbelleksiz 2×). Ingest ve p95'te küçük artış olabilir: 8 kollu
ölçüm, 41 sorgu p95 ve karışık sürüm testleri açık. [Not](COMPRESSED-POSTINGS-STAGE2-20261121.md)

21 Kasım — Sıkıştırılmış posting (SEG06), 1. aşama: yalnız kodlayıcı,
opt-in. 40 run'lık slotta posting'ler indeksin %81'i; 190,0 → 52,9 MB
(−%72), indeks tahmini 235 → ~98 MB. Tam çözme 3,5 ns/id (ham 2,1), konumla
tek id 72 ns. Kurucu/okuma yolları, merge, mühür sürümü ve ölçüm açık.
[Not](COMPRESSED-POSTINGS-STAGE1-20261121.md)

21 Kasım — Sözlük/sıralama `maintain_idle` döndükten sonra arka planda,
mühürlü yeniden açılışla. 50k 8 kol: `maintain_idle` 10,9 → 5,0 s; kapanış
0 → 4,8 s; bekleme ölçümünde bakım + sözlük 10,6 → 10,5 s, CPU ve tepe
bellek aynı (~20 MiB). Merge'de sözlük birleştirme ve gruplu sıralayıcı
denendi, geri alındı. Arka plan sırasındaki arama süresi ölçülmedi. [Rapor](DERIVED-BACKGROUND-50K-20261121.md)

21 Kasım — Sözlük + sıralama açıkken 50k ingest (8 kol, aynı commit).
Yazma ve commit gecikmesi aynı; bakım 4,9 → 10,5 s, CPU +14,4 s, RAM
+1,9 MiB, disk +78,6 MB. Nadir AND 106 → 7,9 ms. Sözlük kurulumu artık en
büyük ingest maliyeti; sözlük diski ve varsayılan kararı açık.
[Rapor](DERIVED-INGEST-50K-20261121.md)

21 Kasım — `maintain_idle` canlı run'ları kendi strict doğrulamasından sonra
mühürlüyor. 50k 8 kol: ingest sonrası ilk açılış 346 → 9,2 ms, bakım aynı
(3,58 → 3,56 s), disk +0,6 MB, ilk sayfa +0,9 ms. `poll_maintenance` ile
mühür, soğuk açılış ve 39 run'da kalan 176 ms açık.
[Rapor](MAINTENANCE-SEAL-50K-20261121.md)

21 Kasım — Ingest sırasında sorgu (tek okuyucu, 8 kol). Sınır 20'de run en
çok 14'e çıktı; `olduğu` p95 4,0 ms ve nadir AND p95 80 ms iki sınırda aynı.
Sınır 20 korunuyor (commit max 595 → 375 ms). Nadir AND ingest boyunca
~15 → ~80 ms büyüyor. 4R, churn ve sözlüklü nadir AND açık.
[Rapor](QUERY-DURING-INGEST-50K-20261121.md)

21 Kasım — Merge posting okuma penceresi (giriş başına 64 KiB). 50k 8 kol:
toplam ingest 21,6 → 16,9 s, bakım 7,3 → 3,6 s, commit max 632 → 277 ms,
p95 178 → 151 ms, RAM aynı, çıktı bayt bayt aynı. Ingest sırasında sorgu,
türetilmiş önbellekli ingest, churn, 4R ve soğuk cache açık.
[Rapor](MERGE-WINDOW-50K-20261121.md)

21 Kasım — Kurucu gramları paketli u64 anahtarla. 50k 8 kol: toplam 32,4 →
28,8 s, CPU 44,2 → 36,5 s, p50 242 → 179 ms, RAM aynı. Commit max
399 → 923 ms (merge beklemesi; sınır 24 çözmedi). Merge iş hacmi, bakım
9,3 s ve ingest sırasında sorgu açık. [Rapor](PACKED-GRAM-KEYS-50K-20261121.md)

21 Kasım — Kurucu gramları hash'li parçalarda, run sınırı 20. 50k 8 kol:
toplam ingest 34,4 → 31,6 s, CPU 48,4 → 43,2 s, commit p95 312 → 267 ms,
max 604 → 375 ms, RAM aynı. Bakım +1,4 s. Ingest sırasında 20 run'da sorgu
süresi, gram çıkarma (4,6 s) ve bakım açık.
[Rapor](POSTING-INSERT-50K-20261121.md)

21 Kasım — Commit max. Arka plan kurucusu 4 MiB ayırıyor, run sınırı 16.
50k 8 kol: commit max 1.414 → 501 ms, p95 635 → 338 ms, toplam ingest
43,2 → 36,2 s (4/4 çift), RAM aynı. Bakım +1,0 s, CPU +2,3 s. Ingest
sırasında 16 run'da sorgu süresi ve paylaşılan bütçe havuzlu iki test
izolasyonu açık. [Rapor](COMMIT-MAX-50K-20261121.md)

21 Kasım — Mühürlü açılış varsayılan (`Database::open`, SWSEAL01); tam
doğrulama `Database::open_strict` / CLI `--strict`. Varsayılan açılış eski
nesilleri geri kazanmıyor.
Sıcak açılış + ilk sayfa: 3 run 192,3 → 43,3 ms, 39 run 450,7 → 189,5 ms,
sonuçlar aynı. İlk sayfa 1–5 ms yavaş. Bloklar okundukça doğrulanıyor;
bozuk kaynak açılışta değil okumada `Corrupt` veriyor. İlk mühürlü açılış
strict yapılıp mühür yazıyor (39 run 950 ms). Mühürün bakımda üretilmesi,
39 run'da kalan 176 ms, soğuk açılış, RAM ve 4R açık.
[Rapor](SEALED-OPEN-20261121.md)

21 Kasım — Büyük akışlı commit'ler merge'i beklemiyor, yazıcı ve bakım ayrı
yuvalarda. 50k ingest toplam 36,9–38,5 → 34,3–34,9 s, commit p95 961–978 →
463–483 ms, tepe RAM aynı (16,4–17,1 MiB). Commit max ~1 s, seri posting
ekleme, run yazımı ve yazım sonrası yeniden açma açık. Paralel gram çıkarma
denendi, kazanç yok. Yeni yazılan run'ın indeksi artık ikinci kez açılmıyor:
8 kollu ölçümde toplam ingest medyanı −%6,7, yazma −%8,4, p95 724 → 675 ms,
RAM aynı. MET04'ün kurucuda üretilmesi açık. [Rapor](INGEST-LANES-50K-20261121.md)

20 Kasım — Sözlük ve mtime sütunu bakımda kendiliğinden üretiliyor (opt-in).
50k akışlı ingest: commit gecikmesi aynı, bakım 6,5 s → 11,0 s (sınırlı
kurucunun ilk hali +16 s'ti; birleştirme, gram tekilleştirme, tek okuma geçişi
ve paralel run ile +4,5 s). Tepe private commit 15,9–16,3 → 19,6–20,6 MiB,
disk 307,7 → 386,3 MB, nadir AND ilk 50 90–92 → 6,1–7,6 ms. Çıktı bayt bayt
aynı. Kalan bakım süresi ve yazma sırasında üretim açık.
[Rapor](DERIVED-INGEST-50K-20261120.md)

20 Kasım — Motor içi mtime sıralaması (opt-in, SWORD001, `search_recent`).
C ABI realistic slotunda (11 run, 50k) sırasız, sıralı N50 ve N200 özetleri
dört kolda aynı. Sıralı N50/N200 30 ms kapısında 40/41; `kendisine çıkacağını`
N50 4,44 ms. İstisna 2 harfli `zx` (377,65 ms, sırasız 99,12). Sıralı N50,
31/41 sorguda bugünkü sırasız ilk sayfadan hızlı; 1,2× üstü 6 yavaş, `zx`
dışında en çok 8,88 ms. Anahtar değişmedi, güncelleme tek `put`. Sütun
0,71 MB, sözlük 98,92 MB. Kısa terim, flush/merge üretimi, ABI v2, 4R ve
soğuk cache açık. [Rapor](MTIME-ORDER-ABI-50K-20261120.md)

20 Kasım — Kelime sözlüğü (opt-in, SWWRD002). 39 run'lı 50k slotta 41/41
sonuç eşit, nadir AND ilk 50 p95 76,92 → 14,77 ms, 30 ms kapısı bu slotta
GEÇTİ. Kesişen aday kelime eşiği ve sınır tablosuyla ilk sayfa 37/41, exact
40/41 daha hızlı. 1,2× üstü tek gerileme `ölümü` 7,21 → 9,23 ms. Gram hacmi
kuralı reddedildi. Sözlük diski 183,98 MB. Varsayılan değişmedi. Disk,
flush/merge üretimi, 4R ve soğuk cache açık.
[Rapor](WORD-DICTIONARY-50K-20261120.md)

20 Kasım — Kelime sözlüğü aday yolu offline sayımı. İlk 50k'da 41/41 sorgu
kaba kuvvetle birebir aynı. Trigram yolu 37 sorguda 94.139 yanlış aday
üretiyor; `kendisine çıkacağını` 2.519 aday / 17 gerçek. Kelime yolu bu
sorguda gövde doğrulamasını 17 belgeye indirir. Kısa yaygın terimler mevcut
yolda kalmalı. Ham posting 0,82×, kodlanmış disk ve motor p95 ölçülmedi.
Motor prototipi onay bekliyor. [Sayım](OFFLINE-WORD-DICTIONARY-50K-20261120.md)

20 Kasım — [C ABI 50k disk ölçümünde](C-ABI-DISK-50K-20261120.md) %20 stres
kolunda 17/30, %5 gerçekçi kolda 19/30 tur sonu ≤1,3×. 30. tur oranları
sırasıyla 1,5139× ve 1,2473×. Son 10 turun maksimumları 1,5139× ve
1,3690×, iki doğrusal eğim de yukarı. İki kol da 50.000 belgeyle yeniden
açılışta anahtar ve metadata doğrulamasını tamamladı. 1,3× hesabının hangi
uygulamasının bağlayıcı olduğuna kullanıcı karar verecek.

19 Kasım — C ABI v1, kullanıcının son kararıyla düz hex16 anahtarlı ilk sayfa
sunuyor. İstemci mtime sıralaması, varsayılan N50 ve hit layout sözleşmesi
[ABI raporunda](C-ABI-STAGE2-20261119.md). Frunner entegrasyonu ayrı iş.

19 Kasım — Sıralama yazma adımında ters-mtime + stable ID eşlemesi için
olay görünürlüğü 24/24 ve tam reopen oracle geçti. 30. tur retained disk
1,774×, en yüksek tur 1,827×, 1,3× kapısı KALDI. Düz ikiz son 1,252×,
en yüksek 1,588×. N50/N200 nadir sorgu 30 ms kapısında kaldı. ABI ve
adım 3–5 onay bekliyor. [Yazma deneyi](FRUNNER-RANKING-WRITE-50K-20261119.md)

19 Kasım — Eski 39 run (10 B sayısal anahtar) ve temiz 3 run (33 B ters mtime)
karşılaştırıldı. ThinLTO ve CGU1 farkı dar sorguyu hızlandırdı. N50 ve N200
her iki slotta 30 ms nadir/dar kapısında kaldı. 31 Ekim eşzamanlı kapısı
bu salt okuma kontrolünde ölçülmedi. [Ek kontrol](FRUNNER-RANKING-CONTROL-50K-20261119.md)

19 Kasım — Kullanıcı Frunner sıralamasını motorda istedi. Temiz 50k'da
ters mtime anahtarı ve 200'lük puanlı pencere oracle'ı geçti. 30 ms sorgu
kapısı üç kolda da KALDI. Nadir AND sorgusunda ters-mtime hibrit p95
128,90 ms. Atomik ID eşlemesi, churn ve kalıcı sıralama tasarımının seçimi
açık. ABI Aşama 2 bekliyor. [Tasarım ve kanıt](FRUNNER-RANKING-DESIGN-50K-20261119.md)

18 Kasım — C ABI Aşama 1 tasarımı ve mevcut 50k CLI okuma tanısı yazıldı.
Native mtime top-k motorda yok ve p95'i ölçülmedi. V2 için global sıralama
veya anahtar penceresi kararı, gerçek ABI ölçümleri ve §10 kabulü açık.
[Tasarım ve ham kanıt](C-ABI-STAGE1-20261118.md)

17 Kasım — Paket, Rust crate, CLI ve Python istemcisi Siftwake olarak
yeniden adlandırıldı. README'de Siftwake/SQLite/Tantivy yan yana
özet ve 41 sorgunun p95 tablosu bulunur. SQLite sütunu aynı 50k korpusun
29 Ekim oturumundan, diğer iki sütun 16 Kasım eşleştirmesinden gelir.
Ayrıntılı raporlar ve açık performans maddeleri kaynak belgelerde izlenir.
Yeniden adlandırma sonrası 239 test, format/Clippy, yeni release CLI ve
üç karşılaştırma/ölçüm paketi derleme kontrolleri geçti.

17 Kasım — Siftwake kurumsal kimliği ve `0.1.5-preview` yayın
belgeleri hazırlandı. Yeni README, Rust başlangıç/API, CLI, güncel motor
sözleşmeleri, performans özeti, marka kılavuzu ve sürüm eşlemesi eklendi.
Önceki README geliştirme arşivinde korundu. Eski sürüm adları raporların
tarihsel bağlamında kalır. Yerel sürüm etiketleri kullanıcı kararıyla
yeniden numaralanır. Yazma/bakım, arama, RAM/disk ve eşzamanlı yükteki
açık performans maddeleri izlenmeye devam eder.
[Belgeler](README.md) · [Marka](BRAND.md) · [Sürümler](VERSIONING.md)

16 Kasım — FDB ve Tantivy 0.27.0, ilk 50k Türkçe belge üzerinde iki
dengeli blok. FDB ilk 50'de 39/41, exact 40/41 daha düşük p95.
Tantivy'nin başarılı kollarında ingest 16,44–16,79 s ve disk
137,82 MB, FDB 39,61–46,43 s ve 300,84 MB. Tantivy sıcak ilk
sonuçta önde, FDB indeksleme private commit tepesinde düşük.
Tantivy tarafında dört seed kesintisi ve bir OS 5 güncelleme
kesintisi kayıtta. Başarılı kollar 50k payload/41 sorgu oracle'ını
geçti. Gerçek soğuk ve sürekli churn bu koşuda ölçülmedi.
[Karşılaştırma ve ham kanıt](TANTIVY-COMPARISON-50K-20261116.md)

### Tantivy kıyasından kalan yapılacaklar

- [ ] **Tekli güncelleme.** İlk iş, güncel FDB'de küçük WAL katmanı
  kapalı/açık eşleştirmesi. İlk 50k üzerinde rapordaki aynı 24
  dosya güncellemesi ve gövde boyutlarıyla commit, görünüm yayımı
  ve ilk doğru sonuç sürelerini ayır. p95 143 ms (FDB varsayılan)
  ve 81 ms (Tantivy, başarılı örnekler) taban. WAL açık kolda
  foreground flush/merge beklemesi, dirty reopen ve sürekli yazmada
  reclaim/disk ilerlemesini izle. Başarısız deneme ve tekrar süresini
  da kaydet. [Küçük WAL karar tablosu](BLOCK4-DECISIONS-20261104.md)
- [ ] **İlk indeksleme.** 39,6–46,4 sn (FDB) ve 16,4–16,8 sn
  (Tantivy, başarılı koşular) taban. Aynı 100×500 akışlı yükte
  normalleştirme/trigram, posting üretimi, kaynak ve indeks yazımı,
  WAL ve son bakım/bütünlük kontrolü sürelerini ayrı ölç. Profilde
  baskın çıkarsa önce posting işini sınırlı tamponla azaltmayı dene.
  Önceki 4.096 terimli adayın join kazancı ve commit uçlarındaki
  gerilemeler karşılaştırmada kalsın. [Posting üretimi profili](WAL-PREFIX-POSTING-BUILDER-50K-20261115.md)
- [ ] **Disk.** Temiz 50k tabanı 300,8 MB (FDB) ve 137,8 MB
  (Tantivy). FDB'de kaynak payload, içerik indeksi, fields/links
  indeksleri ve WAL payını çıkar. Tantivy'nin LZ4 sıkıştırması ve
  fields/links için saklama sözleşmesi ayrı değişkenler. En büyük paya
  göre Frunner için yalnız içerik indeksleme profili veya blok
  sıkıştırması tasarla. Disk kazancını okuma CPU'su, ilk sayfa p95'i,
  ingest RAM'i ve churn sonrası retained disk ile birlikte ölç. Kalıcı
  biçim etkisi varsa sürüm ve uyumluluk planını önce onaya sun.
- [ ] **Açılıştan ilk sonuç.** Sıcak p95 218 ms (FDB strict) ve
  12,4 ms (Tantivy normal). Tantivy tam checksum kontrolünün maliyetini
  ayrı ölç, FDB'de açılış/ilk doğru sonuç/tam doğrulamayı temiz ve
  churn görmüş yerleşimde ayır. Sonraki tasarım adayı olarak aynı
  run üzerinde tespit edilen mükerrer doğrulama okumalarını birleştirme veya
  mevcut arka plan açılışında doğrulama durumunu açıkça yayımlama
  değerlendirilebilir. Kazancı doğrulanmış ilk sonuçla ölç. Gerçek
  soğuk ölçümü ayrı koşu olarak kaydet. [Strict-open aşamaları](STRICT-OPEN-REMAINING-PHASES-20261109.md)
- [ ] **Boşta RAM.** Temiz private commit 2,37 MiB (FDB) ve 1,10 MiB
  (Tantivy). Daha düşük öncelikle okuyucu hazır, ilk arama sonrası ve
  temiz boşta haritalanan sayfalar, private commit ve working set'i
  ayır. Baskın tahsis doğrulanırsa cache veya scratch başlatmasını
  ertelemenin ilk arama ve sıcak p95 maliyetini ölç. [Motor-only RAM ölçümü](RECLAIM-MOTOR-ONLY-RAM-50K-20261114.md)

Sonraki adaylarda aynı korpus, dengeli sıra ve 41 sorgu oracle'ı
kullanılır. FDB'nin ilk 50'de 39/41 ve exact'te 40/41 p95 üstünlüğü ile
17,9 MiB ingest private commit tabanı korunacak ölçümler. Yazma ve bakım
adaylarında 100'lük commit uçları, kesintisiz churn'de disk, tam
revizyon yeniden yazımında motor-only RAM ve eşzamanlı okuma/yazma
ayrı izlenir.
Mevcut eşikler, varsayılanlar ve onay kuralları geçerli.

15 Kasım — Gerçek soğuk 50k karşılaştırması, SQLite→FDB ve FDB→SQLite
tamamlandı. İşlemci override'ı olmadan güncel FDB strict-open,
39 run. Açılıştan ilk sonuca FDB 885–909 ms, SQLite 6.663–6.696 ms.
Sıcak karşılıkları FDB 627–640 ms, SQLite 297–339 ms. Dört soğuk
iz geçerli, birleşik kayıp 0, collector bazı ölçülemedi. SQLite
süresi için kapı uygulanmadı. Q30 yakınsamasının sayısal kararı ve
başka sorgu/yerleşimler açık. 50k/41 oracle, kill/reopen ve eski FDB
okuyucu geçti. [İki soğuk çift ve zaman ayrımı](COLD-OPEN-PAIRED-50K-20261115.md)

15 Kasım — Prefix kurulunca kısa WAL yoluna yeniden giriş adayı
43/43 grubun senkron delta flush'ını önledi. Kısa çiftlerde p99
%25,2/%32,0 düştü, p95 5,66×/3,93× oldu. Kesintisiz 30 turda kontrol
disk kapısını 30/30 geçti, aday 4/30 (**KALDI**, tepe tur sonu 1,835×).
Son tur farkının %96'sı canlı manifest dosyalarında, revizyon yayımı
226→93. Aday geçici kopyada, üretim ayarları aynı. Oracle/CRC/kill/
eski okuyucu ve tam paket geçti. Prefix çalışma bütçesi, reclaim
ilerlemesi, geniş arama ve motor-only RAM açık.
[Yeniden giriş ve kesintisiz disk raporu](WAL-PREFIX-READMISSION-50K-20261115.md)

15 Kasım — WAL prefix indeks profilinde posting ekleme %57,5,
trigram çıkarma %29,0, gövde normalleştirme %3,5. Geçici, 4.096
terimle sınırlı posting adayı iki çiftte de prefix join toplamını
%14,9/%58,8 ve commit p99'u %15,8/%4,2 düşürdü. >1 s adetleri
7→4 ve 6→5. Commit max iki çiftte arttı, p95 ikinci çiftte %21,4
arttı. Aday geçici kopyada. 50k/41 oracle, kill/reopen ve eski
okuyucu 5/5, tam test paketi geçti. Foreground delta flush ve normal
merge uçları, geniş arama, motor-only RAM ve uzun disk kapıları ayrı açık.
[İki çift, aşamalar ve ham sonuçlar](WAL-PREFIX-POSTING-BUILDER-50K-20261115.md)

14 Kasım — Üç tur, 300 akışlı commit. 12 uzun yolun tek tetikleyicisi
2.048 anahtar sınırı. Sekiz beklemeli prefix işçisinde ilk geçişin
%95,2'si indeks oluşturma çağrısında, %4,8'i WAL satırı edinme ve
doğrulamada. Join toplamında ilk geçiş %42,5, sonraki indeks hazırlığı
%48,4. En uzun commit'te 1,27 s normal merge join; 100'lük kuyruk ve
foreground flush açık. 50k/41 oracle, kill/reopen, eski okuyucu ve tam test
paketi geçti. Ölçüm disk bütçesi içindeydi, ardından debug test çıktıları
geçici derleme tavanını aştı. Üretim kodu ve varsayılanlar aynı.
[İlk geçiş profili ve ham tablolar](WAL-PREFIX-FIRST-PASS-50K-20261114.md)

14 Kasım — WAL prefix beklemesinin çevrimdışı tanısı. Profilli kontroldeki
97 belirgin beklemenin yeniden kurulabilen 86'sında 2.000 + 100 anahtar
2.048 sınırını aştı. Kalan 11 tetikleyici bilinmiyor. 40,57 s beklemenin
%53,8'i kaynak yazımı öncesi, %36,1'i indeks hazırlığında. İlk WAL
doğrulaması ile gram/posting hazırlığının ayrı maliyeti ve 100'lük
commit uçları açık. Mevcut motor ve slotlar üzerinde yeni koşu yapılmadı.
[Sequence eşlemesi ve tanı](WAL-PREFIX-WAIT-DIAGNOSIS-50K-20261114.md)

14 Kasım — Geçici merge erteleme adayı, delta flush sonrası join'i
sıfırladı. Profilsiz p99 1.289 → 1.055 ms, profilli p99
1.318 → 1.328 ms. Profilli toplam normal merge join 8,68 → 9,97 s.
50k oracle/kill/eski okuyucu ve 30/30 disk kapısı geçti (1,2974×).
24/24 olay ≤1 s, rewrite örtüşmesi yok. Sürücü burada durdu, motor-only
RAM ölçülmedi. Aday geçici derlemede. İlk drain ve WAL prefix açık.
[Aday raporu](NORMAL-MERGE-DEFER-50K-20261114.md)

14 Kasım — WAL prefix doğruluk düzeltmesi ve model testi `ddb263b` ile
commit edildi. İki profilli 50k kolda 100 uzun commit'in tamamı akışlı
uzun yoldaydı. Beşinde delta flush yeni normal merge başlatıp hemen
bekledi, toplam 4,23 s. İlk aday yalnız bu işi ACK sonrasına ertelemek.
İlk drain, WAL prefix ve bütçe beklemeleri açık.
[Kod incelemesi ve deney tasarımı](NORMAL-MERGE-WAIT-DESIGN-50K-20261114.md)

14 Kasım — Maske düzeltmesi sonrası tekrarlar tamamlandı. Olay görünürlüğü
24/24 ≤1 s, p95 84,34 → 110,47 ms, başlangıç 52 → 63 run. Kesintisiz
disk 30/30 ≤1,3×, en yüksek 1,285×. Orijinal 120 s pin tekrarında
1,075×, eski WAL temizliği ve canlı yazıcıda 41 exact sorgu **GEÇTİ**.
Kill/reopen ve eski okuyucu tüm ölçüm kollarında geçti. Pin sırasında
revizyon rewrite yayımı 0. ABBA'daki 3,11 s uçta normal merge join
1,89 s. Düzeltmenin bağımsız süre maliyeti ayrıştırılmadı.
FDB slotu ready, 10k sequence 41. 100'lük uçlar ve geniş taramalar açık.
[Önce/sonra raporu](WAL-PREFIX-FOLLOWUP-20261114.md)

14 Kasım — 16 tohumlu prefix/merge/reclaim/GC oracle'ı **GEÇTİ**.
Maske reset'i çıkarılan geçici derleme, yalnız eski revizyonla eşleşen
sorguda sessiz yanlış sonucu yakaladı (exact toplam 1, model 0).
Performans ve orijinal pin tekrarları yukarıdaki ayrı raporda.
[Model testi ve ham kanıt](WAL-PREFIX-PUBLICATION-ORACLE-20261114.md)

14 Kasım — WAL prefix yayımından sonra yazıcının eski run maskelerini
kullanması küçük testte aynı `checked page slot mismatch` hatasını verdi.
Yayımda yazıcının maskesi geçersiz kılındı. Eski snapshot, 10k GET/version,
41 exact/seri capped/melez capped, process-kill/strict reopen ve
dondurulmuş okuyucu **GEÇTİ**. FDB slotu `ready`, sequence 41.
120 s disk/pin testi tekrarlanmadı. Toplu yazma uçları ve geniş taramalar
açık. [Düzeltme ve kanıt](WAL-PREFIX-VISIBILITY-10K-20261114.md)

14 Kasım — 10k / 120 s uzun snapshot tanısında disk örnekleri
≤2× (1,075×), eski snapshot digest ve pinli eski WAL temizliği
başarılı. Revizyon rewrite yayımı 0. Yeni 10k GET/version geçti,
ilk exact sorguda `checked page slot mismatch` ile **doğruluk
KALDI**. Deney sequence 40'ta durdu. Kill/reopen ve eski
okuyucu bu deneyde çalıştırılmadı. [Yarım rapor](RECLAIM-LONG-SNAPSHOT-10K-20261114.md)

14 Kasım — 0.4.0 motor-only RAM **GEÇTİ**, varsayılan ingest
15,49–16,36 MiB ve temiz idle 2,20–2,26 MiB. Planlama ölçüldü,
aktif rewrite tepesi doğrulanamadı. 4/4 kill/reopen/eski okuyucu geçti.
120 s uzun snapshot ayrı başlatma onayı bekliyor. 100'lük uçlar
ve yoğun arama altında RAM açık. [Motor-only ölçüm](RECLAIM-MOTOR-ONLY-RAM-50K-20261114.md)

14 Kasım — Kesintisiz 50k yazıda 30/30 tur ≤1,3× **GEÇTİ**.
En yüksek ve son tur 1,275×, örnekli geçici tepe 1,528×.
92 run ve 78/3.000 adet >1 s commit. 50k/41, kill/reopen
ve eski okuyucu geçti. [Kesintisiz disk koşusu](RECLAIM-CONTINUOUS-DISK-50K-20261114.md)

14 Kasım — 50k/100'lük ABBA commit profili 12.000 commit ve
4/4 kill/reopen+eski okuyucu ile tamamlandı. 144 profilli >1 s
committe 68 prefix join, 15 normal merge join, 6 bütçe ve 55
açıklanamayan süre en büyük kalem. Hazır revizyon join ≤0,02 ms.
Eski seq 2511 ucu hiçbir kolda tekrarlanmadı. [Commit profili](RECLAIM-COMMIT-PROFILE-50K-20261114.md)

14 Kasım — 0.4.0 varsayılan reclaim dosya olayı kapısı **GEÇTİ**.
24/24 aday ≤1 s, p95/max 84,34/106,28 ms. Bir rewrite ve iki
yayım örtüşmesi görüldü. 50k/41 oracle, kill/reopen ve eski
okuyucu geçti. [Ölçüm](RECLAIM-ARRIVAL-DEFAULT-50K-20261114.md)

13 Kasım — FDB 0.4.0 varsayılan reclaim için dosya olayı,
100'lük commit fazları, kesintisiz yazıda disk, motor-only RAM ve
120 s snapshot tasarımı hazır. İlk dört ölçüm için kullanıcı
başlatma onayı, uzun snapshot için ayrı onay bekleniyor. C ABI
bakım tiki ve istatistik alanları taslak. [Tasarım ve sınırlar](RECLAIM-FOLLOWUP-DESIGN-20261113.md)

12 Kasım güncel karar — Arka planda revizyon geri kazanımı (4b)
**varsayılan AÇIK**. Yazıcı hazır işi yayımlar, boşta
`poll_maintenance()` ile ilerletir. 50k/30 tur disk kapısı **GEÇTİ
30/30**, en yüksek 1,281×, son 1,212×. 100'lük commit >1 s
23/3.000, en uzun 2,093 s. 50k/41 kill/reopen ve eski okuyucu geçti.
Uzun snapshot, aralıksız yazı ve gerçek Frunner anahtarıyla disk
sınırı, 100'lük uçların aşama profili, açılış, geniş arama ve C ABI
açık. [Varsayılan karar ve doğrulama](BACKGROUND-RECLAIM-DEFAULT-50K-20261112.md)

Aşağıdaki önceki denemeler kendi ayarlarıyla tarihsel kayıttır.

12 Kasım — İkinci seçenek, yazıcıda dilimli revizyon, 50k/1R+1W
görünürlüğünde **GEÇTİ** (24/24, p95/max 159/166 ms), disk kapısında
**KALDI** (27/30, en yüksek 1,519×, son 1,29985×). Arka plan adayı
30/30, en yüksek 1,290×, son 1,183×. Dilimli adayda 100'lük >1 s
33→80/3.000, en uzun 2,075→1,767 s, yazı+boşluk oranı 1.416→1.307
işlem/s. En uzun yazıcı indeks bitirme adımı 876 ms, olay örneği
bu adımın tamamını beklemedi. 50k/41 kill/reopen, eski okuyucu ve
staged CRC/pin testleri geçti. İki seçenek için üretim kararı açık,
reclaim varsayılanı KAPALI. Uzun snapshot, aralıksız yazı ve gerçek
Frunner anahtarıyla disk sınırı, 100'lük uçların iç profili, açılış,
geniş arama ve C ABI açık.
[Dilimli aday ve karşılaştırma](SLICED-RECLAIM-50K-20261112.md)

12 Kasım — Arka plan revizyonu geçici prototipi 50k/1R+1W dosya olayı
kapısını geçti. 24/24 aday olay ≤1 s, p95/max 127/129 ms. Hazırlıkla
örtüşen altı olayda kuyruk max 0,034 ms. İki saniye yazmasız arayla 30/30
tur disk ≤1,3×, max 1,290×, son 1,183×, örnekli geçici tepe 1,493×.
100’lük committe 33/3.000 >1 s, max 2,075 s; neden aşama düzeyinde
bilinmiyor. Tepe private proses 89,73 MiB; motor-only ölçüm değil.
50k/41 kill/reopen ve dondurulmuş okuyucu iki kolda geçti. Üretim
reclaim varsayılanı KAPALI. Uzun snapshot, aralıksız yazı ve gerçek
Frunner anahtarıyla disk sınırı, açılış, geniş arama uçları ve C ABI açık.
[Arka plan revizyonu deneyi](BACKGROUND-RECLAIM-50K-20261112.md)

12 Kasım — Senkron idle bakımında gelen 24/24 dosya olayı 1 s üstü.
50k/1R+1W adayında olay→ilk sonuç p50/p95 9,07/12,40 s, eşleşmiş bakım
yok kontrolü 66,76/145,27 ms. Toplam gecikmenin %99,24’ü kalan bakım.
48 olay oracle, kill/reopen ve eski okuyucu geçti. Frunner’da senkron
çağrı sırasında yazı kuyruğu açık kalıyor. Arka plan hazırlığı/yayım,
prefix ucu, uzun snapshot, gerçek anahtar disk tavanı ve C ABI açık.
[Bakım sürerken olay ölçümü](RECLAIM-ARRIVAL-50K-20261112.md)

12 Kasım — Idle-only reclaim geçici adayında 50k/30 tur disk kapısı
GEÇTİ 2/2, bakım sonrası max 1,266×. 100’lük commit >1 s 211→15/6.000,
p99 1,91–2,11→0,79–0,82 s. Yazı+bakım throughput’u 746→1.020 işlem/s,
bakım toplamı 304→375 s. Aday yazı yolunda revizyon plan/start/join
0/0/0. Geçici disk tepesi 1,591×. Kill/reopen ve eski okuyucu 4/4.
Genel reclaim KAPALI. Yazı maintenance sürerken gelirse kuyruk etkisi,
seq 624/prefix ucu, uzun snapshot, gerçek Frunner anahtarı ve C ABI açık.
[Idle-only reclaim sonucu](RECLAIM-IDLE-ONLY-50K-20261112.md)

12 Kasım — Reclaim profil ABBA ve ayrı kapalı kol tamamlandı. Açık >1 s
66 commitin 62’sinde join baskın, join’ler toplam %59,27. Foreground
revizyon planı %18,78. B1 seq 724 aynı committe iki revizyon işçisi için
3,92 s bekledi. Kapalı 0/1.300 >1 s, en kötü 960 ms ve 694 ms prefix join.
Tarihsel seq 693/1324 uç büyüklükleri tekrarlanmadı. Genel reclaim kapalı,
idle’a taşıma yalnız kod görüşü. Uzun snapshot, gruplu yazma uçları,
gerçek Frunner anahtarıyla disk tavanı, arama uçları ve C ABI açık.
[Kuyruk tanısı](RECLAIM-PROFILE-50K-20261112.md)

11 Kasım — Reclaim yazma ucu tanı tasarımı hazır. Küçük WAL yolu açıkken
otomatik prefix/fallback akışı revizyon planlamasına girebiliyor. Eski
3,94–4,59 s uçların nedeni bilinmiyor. 23 run karşılaştırmasında fiziksel
kayıt 150.000 / 60.297, maske ve run yükleme payları ölçülmedi. Profil
onayı bekleniyor. Tek pin deneyi ayrı onayda, genel varsayılan KAPALI.
[Tanı tasarımı](RECLAIM-DIAGNOSIS-DESIGN-50K-20261111.md) ·
[Varsayılan karar özeti](RECLAIM-DEFAULT-DECISION-50K-20261111.md)

11 Kasım — Canlı 50k, 1R+1W, 30 tur tamamlandı. Reclaim açık **disk kapısı
GEÇTİ 2/2**, son 1,200–1,251×. Kapalı 5,712× ve 63 run, KALDI 2/2.
Son sıcak strict-open p50 kapalı 1.138–1.199 ms, açık 281–286 ms.
100’lük commit p95 44–48→197–204 ms, max 3,94–4,59 s. Aşama nedeni
bilinmiyor. SQLite son 1,225–1,230×, `busy` checkpoint’lerde en yüksek
bakım sonrası 3,671–4,633×. Oracle/kill 6/6, eski FDB okuyucu 4/4.
Genel reclaim KAPALI. Gerçek Frunner anahtarı/uzun pin disk sınırı,
gruplu yazma uçları, arama uçları ve C ABI açık.
[Canlı disk ve açılış raporu](LIVE-DISK-50K-20261111.md)

11 Kasım — SEG05 dönüşümlü terim tamponu geçici derlemede. Önceki sayfa
sınırı adayına karşı 52 run sıcak strict-open p50 385,51→365,74 ms,
ilk sonuç p50 483,92→462,33 ms, ikisi de 10/10 blok. Açılış tepe private
p95 +0,398 MiB. 789.189 terim/posting ve 6.174 sayfa sınırı eşit, 50k/41
kill/reopen ve dondurulmuş okuyucu geçti. Bu adayın
temiz ve gerçek soğuk açılışı ölçülmedi. Canlı disk tavanı, bakım/yazma
kuyrukları, arama uçları, eşzamanlı yük ve C ABI açık.
[SEG05 tampon deneyi](STRICT-OPEN-SEG05-DECODE-20261111.md)

11 Kasım — SEG05 sayfa sınırı adayı geçici derlemede. 52 run sıcak
strict-open p50 415,28→383,93 ms, ilk sonuç p95 588,58→515,03 ms,
10/10 blok. Açılış tepe private p95 +0,035 MiB. 6.174 sınır alan alan
eşit. 50k/41 kill/reopen ve frozen okuyucu geçti. Terim çözümleme
örneklenen sürenin %37’si. Canlı disk tavanı, bakım/yazma kuyrukları,
eşzamanlı yük, arama uçları ve C ABI açık.
[SEG05 terim ve sayfa sınırı raporu](STRICT-OPEN-SEG05-TERMS-20261111.md)

10 Kasım — SEG05/MET04 iç ölçümünde terim/posting döngüsü baskın.
İki işçide 212,42 ms birikim, bölümün %83’ü. MET04 sayfa/CRC %2,1,
kayıt karşılaştırması %3,45. Ayrıntılı sayaç açılış eşleşmiş medyan
+2,19 ms. Sonraki aday terim decode ile Bloom/fence hazırlığını ayırmak.
[SEG05/MET04 ayrımı](STRICT-OPEN-SEG05-MET04-PHASES-20261110.md)

10 Kasım — iki işçili sıcak strict-open fazları ölçüldü. 52 run yükleme
p50 265,08 ms. En büyük alt aşama SEG05 parse + MET04 sayfa/kayıt
karşılaştırması, iki işçide 252,39 ms toplam ve 174,29 ms duvar kapsamı.
Sayaç açık/kapalı eşleşmiş açılış farkı +1,38 ms. SEG05/MET04 tekrar
okunan mantıksal alan 41,93 MiB. Alt aşama payları ve gerçek kazanç açık.
[Faz raporu](STRICT-OPEN-RUN-PHASES-20261110.md)

10 Kasım — iki işçili strict-open motorda. Ortak iki izin hemen yoksa
seri açılış. Seri cache onarımı, strict CRC ve manifest sırası korundu.
261 test, 50k/41 kill/reopen ve frozen okuyucu geçti. 52 run sıcak
açılış p50 668,20→430,17 ms, ilk sonuç p95 785,80→576,06 ms, 6/6 blok.
Açılış tepe private p95 +0,445 MiB, CPU p50 +15,63 ms. Sıradaki öneri
canlı disk tavanı ile 1R+1W bakım ve gruplu yazma kuyruğunu ölçmek.
[Birleştirme ve doğrulama](STRICT-OPEN-TWO-WORKERS-MERGED-20261110.md)

10 Kasım — iki işçili FDB gerçek soğuk karşılaştırması 4/4 geçerli.
İlk sonuç 1115,91→835,13 ve ters çiftte 1056,93→733,34 ms. 54/54
dosya atfı, fiziksel DiskIO ve birleşik kayıp 0. Collector bazı ölçülemedi.
Sıcak ve soğuk ölçümler prototip kabulünü destekliyor. Motora alma kararı
açık. SQLite/Q30 2b kapsamı, canlı disk tavanı ve C ABI açık.
[Soğuk tekrar ve arşiv](STRICT-OPEN-TWO-WORKERS-COLD-RETRY-20261110.md)

9 Kasım — iki işçi temiz sıcak 50k ve 100k’da 12/12 blokta daha hızlı.
Strict-open p50 268,78→188,94 ve 541,80→304,50 ms. Açılış tepe private
p95 +1,070 ve +1,012 MiB. Gerçek soğuk 0/4 geçerli. Tek işçi oracle’ı
geçti, 32 MiB collector doldu ve birleşik ETL oluşmadı. İki işçi soğuk
kolu başlamadı. Prototip kabulü ve 2b gerçek soğuk açık.
[Ölçek ve soğuk takip raporu](STRICT-OPEN-TWO-WORKERS-FOLLOWUP-20261109.md)

9 Kasım — iki işçili run doğrulaması geçici derlemede, 52 run / 50k
sıcak strict-open p50 701,72→444,91 ms, ilk sonuç p95 816,53→567,01 ms,
12/12 blok. Açılış tepe private p95 +0,871 MiB, CPU p50 +15,625 ms.
50k/41 kill/reopen, frozen okuyucu ve seri cache onarım testi geçti.
Üretime alınmadı. Az run, 100k ve soğuk açılış etkisi açık.
[İki işçi raporu](STRICT-OPEN-TWO-WORKERS-50K-20261109.md)

9 Kasım — sıralı açılış maskesi motorda. 52 run / 50k sıcak strict-open
p50 1322,84→697,11 ms, ilk sonuç p95 1746,19→955,30 ms. Property,
259 test, 50k/41 kill/reopen ve frozen okuyucu geçti. Temiz 50k/100k
açılışında tutarlı süre gerilemesi yok. 100k açılış tepe private p95
4,121→4,270 MiB, fark maske çağrısından önce mevcut. Kullanıcı ölçülen
RAM farkını kabul etti. Kalan aşamaların salt-okuma incelemesi tamamlandı.
Sınırlı run paralelliği yalnız tasarım adayı. 2b gerçek soğuk, canlı disk
tavanı ve C ABI açık.
[Birleştirme raporu](STRICT-OPEN-KEY-SWEEP-MERGED-20261109.md) ·
[Kalan aşamalar](STRICT-OPEN-REMAINING-PHASES-20261109.md)

9 Kasım — sıcak strict-open için sıralı anahtar taraması prototipi,
52 run / 50k kopyada 12/12 blokta hızlandı. Açılış p50 1350,65→730,71 ms,
ilk sonuç p95 1593,08→907,23 ms. Maske bit eşit. İlk sonuca kadar tepe
private p95 +0,20 MiB. Üretim motoru ve varsayılan aynı. 2b gerçek soğuk,
canlı disk tavanı ve C ABI açık.
[Sıralı tarama raporu](STRICT-OPEN-KEY-SWEEP-50K-20261109.md)

8 Kasım — 2b tamamlama penceresinde SQLite sıcak kolu 150 oracle’lı
örnekle bitti. Sıcak ilk sonuç FDB/SQLite 1507,22/302,03 ms,
2–30. sorgular p95 109,01/605,44 ms. Ters çiftin yönetici purge adımı
pencere içinde çalıştırılmadı, yeni cold örnek yok. İki motorun kill/reopen
ve 50.000 GET/version + 41 sorgu oracle’ı geçti. 2b KISMEN.
[Tamamlama raporu](BLOCK2B-COLD-PAIRED-COMPLETION-50K-20261108.md)

8 Kasım — 2b iki dengeli çift denemesi 2/4 başlatıldı, 1/4 teknik
geçerli ve 1/4 süre geçişi. FDB 1868,88 ms ≤2000, 54/54 FileIO ve
DiskIO, birleşik kayıp 0. FDB Q30 cold/warm 131,50/102,81 ms.
SQLite ham 4622,54 ms, System Collector 56 MiB doldu, birleşik iz
yok. Ters çift durdu. İki motor oracle/kill/reopen, FDB eski
okuyucu ve ana dosya/model SHA geçti. 2b KISMEN, disk churn ve C ABI açık.
[İki çift raporu](BLOCK2B-COLD-2S-PAIRED-50K-20261108.md)


8 Kasım — kullanıcı 2b ilk sonuç kapısını **2000 ms** yaptı ve tekrar
istedi. İlk tekrar 1/8 başlatıldı, 0/8 geçerli. Ham FDB 1895,46 ms,
ancak 32 MiB System Collector doldu, WPR birleşik iz çıkarmadı. Warm ve
SQLite başlamadı. 30 ham oracle, kill/reopen/eski okuyucu ve envanter
geçti. Önceki geçerli 1893,59 ms eski 1000 ms kararıyla saklanıyor.
2b açık. SQLite yan dosya oluşumu onaylı, bu tur kullanılmadı.
[2.000 ms tekrar raporu](BLOCK2B-COLD-2S-RETEST-50K-20261108.md)


8 Kasım — dar ETW 2b ana koşusu ilk FDB denemesinde durdu. Ana 1/8
başlatıldı, 1/8 teknik geçerli, süre kapısı 0/8. 54/54 FileIO ve
DiskIO, birleşik kayıp 0. 12 CSV farkı uzlaştırıldı. Cold ilk sonuç
1893,59 ms >1000, warm 1416,95 ms. Q30 cold/warm 96,09/91,52 ms,
yakınsama kararı kullanıcıda. 180 oracle, FDB kill/reopen/eski okuyucu
ve slot/model hash geçti. SQLite performans yok. 2b açık, disk churn
ve C ABI bekliyor.
[Dar ETW ana koşu raporu](BLOCK2B-COLD-SHORT-MAIN-50K-20261108.md)


8 Kasım — kısa cold 2b teknik ön testi GEÇTİ. Bir purge ve bir
kayıt, 54/54 aynı-pencere FileIO ve 54/54 fiziksel DiskIO tanığı,
53.059.584 B hedef okuma, birleşik kayıp 0, collector bazı ölçülemedi.
CSV özet farkı üç iz meta olayı ve cold pencere dışı bir Create
olarak uzlaştırıldı. Tek ilk sonuç 2030,38 ms, 1 s çizgisinin
üstünde. Ana 0/8, 2b açık, kapılar aynı. Disk churn ve C ABI bekliyor.
[Kısa cold ön test sonucu](BLOCK2B-COLD-SHORT-PREFLIGHT-LIVE-50K-20261108.md)


8 Kasım — 2b kısa cold ön testi hazırlandı. Yönetici çağrısı UTC
penceresinde başlamadı, normal okuyucu sinyal süresinde çıktı. 0 purge,
0 WPR, 0 yeni cold açılış. 54/54, DiskIO ve kayıp olay kapıları
ÖLÇÜLMEDİ. 2b açık, ana geçerli 0/8. Disk churn ve C ABI bekliyor.
[Kısa ön test kaydı](BLOCK2B-COLD-SHORT-PREFLIGHT-50K-20261108.md)


8 Kasım — 2b mevcut cold ETL çevrimdışı sonuna kadar çözüldü.
302,86 MB CSV named pipe üzerinden süzüldü, yeni ham CSV yazılmadı.
Eski kesme noktasında ve tam EOF’ta 50/54. Dört eksik kaynak için
cold PID’de adsız FileKey okuma sinyali ve sonraki PID’lerde ad var,
aynı pencere ad/nesne bağı eksik. Birleşik kayıp 0, collector bazı
ölçülemedi. Geçerli cold 0/8, kapı aynı. Yeni purge/ETW ve 50k disk
churn ayrı onay bekler.
[Çevrimdışı iz raporu](BLOCK2B-COLD-ETW-OFFLINE-50K-20261108.md)


7 Kasım — 50k açılış paralel maske deneyi ve Frunner hazırlık tablosu.
Seri strict-open p50 1274,55 ms. 2/4/8 işçi eşleşmiş medyan +258/+907/+908
ms, 0/12 daha hızlı. CPU arttı. 52 run maskesi ve cache 1/2/4/8’de bayt
bayt eşit, 48/48 case0, slot/kopya/model hash geçti. Üretim ve kapılar
aynı. 2b cold, 2c uzun snapshot, 50k 4R+100 ve drain, 3a, C ABI açık.
[Paralel açılış deneyi](STRICT-OPEN-PARALLEL-50K-20261107.md) ·
[Frunner hazırlık tablosu](FRUNNER-READINESS-20261107.md)


7 Kasım — 50k hafif maske tanısı tamamlandı. 20 hafif örnekte açılış
maskesi p50/p95 764,05/801,74 ms, toplamın %59,97’si. 697/1326 çift
aralık kontrolünü geçti. Yeni run’ı 1024–8191 slot olan 288 çift,
ölçülen hide_keys süresinin %91,93’ü. Sayaçsız kontrol 1251,08 ms p50,
hafif kol eşlenmiş fark medyan +36,37 ms. 40/40 case0 ve slot/model hash
geçti. WPR’nin ilk sırası 5+5 ham örnek üretti, System Collector 48 MiB
doldu ve stop 0x800705DE ile kaldı. Ters sıra başlamadı, WPR etkisi
bilinmiyor. 2b açık, yeni purge/çözümleme/optimizasyon yok, kapılar aynı.
[Hafif maske ve WPR raporu](STRICT-OPEN-MASK-WPR-50K-20261107.md)


7 Kasım — 50k sıcak strict-open aşama tanısı tamamlandı. Profilsiz
p50/p95 1272,43/1313,83 ms. Profilli doğrudan p50 1742,12 ms ve
görünürlük maskesi profilli toplamın %69,67’si. Ayrıntılı profil on
eşleşmiş blokta medyan +476,28 ms. Profilsiz maskenin mutlak süresi ve
WPR maliyeti bilinmiyor. 40/40 case0 oracle, canlı slot/kopya 159/159 SHA
ve model hash geçti. 2b açık, cold kapıları ve varsayılan aynı. WPR
karşılaştırması ve cold tekrar ayrı onay bekler.
[Sıcak açılış aşama raporu](STRICT-OPEN-PHASES-50K-20261107.md)


7 Kasım — 2b ana koşu ilk denemede durdu. FDB ham ilk sonuç 1770,33 ms,
warm 1384,58 ms. Collector sınırı ve 50/54 okuma tanığı nedeniyle iz
geçersiz. Birleşik kayıp 0, collector bazı ölçülemedi. Ana 1/8 başlatıldı,
0/8 geçerli. SQLite performans yok. Oracle/kill/reopen/eski okuyucu geçti.
SQLite ana DB SHA aynı, boş WAL/SHM kapanışta eksik, yerleşim KALDI.
Toplam izlenen 410,9 MiB, ETL kapanış 61,8 MiB. Yalnız kendi geçici CSV'si
kanıt süzüldükten sonra silindi. 2b açık ve tekrar kullanıcı kararı bekler.
[Ana koşu raporu](BLOCK2B-COLD-ETW-MAIN-50K-20261107.md)

7 Kasım — kullanıcı ETW ön testinin sıcak/cold zincirini kabul etti.
Ana iz kuralı birleşik tracerpt kayıp 0 ve eksiksiz hedef okumaları.
Her satırda “collector bazı ölçülemedi”. Tek satırdan çağrılan yönetici
betiği AST hatası 0. Disk rezervi ve yalnız kendi geçici CSV'sini silme
kuralı hazırlandı. Ana 0/8, ayrı “başla” bekliyor.
[Ana koşu planı](BLOCK2B-COLD-ETW-MAIN-PLAN-50K-20261107.md)

7 Kasım — tek satırlık bağlantı provası ACK aldı. Sonraki ETW ön testi
1 purge ve 1 kayıt üretti. Sıcak eşlenen DiskIO iki hedefte 0. Purge
sonrası okuyucuya FDB 2 KiB ve SQLite 64 KiB bağlandı. Birleşik kayıp 0,
collector sayaçları açık. Ana 0/8 ve kapılar ölçülmedi. Ana ETL bütçesi
de doğrulanmadı. 2b açık.
[ETW kanıt raporu](BLOCK2B-ETW-LINK-PREFLIGHT-50K-20261107.md)

7 Kasım — onaylı ETW ön testi için okuyucu hazırlandı. Yönetici bloğundan
başlangıç sinyali gelmedi, başlatma penceresi doldu. Okuma fazı 0/3,
purge 0, ETW 0, ana deneme 0/8. **Gerçek cold kanıtlanamadı.** Dosya/PID,
kayıp olay ve performans kapıları ölçülmedi.
[ETW ön test raporu](BLOCK2B-ETW-PREFLIGHT-50K-20261107.md)

7 Kasım — kullanıcı 0 purge, 0 ETW ve 0/8 ana deneme sonucunu kabul etti.
Yeni tasarım, elle RAMMap tanığı yerine tek ETW kaydında sıcak okuma,
purge ve aynı aralığın cold okumasıyla ön test öneriyor. Dosya/PID ve
FileIO/DiskIO eşlemesi ile kayıp olay 0 kapısı açık. Sekiz ana deneme
aynı purge + ETW kanıt etiketiyle planlandı. 10 dk ön test onayı ve
sonrasında ayrı ana “başla” onayı bekleniyor. 2b kapısı ölçülmedi.
[ETW tasarımı](BLOCK2B-COLD-ETW-DESIGN-50K-20261107.md)

7 Kasım — onaylı dar 2b ön testi durdu. Canlı 1.853 B kaynak manifest CRC
kontrolünden geçti ve salt okunur olarak okundu. RAMMap pozitif `Total > 0`
tanığı gelmedi. Purge 0, ETW 0, ana trial 0/8. Cold kapısı ölçülmedi.
[Ön test raporu](BLOCK2B-COLD-PREFLIGHT-50K-20261107.md)

4 Kasım — kullanıcı sonraki RAMMap görüntüsünde hedef-prefix için iki yönde
RAM sayfası saptanmamasını **yalnız o an için kabul etti**; eski purge anını
geriye dönük kanıtlamaz. [Tasarım revizyonu](BLOCK2B-COLD-CACHE-REDUCED-DESIGN-50K-20261104.md)
hazır: küçük canlı DB dosyasında bir pozitif→purge→negatif denemesi, bir kısa
ETW uygunluk kaydı; ana case0 `olduğu`,4 dengeli çift/8 cold+8 warm,
1440 zamanlı sorgu, ilk/son RAMMap, ara6 ETW destekli. Toplam40dk, preflight
dahil9 purge/9 trace önerisi **ONAY BEKLİYOR; bugün yürütme yok**.
ETW gerçek dosya/PID/storage eşleme ve lost-event0 hâlâ doğrulanmadı;
ara6'da disk izi tüm dosyaların resident0 olduğunu tek başına kanıtlamaz,
kanıt kapsamı ayrı belirtilir.≤1s Open-start→ilk sonuç ve yakınsama kararı
aynı.2b ana ölçüm başlamadı;3a KISMEN,2c/4 ve önceki açık işler aynı.

4 Kasım [beş dakikalık ek preflight](BLOCK2B-PREFLIGHT3-50K-20261104.md):
File Summary/Find görüldü; purge öncesi prefix bulunamadı, tam kapsamı bilinmiyor.
Tek `-Es`→`-Et` dizisi denendi (1/1), iki parent exit0. Resident0 tanığı yok;
**gerçek cold kanıtlanamadı**, ana2b/ETW başlamadı. Önceki purge0 kayıtları
yalnız kendi tarihsel pencerelerine aittir; toplam deneme artık1.

4 Kasım — **ikinci 2b preflight:** yerel RAMMap1.63 kendi Usage ekranı
ve `-Es`/`-Et` CLI desteği doğrulandı; menüyle24 purge zorunlu değil.
[Yeni rapor](BLOCK2B-PREFLIGHT2-50K-20261104.md). Yönetici penceresine
otomasyon girdisi işlemiyor; hedef dosyaların resident0 tanığı alınamadı.
**Gerçek cold kanıtlanamadı; purge0/1, ETW kaydı0, ana koşu başlamadı.**
WPR yalnız yetenek kontrolü: gerçek file/PID eşleme ve event kaybı bilinmiyor.
SQLite read-view önkoşulu tekrar geçti (sequence1026311, ana DB SHA aynı).
Süre başlangıç/bitiş kaydı rapor ve JSON'dadır. Slot/model/varsayılan/kod
değişmedi. Ana koşu için ayrıca “başla” gerekir; tanık/ETW önkoşulları açık.
3a KISMEN/özgün kapı ölçülmedi;2c/4 ve yazma/arama/RAM-disk/eşzamanlı
yükte önceki açık maddeler aynı, başka bloğa geçilmedi.

Önceki preflight'ın tarihsel kayıtları:

4 Kasım ek bilgi — RAMMap yolu sonradan geldi:
`C:/Users/Serkan/Downloads/RAMMap/RAMMap.exe`, sürüm1.63, Microsoft imzası
Valid (yalnız metadata). İlk15dk preflight penceresi dolmuş olduğundan
çalıştırma/yardım/purge yapılmadı. [Ek kanıt](BLOCK2B-PREFLIGHT-50K-20261104.md).
Cold hâlâ kanıtlanmadı; kalan kontroller için yeni süre onayı, ana koşu için
ayrıca “başla” gerekir. Diğer bloklara geçilmedi.

4 Kasım 2026 — **2b preflight: GERÇEK COLD KANITLANAMADI; DURULDU.**
[Rapor/kanıt](BLOCK2B-PREFLIGHT-50K-20261104.md): kontroller555s, rapor dahil777/900s;
RAMMap aranan yerlerde yok, yerel yardım/CLI/otomasyon bilinmiyor, kullanıcıya
yol soruldu. Purge0/1, resident0 tanığı yok. WPR yerel yardım/profil metadata'sı
alındı; gerçek file/PID eşlemesi, event kaybı ve sert ETL boyut sınırı kayıt
olmadan doğrulanmadı. ETW kaydı yetki dışıydı; kayıt başlatılmadı.
SQLite readOnly/query_only iki ardışık view önkoşulu NodeSQLite'da geçti;
future Rust harness doğrulaması değildir. DB SHA/sequence aynı; slot kaydı
değişmedi. Ana koşu/boot/yeni araç/diğer bloklar yok. GUI zorunluysa24 purge
12–36dk tahmini;12/16/8 purge seçenekleri raporda, kapsam kararı kullanıcıda.
Önkoşullar kapanınca ana koşu için ayrıca **“başla”** onayı gerekir.
3a KISMEN/özgün kapı ölçülmedi, yeni3a turu yok; diğer açık işler korunur.

Önceki tasarım kayıtları:

4 Kasım 2026 — **Yalnız belge/tasarım tamamlandı.**
[Blok4 karar tablosu](BLOCK4-DECISIONS-20261104.md): mevcut kanıt/artı-eksi/
eksik test/öneri ayrı; küçük WAL genel default KAPALI, Frunner opt-in adayı;
reclaim KAPALI kararı korunur, tek okuyucuda koşulsuz disk tavanı yok;
Owned azaltma imkânsız denmedi, Frunner-only-streamed API işareti onay ve
giriş/atomiklik/bellek doğrulaması bekler. Varsayılan veya API etiketi uygulanmadı.

[2b gerçek-soğuk cache tasarımı](BLOCK2B-COLD-CACHE-DESIGN-50K-20261104.md)
hazır; **ölçüm BAŞLAMADI**. Ana yöntem yönetici RAMMap + cache/disk tanığı;
restart ayrı seçilen/onaylanan alternatif. Önceden sabit24cold/24warm,
4320 zamanlı sorgu; hazırlık15 + ölçüm/doğrulama45 = toplam60dk üst sınır.
4 Kasım kullanıcı kararı: **açılış dahil ilk sonuç≤1s**;30. arama sıcak A/A
yayılımıyla yan yana sunulur, **sayısal kabulü kullanıcı sonuçta kararlaştırır**.
Tanımlar kabul edildi; ölçüm/yönetici cache temizliği için ayrı uygulama onayı
beklenir. Yeni eşik yok.
Bu tur kod/ölçüm/DB işlemi/test/eviction/reboot yapılmadı; slotlar onarımda
doğrulandıkları ready durumunda bırakıldı, güncel DB kontrolü iddiası yok.
**3a KISMEN, özgün kapı ÖLÇÜLMEDİ; yeni3a turu yok.** 2c/diğer bloklar ve
C ABI başlamadı; yazma/bakım, arama, RAM/disk/eşzamanlı yük açıkları korunur.

Önceki kabul/onarım kayıtları:

3 Kasım 2026 — **Yalnız çalışma alanı onarımı TAMAMLANDI.**
[Temizlik raporu/ham kanıt](BLOCK3A-REPAIR-20261103.md): iki motorda izinli16
anahtar tam GET/content/version doğrulamasından sonra silindi. Ana50k'ya
mutation gönderilmedi. Reopen →50k GET/version+41digest →kill/reopen →aynı
kontroller ve eski okuyucular geçti. SQLite'ın gerçek pre-delete sequence'i
1026310; hazırlıktan sonra **1** update gözlendi. Son/model sequence'leri
FDB529967,SQLite1026311. Model rows/dead/next değişmedi; iki slot **ready**,
pending_diagnostic blokesi kaldırıldı. Açık onarım işi kalmadı.

**3a: KISMEN, tanı yeterli sinyal verdi; özgün kapı (zx/the zx ≥%30,
diğer36 ±%5 + A/A) ÖLÇÜLMEDİ.** Gap/run ve zx adjacency sinyalleri raporda
“sinyal, kanıt değil” olarak korunur; önceki kötü/eksik sonuçlar silinmedi.
Yeni ölçüm/harness düzeltmesi/bakım/payload optimizasyonu0. Motor/fixture/
corpus/eski harness SHA'ları aynı. 2b/2c/4 ve diğer açık işler için kullanıcı
kararı beklenir; sonraki bloğa geçilmedi, kapı/eşik değişmedi.

Önceki onarım-öncesi tarihsel durum:

3 Kasım 2026 — **3a tanısı YARIM: ölçüm adaptörü hatasında DURULDU.**
[Son rapor/ham tablo](BLOCK3A-DIAGNOSIS-20261103.md): SQLite eski snapshot ve
yeni acquire aynı bağlantıda nested BEGIN yaptı; motor doğruluk hatası kanıtı
değil. DB bloğu131,430/1200s, derleme/test801,754/1800s. A/A tamamlanmadı;
tek bakım çağrısı0, L1 yok. Yeni tur/optimizasyon yok. FDB tek kol zx/the zx
p95 128,776/46,877ms, gap16,831ms; çift yok, kazanç veya gürültü sonucu değil.
Normal gapte4 aktif okuyuculu örnek0: 4R kabul verisi sayılamaz.

**İki owner slotu `blocked_partial_diagnostic`:** mevcut ayrı
`keybench-numeric` koleksiyonunda16 anahtar (`0000000000..0000000015`) kaldı.
Model dosyaları ana50k için korunur, sequence stale; ready diye kullanılmaz.
Hata sonrası DB reopen/temizlik yapılmadı. Devam onayıyla önce havuz ve ana
oracle doğrulaması, yalnız bu kayıtların temizliği/model eşitlemesi; ölçüm
adaptöründe ayrı pin client ve bounded okuyucu örtüşmesi ele alınmalı.
Bu işler otomatik yeni koşu onayı değildir. Payload birleştirme **ÖNERİ-YOK**;
run–gap nedenselliği bilinmiyor. Özgün3a 10k/38 kapısı ölçülmedi, eşikler aynı.
Default230/diag234 + son sayaç3/example26 test; fmt/normal+diag clippy geçti.
Gerçek50k son kill/reopen/eski okuyucu eksik; fixture testleri yerine sayılmaz.
Yazma/bakım, arama, RAM/disk/eşzamanlı yük ve diğer bloklar açık kalır.

Önceki ara durum:

3 Kasım 2026 — 3a'nın **yalnız 50k tanısı kullanıcıca onaylandı ve başladı**.
[Tanı raporu/ham kanıt](BLOCK3A-DIAGNOSIS-20261103.md),
[1200 s ölçüm / 1800 s derleme-test ve örnek üst sınırları](benchmarks/block3a-20261103-plan.md).
Önce aynı yerleşimde A/A; tek mevcut bakım çağrısından sonra run azalırsa L1.
Yeni aday/ayar/optimizasyon yok; özgün 10k/38-case kapısı henüz ölçülmedi.
Diğer yazma/bakım, arama, RAM/disk/eşzamanlı yük açıkları korunur.

Önceki durum kayıtları aşağıdadır.

3 Kasım 2026 — **Brife göre numaralama düzeltildi.**
[Tek sayfa 1a–4c durum tablosu](BRIEF-BLOCK-STATUS-20261103.md) esas alınır:
Blok 1 kabul edilen 10k kapsamında kapalı; Blok 2 KISMEN (2b/2c başlamadı),
3a/3b kısmen tanılandı; 4a/4c tamamlanmadı, 4b KAPALI bırakma kararı korunur.
[3a tanı-önce tasarımı](BLOCK3A-DIAGNOSIS-DESIGN-20261103.md) ayrı onay bekler;
bu tur kod/ölçüm yok. Eski kitap case34 ishmael /130/1 ile TR case34 farklıdır.
Geniş tarama/yerleşim, yazma-bakım/100'lü ve 500 drain, RAM/disk/eşzamanlı
yük açıkları kendi rapor kapsamlarıyla korunur; kapı/eşik değişmedi.

3 Kasım 2026 — **son cache takip deneyi Ek-TC kapandı; A/D varsayılan yapılmadı, mevcut
try/seri K korunuyor.** [Kapanış/kapılar/ham tablolar](TERM-CACHE-50K-20261102.md).
2 Kasım başlayan sabit K/A/SQLite/D4x4 matris tamamlandı; yeni tur yok.

|Kapı|K|A: tek decoder/kilit dışında|D: yalnız4MiB sayfa|
|---|---|---|---|
|Normal41 N60, blok geçti/41|41/40/40/40 KALDI|41/40/41/41 KALDI|40/41/41/40 KALDI|
|Toplam gap/ilk-query net kazanımı|Referans|2/4 hızlı,2/4 yavaş: KANITLANMADI|2/4 hızlı,2/4 yavaş: KANITLANMADI|
|Havuz tekli commit20/50/100ms|GEÇTİ|GEÇTİ|GEÇTİ|
|Havuz görünürlük20/50/100ms|KALDI|KALDI|KALDI|
|Uzun16k commit20/50/100ms p95/p99/p99,9|GEÇTİ|GEÇTİ|GEÇTİ|
|Yazma korunum >=%75|%88,416 GEÇTİ|%84,821 GEÇTİ|%83,488 GEÇTİ|
|SQLite pooled%85,103 üstü korunum|GEÇTİ|KALDI|KALDI|
|Fresh/warm motor-only idle<=15MiB|GEÇTİ|GEÇTİ|GEÇTİ|
|Oracle/CRC/sıra-pin/kill-reopen/eski okuyucu|GEÇTİ|GEÇTİ|GEÇTİ|

Eşik/kural değiştirilmedi. A gap p95 farkları+2,223/−5,460/−4,875/+0,372ms;
D+3,953/−2,574/−5,108/+2,412ms. K'nın kendisi12,338→32,385ms ilerledi.
Normal bloklar sonrası canlı run7, havuz sonrası52: aynı mantıksal veri,
aynı fiziksel yerleşim değildir; kaynağın ilerlemesi/owner/tahliye paylarının
kesin nedenselliği bu bloktan ayrıştırılmadı. Kilit etkisi ve kapasite etkisi
raporda ayrı; sayaç küçülmesi tek başına başarı sayılmadı.

D fresh idle3,418–3,641MiB, warm10,801–12,980MiB. A'nın normal-page kontrollü
resident+in-flight rezervasyon tepesi960KiB, çıkışta0; allocator/RSS sayacı
değildir. 4R+W proses peak tablosu model/oracle/history içerir, motor-only diye
sunulmaz; A tüm süreç peak artmaması kanıtlanmadı. Ingest60MiB yeniden ölçülmedi.
15 kill tanığı strict-open+oracle sonrasındadır; in-flight/power-loss iddiası yok.
Root test/fmt/clippy ve SQLite adaptör kontrolleri geçti; ölçülen frozen ikili
ve source hashleri sabit, corpus/0.1 kaynakları korundu; havuzlar temiz/ana50k
korundu. Büyük log satırı okuyan tek yardımcı izleyici durduruldu; native kola
dokunulmadı, zamanlama etkisi bilinmiyor ve seçici tekrar yapılmadı.

A/D yalnız diagnostic opt-in; B/C veya yeni aday/ayar/ölçüm turu açılmayacak.
100lü/C500drain/2,6sn/WAL handle/File::open/zx iyileştirmesi/reclaim varsayılanı/
C ABI yapılmadı. Reclaim varsayılan KAPALI; önceki signed-zero, geniş tarama/
case34, yazma/bakım ve disk/sorguRAM/eşzamanlı yük maddeleri açık kalır.

Aşağıdaki kayıtlar bu deneyin başlangıcı ve önceki adımların tarihsel durumudur.

2 Kasım son cache takip deneyi Ek-TC kullanıcı onayıyla uygulama/doğrulama aşamasında.
K/A/SQLite/D dengeli4x4 sıra uygulama öncesi kullanıcıya gösterildi ve
TERM-CACHE-DESIGN başına kaydedildi. D yalnız4MiB page,64KiB descriptor;
A tek decoder/kilit dışı read-CRC-decode. K mevcut varsayılan kalır.
Henüz performans sonucu yok; kapı/varsayılan değişmedi. Yeni DB kopyası/ingest
yok; B/C ve diğer kapalı işler başlamaz. Doğrulukta hemen dur, sabit performans
bloğu sonunda net kazanç yoksa veya kapı kalırsa Ek-TC kapanır.

2 Kasım kullanıcı kararı: VISIBILITY-PHASE (Ek-VP, 2a takip) tanısı kabul edildi. Ek-TC için
**son sınırlı deney tasarımı yazıldı; uygulama/ölçüm başlamadı.**
[Kod incelemesi, üç aday ve değişmeyen kapılar](TERM-CACHE-DESIGN-50K-20261102.md).
Her commit cache'i temizlemiyor: snapshot mevcut Arc/owner'ları paylaşır;
yeni indeks owner'ı ve kapasite tahliyesi ayrı mekanizmalardır. Önceki miss'lerin
bu nedenlere dağılımı bilinmiyor. Öneri tek global decode slotuyla read/CRC/decode'u
cache mutex'i dışına almak; mevcut byte sınırları, legacy/cancel/pin korunmalı.
Tek-uçuş ve sharding yalnız alternatif tasarımdır; uygulama onayı değildir.
Onay gelirse aynı N60 normal41 + Frunner gap, dört dengeli A/SQLite/B çifti;
eşikler aynı, bütün iyi/kötü sonuçlar. Net iyileşme yoksa veya kapı kalırsa
mevcut varsayılan korunup Ek-TC kapanır; yeni aday/ayar/tekrar turu açılmaz.
Doğruluk hatasında hemen durulur. Bu tur kod/DB/corpus/test/benchmark değişikliği
yok. 100lü/C/2,6sn/WAL handle/File::open/zx/reclaim-default/C ABI başlamaz.

2 Kasım görünürlük tanısı **TAMAMLANDI; kapı yok, bu turda duruldu.** Tek
dengeli blok/numeric-Frunner×FDB-SQLite, aynı257-record havuz,4096+1 işlem,
4R veN60+. Motor/format/try-seri default kaynakSHA aynı; optimizasyon yok.

|Ölçülen ortalama ms|FDB numeric|FDB Frunner|SQLite numeric|SQLite Frunner|
|---|---:|---:|---:|---:|
|Commit|2,847|2,905|8,716|8,678|
|Commit→visibility gap|26,936|30,115|5,742|5,689|
|Acquire|0,000359|0,000405|0,141919|0,143148|
|İlk marker sorgusu|26,929|30,108|5,572|5,519|
|Posting/sözlük hazırlığı (sorgu altı)|26,555|29,710|ÖLÇÜLMEDİ|ÖLÇÜLMEDİ|
|Term-cache edinimi (posting altı)|11,501|13,329|ÖLÇÜLMEDİ|ÖLÇÜLMEDİ|
|Term-page read/CRC/decode (posting altı)|8,780|9,454|ÖLÇÜLMEDİ|ÖLÇÜLMEDİ|
|Query maskesi|0,024|0,027|ÖLÇÜLMEDİ|ÖLÇÜLMEDİ|
|Delta filtre|0,239|0,247|ÖLÇÜLMEDİ|ÖLÇÜLMEDİ|

Gapin%99,97'si ilk sorgu,%98,6'sı posting hazırlığı. İki alt kalem olan
cache edinimi ve sayfa read/CRC/decode üst toplamlarla tekrar toplanmaz.
Term-cache kilidinde gerçekten bloklanan genel-cache sayaçları da11,385/
13,197ms ölçüldü; hangi mutex sahibi threadin nedeni olduğu bilinmiyor.
Probe başına306/331 term-page miss ve1,28/1,38MB istenen read byte var;
bunlar fiziksel disk/OS-cache miss sayısı değildir. Snapshot prepare0,185/
0,223ms ve snapshot.mask0,097/0,129ms **commit içinde** ölçüldü. Acquire aynı
sequence'i hemen verdi. Bu koşuda süre yayım kuyruğunda değil, ilk doğrulama
aramasında birikiyor; özgül blocker paylaşılmış terim-cache/sözlük yolunda.

SQLite query'nin numeric/Frunner için5,514/5,459ms SQL-step+payload-copy maliyeti ve
0,040/0,042ms JSONdecode ölçüldü; gerçek EXPLAIN FTS virtual-table L0 yolunu
gösterdi. Yeni tanıdaki fark ölçüldü; eski B bloklarının neden değiştiği
bilinmiyor. Profil açık gap27–30ms: eski~15ms ile aynı sayı üretilemedi.
Profilleme maliyeti/oturum/ilerlemiş yerleşim etkisi ayrı ölçülmedi. Eski
profilsiz örneklerin tam aşama dağılımı bilinmiyor. Scheduler/antivirüs ya da
CRC vsdecodeCPU ayrımı için ölçülmemiş neden atfı yapılmadı.

16.388 işlem timeline'ı monoton; ardışık aşamalar visibility toplamına tam
eşit, toplama/JSON/EXPLAIN visibility dışındadır.256+161+3 test/fmt/default ve
diagnostic clippy,9kill/reopen/eski okuyucu ve ana50k GET/41case/SQLdigest
geçti. Havuzlar iki motorda0 canlı kayıtla temizlendi. Yeni corpus/DB kopyası/
50k re-ingest yok. [Tanı, ham sıralı örnekler ve sınırlar](VISIBILITY-PHASE-50K-20261102.md).
100lü,C500drain,2,6sn,WAL handle/File::open,zx,reclaim varsayılanı,C ABI yok.
Geniş tarama/case34,signed-zero,yazma/bakım,disk/sorguRAM başlıkları açık.

2 Kasım kullanıcı kararı: B sonucu kabul edildi; Frunner anahtarı doğruluk ve
commit açısından kabul. Görünürlük p95 ham kararı **KALDI** olarak korunur.
**SONRADAN REVİZE: kullanıcı kararıyla ilerlendi, eşik değiştirilmedi.**
Gözlemler: numeric kontrol de blok3'te görünürlük31–32ms ile kaldı. Blok0–2'de
Frunner görünürlük p95 farkları işlem tiplerine göre+1,834..+9,164ms; ilk50
metin4247315B vs144412B olduğundan anahtar/payload maliyeti ayrılmadı.
Numeric pooled görünürlük p50 bloklarda3,912→7,977→9,872→19,681ms arttı
(yaklaşık4→20ms). Bunlar gözlemdir, kural/eşik veya neden atfı değildir.

Kabul anındaki tek seferlik görünürlük aşama tanısı planı (yukarıda tamamlandı):
Commit dönüşü, benchmark history yayımı, acquire, sorgu hazırlığı, ilk sorgu
ve release ayrı; mevcut opt-in sayaçlarla snapshot maskesi ve query delta
filtre/maskesi ayrılır. Aynı havuz/gövde/yol/4096 işlem ve4R düzeni; tek
dengeli numeric/Frunner×FDB/SQLite bloğu, yeni DB kopyası/reset yok.
Ölçülmeyen alt nedenler bilinmiyor yazılır. Optimizasyon/sonraki işler yok.

2 Kasım B kapanışı: **Frunner anahtarı ayrı havuzda ölçüldü; performans kapısı
KALDI, bu adımda duruldu.** Ölçüm planı önce gösterildi; kullanıcı küçük havuz
ve ayrı collection istedi. Mevcut50k `texts` aynı;256 mevcut donör+1 uzun-yol
slotu `keybench-numeric`/`keybench-frunner` içinde. Yeniden50k ingest/rekey,
DB kopyası veya yeni corpus yok. Dört dengeli blokta16 native kol tamamlandı.

|B kapısı|Sonuç|Karar|
|---|---|---|
|Frunner tekli commit p95/p99/max20/50/100ms|Normal tip p95 2,22–4,94ms; bütün commit kuyrukları eşik içinde|GEÇTİ|
|Frunner görünürlük p95/p99/max20/50/100ms|p95 20,148–26,749ms; p99/max geçiyor, p95 geçmiyor|KALDI|
|Havuz5 N60 okuma, idle≤30→loaded≤30; aksi≤2×idle|Frunner3/5,3/5,4/5,3/5; numeric3/5,4/5,3/5,3/5|KALDI|
|SQLite aynı havuz okuma referansı|Numeric5/5 her blok; Frunner5/5,5/5,4/5,5/5|REFERANS|
|Ters-mtime başa ekleme;atomik sil+ekle;eski snapshot;1000B yol|Her havuz model oracle'ı geçti;1017B ID sınır içinde|GEÇTİ|
|CRC/kill-reopen/eski okuyucu;ana50k koruma|9 tanıklı kill,8 FDB pool kolu legacy257GET+ilk50;ana50k oracle/digest|GEÇTİ|

Yalnız anahtar boyutuna neden atfı yok: son marker ilk50 metni numeric144412B,
Frunner4247315B. Girdi donörleri aynı fakat ters-mtime farklı ve daha büyük
ilk50 belgeleri döndürüyor; saf key-byte CPU maliyeti izole edilmedi. Kaçırmanın
kanıtlanmış aşaması/kök nedeni yok; profil/optimizasyon yapılmadı. Commit/s
görünürlük ve her-işlem oracle'ı dahil, eski uzun-seri ops/s ile doğrudan
kıyaslanmaz. Kaynak/yerleşim ve sequence de ilerliyor; gürültü iddiası yok.

İki havuz canlı kaydı0,ana50k50000; post-inspect iki motorda doğrulandı.
Logical cleanup başlangıç fiziksel alanına dönüş değildir: FDB canlı kaynak
(WAL dahil)186768163→255349925B,.idx140057305→167065177B; retained son
422418358B. SQLite retained477908992B. Başlangıç toplam retained sayılmadı,
büyüme oranı verilmedi. Reclaim default kapalı. Model/oracle/history/API
sonuçları içeren süreç peak RAM'i D motor-only kapısı diye sunulmadı.

256 default+161 diagnostic+3 SQLite test;fmt/root ve diagnostic clippy,
son ilgili3 havuz testi/SQL3test geçti. 65.552 commit örneği,1024 body×path
hücresinde64'er örnek;240 read-phase satırındaN60–3984. Motor sourceSHA,
korpus/0.1fixture ve frozen ikililer korundu;engine accepted-default ile aynı.
İki hazırlık hatası(DB worker açılmadan donor duplicate/str-Path) düzeltildi;
eski loglar saklandı.35 normal ölçüm/cleanup/inspect child exit0; bilinmeyen
kapanış yok. [B sonuçları ve ham tablolar](FRUNNER-KEY-50K-20261102.md).

Yeni default korunur;100lü,C500drain,2,6sn,WAL handle/File::open,zx iyileştirmesi
başlamadı. Geniş tarama/case34,signed-zero,yazma/bakım/disk/sorguRAM açık.
Aşağıdaki kabul notu ve eşikleri değiştirilmemiş önceki sonuçlar korunur.

2 Kasım 2026 kullanıcı kabulü: HYBRID-DEFAULT sonucu kabul edildi, yeni
try/seri varsayılan kalır. Normal41 ham kararı **KALDI** olarak korunur.
**SONRADAN REVİZE: kullanıcı kararıyla ilerlendi, eşik/kural değiştirilmedi.**
Gözlem: kapı kendi idle değerinin30ms basamağına bağlı olduğundan daha hızlı
mutlak süreyi de bırakabilir. Aynı çiftte korkaklığa: eski42,433→65,630ms
GEÇTİ; yeni26,160→41,535ms KALDI. Kaçırmalar mevcut sınıra göre
0,425–15,239ms; güzeli zafer'in0,425ms aşımı30ms'ye değil61,383ms sınırınadır.
Bazı ağır örneklerde birkaç kat kazanç var: pair0 timmy245,358→36,186ms
(6,78×), pair2 yüklük167,595→33,018ms(5,08×), güzeli zafer308,149→61,808ms
(4,99×). Bu bütün kaçırmalar için4–10× demek değildir: pair1 görenler
25,862→41,747ms geriledi. Bunlar gözlemdir; kural veya ham tablo değişmedi.

Sıradaki B, kullanıcı seçimiyle mevcut50k tabanın yanında **ayrı havuz
koleksiyonları** kullanır; bütün50k yeniden anahtarlanmaz. Numeric kontrol
ve Frunner havuzları karışmaz. En yeni dosyanın ters-mtime ile başa gelmesi,
mtime sil+ekle atomikliği ve küçük N60 okuma kontrolü ölçülür.
[Önceden yazılan ölçümler ve eşikler](FRUNNER-KEY-DESIGN-50K-20261102.md).
100lü,C(500drain),2,6sn,WAL handle/File::open,zx iyileştirmesi başlamaz.

2 Kasım 2026 — **SONRADAN REVİZE: kullanıcı kararıyla try/seri VARSAYILAN.**
Hibrit200 bütçesinden sonra tek non-blocking WORKERS.try_lock(); izin yoksa
aynı cursor/frontier ile çağıran threadde seri devam, yeni thread/tekrar yok.
`REFERENCE_WAIT=true` gizli thread-local tanı/geri dönüş anahtarı olarak kaldı.
Exact/serial, capped sonuç/sequence, cancel, global izin/bellek muhasebesi,
strict CRC, pin ve kalıcı biçim değişmedi. Kabul edilmiş maske+capped delta korundu.

|Önceki sıfır-toleranslı kapı|Ham karar|Kullanıcı kararı|
|---|---|---|
|4R+W peak private artmama|KALDI: +1,5..+4,2 MiB (yaklaşık33→36 MiB)|SONRADAN REVİZE: kullanıcı kararıyla bilinen maliyet olarak kabul edildi, kapı eşiği değiştirilmedi|
|Altılı p95 artmama|KALDI: 4R zx1055→1387ms (+%31)|SONRADAN REVİZE: kullanıcı kararıyla bilinen maliyet olarak kabul edildi, kapı eşiği değiştirilmedi|
|Altılı/full41 CPU artmama|KALDI: altılı4R zx504→607ms/query (~+%20), full41+W zx+%7,6|SONRADAN REVİZE: kullanıcı kararıyla bilinen maliyet olarak kabul edildi, kapı eşiği değiştirilmedi|

Tek-sorgu the zx4R CPU +%30..49; p95 ise475→341ms iyileşti. Bu maliyetler
kapanmış/iyileşmiş sayılmadı. Eski SIDE-COST/ESTIMATOR tabloları değişmedi.
SQLite korunum>%100 olduğu için okuyucusuz kontrol tavan değildir; ops/s esas.
**2ms condvar ara-yolu uygulanmayacak.** N60 dört dengeli çift tamamlandı;
normal41 kapısı **KALDI**, eşik değişmedi:

|Yol, geçen sorgu/41|Çift0|Çift1|Çift2|Çift3|Karar|
|---|---:|---:|---:|---:|---|
|Yeni try/seri varsayılan|40|38|38|39|KALDI|
|REFERENCE_WAIT=true geri dönüş|40|40|40|41|KALDI|
|SQLite FTS5 trigram|41|41|41|41|GEÇTİ|

Yeni defaultta toplam9 pair/sorgu kaçırması: timmy(0,1),görenler(1),
akarsu(1),korkaklığa(2,3),yüklük(2,3),güzeli zafer(2). Örnek: timmy
pair1 idle22,438→loaded45,239ms>sınır30; güzeli zafer pair2
30,692→61,808ms>sınır61,383. Gürültü veya belirli bir motor nedenine atıf
yapılmadı. Default kullanıcı kararıyla korunur; bu tur sonraki işe geçilmedi.
253 default+161 diagnostic test,fmt/iki clippy,CRC/oracle,önce/sonra3'er
kill/reopen ve frozen eski okuyucu GEÇTİ. 1476 faz satırında60–88 örnek;
sayısal p95=max olan satır0; 15 normal child exit0. Corpus/0.1fixture/frozen ikili hashleri aynı;
reset/yeniden ingest/DB kopyası yok. Yeni override'sız default ve true geri
dönüş bekleme/iptal/aynı sonuç yolu test edildi.
Bu tur yazma çıktısı da saklandı: pair1 default throughput kontrolden düşük;
önceki SIDE-COST4/4 tüm-pozitif sonuç yeniden gerçekleşmiş sayılmadı.
CPU/RAM bu tur yeniden ölçülmedi; önceki bilinen bedellerin kabulü devam ediyor.
[Ölçüm raporu](HYBRID-DEFAULT-50K-20261102.md). Reclaim default kapalı;
geniş negatif/case34,signed-zero,yazma/bakım,disk/sorguRAM açık.100lü/B/C,
2,6sn,WAL handle/File::open,zx iyileştirmesi ve diğer onaysız işler başlamadı.

Aşağıdaki kayıtlar önceki turların tarihsel sonuç ve kararlarıdır.

31 Ekim yan maliyet bloğu **TAMAMLANDI**. Kullanıcı kararıyla yazma/CPU/RAM
birlikte ölçülüp raporlandı; sonraki çalışma başlamadı. Motor kaynakları ve
format/bütçe değişmedi. `REFERENCE_WAIT=true` varsayılan; prototip diagnostics
opt-in. Maske+capped delta korunuyor. **2 ms bekleme uygulanmayacak.**

|Ölçüm|Before → after / fark|Mevcut kapı|
|---|---|---|
|N60 yazma paired throughput Δ%|+15,444 / +4,157 / +2,156 / +0,875|Korunum≥%75 ve SQLite pooled üstü GEÇTİ|
|N60 pooled throughput ops/s|322,471 → 341,188; SQLite235,920|—|
|Commit pooled p95/p99/p99,9 ms|4,372/14,171/22,362 → 3,902/9,568/20,938|20/50/100ms GEÇTİ; max bilgi|
|Altılı4R zx normal p95 ms|1055,256 → 1386,805 (+%31,419)|Artmama KALDI|
|Full41+writer zx diagnostic CPU ms/query|559,648 → 602,093 (+%7,584)|Artmama KALDI|
|D ingest peak / temiz idle private MiB|14,63–16,61 / 2,25–2,29|60/15MiB GEÇTİ|
|Dört paired4R+W peak private ΔMiB|+1,527 / +2,145 / +4,176 / +3,332|Artmama KALDI|

Yazma ve normal41 okuma verileri ESTIMATOR N60 dört çiftinin hamlarıdır;
CPU ve RAM bu tur yeniden ölçüldü. Altılı mix 1R/4R60 örnek, dört çift;
full41 profilli1R/4R/loaded≥60 örnek, dört çift. the zx ayrı bilgi amaçlı.
Normal p95 ile diagnostic CPU ayrı; CPU caller+joined child thread toplamı,
profil overhead dahil. RAM motor prosesi; model/oracle/history/profil dışarıda.
Eski/new, her pair, min/medyan/max, SQLite oranları ve bütün örnekler korunur.
[Tek sayfa:41 sorgu + maliyetler](SIDE-COST-SUMMARY-50K-20261031.md) ·
[Tam tablolar, kapsam ve ham kanıt](SIDE-COST-50K-20261031.md).

251 default +159 diagnostic test,fmt/default+diagnostic clippy,oracle,
reset öncesi/sonrası3'er kill/reopen ve frozen eski okuyucu GEÇTİ.
40 CPU,32 altılı,48 RAM/oracle child normal exit0. Source/corpus/0.1 fixture
SHA aynı. Genel okuma A önceki N60 sonucuyla KALDI; kapı/eşik değişmedi.
Yeni optimizasyon veya varsayılan değişikliği yapılmadı. Reclaim default
kapalı; case34/geniş tarama, signed-zero, yazma/bakım/disk/sorguRAM açık.
4R+100lü,B(Frunner anahtarı),C(500 drain),2,6sn,WAL handle,format,256KiB,
ön filtre,Blok3/4,C ABI,gerçek-soğuk,uzun snapshot ve100k başlamadı.
Aşağıdakiler önceki turların tarihsel kayıtlarıdır.

31 Ekim kapanış: **örnek kalitesi GEÇTİ; motor A kapısı KALDI.** Aynı 50k/881756DA…
corpus, dört dengeli çift; 492 sorgu satırı / 1476 faz satırında 60–85 gerçek örnek.
P95 artık max rankı değil; sayısal p95=max olan satır 0. 1R/4R idle 60 örnek,
yüklü en az 60 aktif örnek; 16.384 commit alt sınırı gerektiğinde uzatıldı.
Motor kaynakları / frozen ikililer SHA eşit; varsayılan `REFERENCE_WAIT=true`,
tek try/seri yalnız diagnostics opt-in. Maske+capped delta korunuyor.

|Yeni tahminci, geçen sorgu /41|Çift0|Çift1|Çift2|Çift3|Karar|
|---|---:|---:|---:|---:|---|
|FDB kontrol|39|40|41|41|KALDI|
|FDB aday|41|41|40|40|KALDI|
|SQLite referansı|41|40|40|40|KALDI|

Adayda timmy 30,364 ms (82 örnek) ve isimli 34,047 ms (81) >30 ms; yakın fark
gürültü sayılmadı, eşik değişmedi. SQLite da yeni tahminciyle dört çiftte41/41
değil. N12 ham sonuçları aynen korundu; yeni/eskiler yan yana. Bu tablo tek
başına motor hatası veya gürültü nedeni kanıtı değildir; oturum/yerleşim ve
uzatılmış writer penceresi de farklıdır. [Tam p50/p95/max, örnekler ve kapılar](ESTIMATOR-50K-20261031.md).

251 test/fmt/clippy, her sorgu oracle, 3 kill/reopen ve eski okuyucu geçti;
15/15 normal child exit 0. Corpus/0.1 fixture ve kalıcı biçimler değişmedi.
**2 ms condvar tek bekleme uygulanmadı.** Yeni matristen sonra yalnız eski
profil sayaçları çevrimdışı incelendi: üreticisi/timmy/zx çekişmeli izinlerinin
%5–8'i 2 ms içinde alınmış; CPU/yazma kazanımı kanıtı güçlü değil. Tek tasarım
ve timeout/wall sınırı raporda; uygulama ayrı kullanıcı onayı gerektirir.

Yeni parent+child sorgu CPU / motor-only D RAM koşusu yapılmadı; önceki
CPU/loaded RAM artışları kapanmış sayılmadı. Reclaim default kapalı;
case34/geniş tarama yerleşimi,signed-zero,yazma/bakım/disk/sorguRAM açık.
4R+100lü,B(Frunner anahtarı),C(500 drain),2,6sn,WAL handle,format,256KiB,
ön filtre,Blok3/4,C ABI,gerçek-soğuk,uzun snapshot,100k başlamadı.
Bu ölçüm bloğunda duruldu. Aşağıdakiler önceki turların tarihsel kayıtlarıdır.

30 Ekim kapanış: **hibrit200 sonrası tek try/aynı caller seri prototipi KALDI;
varsayılan yapılmadı, bu adımda duruldu.** Kabul edilmiş merge maskesi ve capped
delta kazanımları korundu. A dört çiftte kontrol38/37/38/40, aday34/36/38/36;
41/41 yok. İzin beklemesi kalktı ve üreticisi/timmy hızlandı; fakat pooled yazma
331,78→297,29 işlem/sn (−%10,40), geniş4R zx895→994ms, profilli loaded zx
parent+child CPU472→523ms. D ingest14,52–15,44MiB/fresh idle2,25–2,30MiB geçti;
aynı proses4R+yazıcı peak private32,37→36,24 ve30,77→33,50MiB arttı.
251 default+159 diagnostic test/fmt/clippy, oracle/cancel/snapshot/CRC,
3'er kill/reopen ve eski okuyucu geçti. Normal child kapanışlarının tamamı0.
Yeni yol yalnız diagnostics scope ile opt-in; eski hibrit bekleme varsayılanı,
exact/serial, izin/bellek muhasebesi ve biçimler aynı. [Kapı tablosu ve bütün ham
kanıt](HYBRID-SERIAL-50K-20261030.md).

|Güncel kapı / açık iş|Durum|
|---|---|
|Kabul edilmiş maske + capped delta|KORUNDU|
|Tek try/seri prototip A|KALDI:34/36/38/36; yeni eşik yok|
|Yazma %75+SQLite korunum|GEÇTİ:%85,94 /SQLite%82,74; önce/sonra kötüleşmeme KALDI|
|Geniş tarama / CPU / loaded motor RAM kötüleşmeme|KALDI|
|D yalın ingest ve temiz idle|GEÇTİ; loaded RAM artışı ayrıca açık|
|Oracle / cancel / kill / eski okuyucu / tam test|GEÇTİ|
|4R+100lü, Frunner anahtarı,500 drain,2,6sn uç|BAŞLAMADI: A ve yan kapılarda duruldu|
|Yeni optimizasyon, WAL handle, format,256KiB,ön filtre|YAPILMADI|

Kısa açık işler: sorgu kabulü ve geniş tarama yerleşimi; **TR case34 kendisine
çıkacağını** izleniyor. **the zx** ayrı bilgi/CPU taraması, ana41 ve kapı dışında;
eski ishmael kapsam dışı. Reclaim varsayılan kapalı; disk/yazma-bakım/500 drain,
sorguRAM ve signed-zero owned/light tutarsızlığı açık. Blok3/4,C ABI,gerçek-soğuk,
uzun snapshot ve başka100k koşusu başlamadı. Başarısız adayın yerine ikinci bir
düzeltme uygulanmadı. Aşağıdaki kayıtlar önceki turların tarihsel sonuçlarıdır.

30 Ekim son durum: **Adım1/2 KABUL; A kapısı KALDI; D motor-only RAM GEÇTİ.** Dört no-reset çiftte FDB40/41,37/41,39/41,36/41. Idle üreticisi50,69–397,12ms(medyan227,18),timmy110,58–435,11ms(231,06); kaynağı yalnız gürültüye bağlanmadı. Gerçek profile p95 örneklerinde üreticisi326msnin290msi,timmy177msnin148msi ortak hibrit işçi izni Condvar beklemesi; term mutex≈0,003–0,007ms.1R/4R/few ve gerçek cache hit/miss/CPU/sequence tablosu var. Motor prosesinde aday ingest peak private15,18–15,39MiB,fresh idle2,30MiB(60/15kapıları geçti);runtime+tek giriş buffer dahil,model/oracle/history/profil/katalog dışarıda. RAM yük altıquery kapsamını kapatmıyor. Optimizasyon uygulanmadı;izin beklerken caller serial devam yalnız öneri.100lü/B/C/2,6sn/WAL handle başlamadı. Reclaim default kapalı;case34/geniş negatif yerleşim,signed-zero,yazma/bakım vequeryRAM/disk açık. [Kapı tablosu,kanıt ve tek öneri](READ-ADMISSION-RAM-50K-20261030.md).

|Bu tur|Karar|
|---|---|
|Adım1/2|KABUL|
|A4 dengeli çift|KALDI:40/37/39/36 sorgu geçti;41/41yok|
|Stage profiling,E|TAMAMLANDI;permit beklemesi ölçüldü|
|D yalın motor process ingest/idle|GEÇTİ:8/8kol|
|Düzeltme|UYGULANMADI;onay bekleyen tek öneri|
|100lü/B/C/2,6sn/WAL|BAŞLAMADI|

Aşağıdaki kayıtlar tarihsel sonuç/kararlardır.

Yeni kullanıcı kararı (30 Ekim): **Adım 2 KABUL**, Adım 1 kabulü korunuyor. A kapısı gevşetilmedi. Bu tur1) aynı slot/ikiliyle4 dengeli FDB/SQLite çiftinde idle yayılımı,2) gerçek request-local mutex/permit/cache/CPU aşama profili ve E karşılaştırması,3) yalnız kanıtlı öneri,4) bunlardan bağımsız motor-only RAM D. Optimizasyon uygulanmayacak. A41/41 olmadan100lü/B/C/2,6sn yok; WAL handle değişimi ayrıca sorulmadan yok. Çalışma sürüyor; aşağıdaki sonuçlar önceki oturumun kaydıdır.

30 Ekim güncel: **Adım1 kullanıcı kabulü korundu; capped delta uygulandı ve ayrı ölçüldü. A4R+tekli sorgu kapısı KALDI (39/41 geçti); duruldu.** Üreticisi idle79,98→loaded288,70ms (sınır159,97); timmy86,67→199,13ms (173,34). FDB throughput%91,40 /SQLite%71,10 ve commit4,90/16,02/23,26ms p95/p99/p99,9 GEÇTİ; max48,48ms,>100ms0.249 test/fmt/default+diagnostic clippy,oracle/kill/eski okuyucu geçti. Yazmasız maske sayıları gerileme/gürültü diye sınıflanmıyor: neden atfı kanıtlanmadı. Yeni yazmasız maske kapı koşusu yapılmadı; delta-only 1R/4R ayrı ölçüldü. Motor-only RAM D ölçülmedi; benchmark process RAM o kapı değildir.100lü/D/B/C/E/WAL düzeltmesi başlamadı. Biçim/256KiB/default exact/serial,full shadow/pin/CRC aynı; yeni100k yok. Reclaim default kapalı. Yazma/bakım, arama regresyonları/case34, disk/RAM/eşzamanlı yük,signed-zero,500 drain ve eski2,6sn uç açık. [Güncel kapılar ve kötü sonuçlar](CONCURRENT-DELTA-1-50K-20261030.md).

| Güncel kapı | Durum |
|---|---|
|Adım1 maske|KABUL, kullanıcı kararı|
|Delta oracle/CRC/signed-zero/cancel/pin|GEÇTİ|
|4R+tekli sorgu|KALDI:üreticisi,timmy;39/41 geçti|
|Tekli throughput/tail|GEÇTİ:%91,4;23,26ms p99,9|
|100lü, motor-only RAM D, B/C/E,WAL|BAŞLAMADI: A kapısında duruldu|

Aşağıdaki kayıtlar önceki kararların tarihsel kaydıdır.

29 Ekim güncel — **SONRADAN REVİZE:** kullanıcı eski sonuçları gördükten sonra sorgu/uzun-tekli kapılarını değiştirdi. Mevcut ham veride sorgu41/41 GEÇTİ; uzun tekli p99,9 kontrol43,68/yüklü44,30ms, >100ms3/4 adet (%0,00916/%0,01221). Eski KALDI tabloları aynen korunuyor. Throughput FDB%80,11 /SQLite%73,97; Dirty500291–292ms,4,32–4,44MiB geçti. 1–4 profil tamamlandı: hızlı case0/3 aktif delta taraması,case39/40 posting/cache beklemesi; büyük yeni commit uçlarında WAL handle açma çağrısı baskın. Eski74,84/125–200ms uçlarla aynı neden oldukları bilinmiyor. [Eski/yeni kapılar ve bütün ölçülen profiller](WRITE-REVISED-PROFILE-50K-20261029.md). **4R+100lü yeni arama kapısı KALDI:16/41.** Tamamlanan tek dengeli çiftte case0 74,36/case3 84,76ms; throughput FDB%100,17 /SQLite%72,18 geçti.100lü p95 35,49–37,72ms ama max2,60–2,67sn;4R process peak private162,41MiB(model/oracle/history dahil). Durma kuralıyla ek SQL kolu amaçlı sonlandırıldı; sonuçlara katılmadı ve slot aborted_requires_owner_reset işaretlendi.100lü ayrı profil/500lü drain ve Frunner anahtarı BAŞLAMADI.3 kill/reopen+eski okuyucu ve testler geçti. Raporda capped delta ilkN erken durma tasarımı yalnız öneri; uygulama yok. Optimizasyon yok; snapshot.mask düzeltmesi ayrı onay bekliyor. Aynı881756DA ilk50k,sabit slotlar; source/private/,kalıcı biçim,256KiB ve varsayılan exact/serial aynı. 100k/ön filtre/Blok3/4/C ABI/gerçek-soğuk/uzun snapshot yok. Önceki sonuçlar aşağıda tarihseldir.

| Güncel, sonradan revize kapı | Durum |
|---|---|
| A: hızlı≤30ms; diğerleri≤2×idle | GEÇTİ:41/41 mevcut ham veri |
| B: uzun tekli p95/p99/p99,9≤20/50/100ms | GEÇTİ: kontrol43,68/yüklü44,30ms p99,9 |
| Dirty500 /throughput | GEÇTİ, aynı sonuçlar |
| İstenen1–4 profil | TAMAMLANDI; optimizasyon yok |
| 4R+100lü, yeni A kapısı | KALDI:16/41; case0 74,36/case3 84,76ms |
| 100lü ayrı profil/500 drain/Frunner anahtarı | BAŞLAMADI: yeni100lü kapısında duruldu |

Aşağıdaki tablo kapı revizyonundan önceki tarihsel karardır.

| Bu tur iş | Durum |
|---|---|
| Kısa tekli commit/görünürlük, yeni p99 kapısı | GEÇTİ |
| Dirty500 strict-open ve idle | GEÇTİ |
| 4R+tekli: her sorgu p95 kapısı | KALDI: 16/41 |
| 4R+tekli: throughput ≥%75 ve SQLite üstü | GEÇTİ: %80,11 / %73,97 |
| 4R+tekli: commit 20/50/100 ms | KALDI: max 199,93 ms |
| 4R+100lü / 100lü profil / Frunner anahtarı | BAŞLAMADI, önceki kapıda duruldu |

Öncelikli açık iş: sequence eşlemeli arama-içi maliyet profili ve uzun tekli uçlar. Admission süreleri ayrı ölçüldü; melez içi cache/permit beklemesi ayrıştırılmadı. 4R process peak private 112,64–114,88 MiB; motor+katalog/oracle/history dahil, saf motor payı ölçülmedi. Revizyon geri kazanma varsayılan kapalı. Ek gözlem sınırı: ilk recovery aracının tüm dosya envanteri assert’i oracle sonrası kaldı; başlangıç listesi saklanmadığı için dosya farkı belirlenemedi. Aynı DB’de aşama envanterli ayrı tekrarın canlı kaynak/hash, kill ve eski okuyucu kontrolleri geçti; ilk assert’in açıklaması kanıtlanmış sayılmadı.

29 Ekim sonuç: **posting sayfası + ilerleyen cursor uygulandı; melez N=50
arama kapısı 37/37 GEÇTİ.** [Tam37 sorgu p95/CPU/SQLite ve kötü sonuçlar](POSTING-PAGES-50K-20261029.md).
Aynı 50k DB, iki dengeli sıra,20 örnek/yol: yanıklarda 751,58→133,53ms,
külliyatı 569,47→105,04ms, ormanların 877,46→119,86ms,
çalışmalarıyla 768,32→78,26ms, kısım dişli 709,20→136,81ms,
kendisine çıkacağını 666,37→106,50ms; İnternetten hazinem 76,62,
oyuncudur atlanta 59,87, geldiği buldu 37,90ms. Exact/serial ayrıca ölçüldü.

Kök neden aynı 50k seri tanısında: yanıklarda556367 adet4B probe→250 sayfa
okuması;5013 doğrulanan aday aynı. Ara page-only denemesi103–110bin tekrar
okumada iki sorguda kaldı; ilerleyen konum bu yüzden eklendi. Bütçeler
256KiB legacy /8MiB serial first-page /512KiB worker aynı; optional alan
zorunlu cursor'lardan sonra ayrılır. CRC/range/sıralı-ID kontrolleri korundu.
Temiz idle private2,129MiB; sorgu process peak katalog/model/oracle dahil
yaklaşık34,63MiB, eski max34,84MiB. Kalıcı dosyalar değişmedi.

**Kalan CPU kapısı:** büyük melez, yeni serial capped'e göre+%6,06
(+0,09375ms/çağrı),+%5 sınırında KALDI. Diğer pozitifler+%1,81/+%3,95.
Gürültü/toleransla kapatılmadı. Negatif yeni mutlak/+%10 kuralı GEÇTİ;
tarihsel qzxkvwnever+0,2435ms artık GEÇTİ. Melez200/cancel opt-in,
varsayılan exact/serial; join/CRC reuse/reclaim default kapalı.

[Paralel test deadlock'u](PARALLEL-TEST-DEADLOCK-20261029.md) çözüldü: test global kaynak kilidini
tutarken başka DB fallback'i 14MiB bütçeyle o kilidi bekliyor, testin 6MiB
girişi bloklanıyordu. DB'ye özel worker pause ve dört iznin tamamını tutan
admission testiyle düzeltildi. Üretim pool/kilitleri artırılmadı;243 default
paralel test+149 diagnostic/fmt/clippy geçti. Oracle, Pending kill/reopen,
eski okuyucu 50k GET+41 sorgu ve 0.1 fixture koruması geçti.

100k **yeni kullanıcı-kırpılmış max200KB corpus BEKLİYOR**;256KiB entry
sınırı değişmedi. Yeni dosyada audit/oracle yenilenecek; private/ okunmayacak.
Aktif sabit slotlar aynı eski/onaylı corpus'un50k FDB+SQLite DB'leridir.
Açık işler: CPU+%5 kararı; yeni corpus 100k;50k yazma/bakım profili, tekli,
dirty500,4R+yazıcı,100'lük commit/RAM; uzun snapshot ve gerçek-soğuk cache;
case34/parçalı geniş tarama ve normal light/owned signed-zero farkı.
Format/ön filtre/Blok3/4/C ABI/dış entegrasyon yok. Önceki sonuçlar tarihseldir.

| Güncel kapı | Durum |
|---|---|
|37-case melez N50 arama|GEÇTİ 37/37|
|Negatif mutlak/+%10|GEÇTİ|
|Pozitif CPU+%5|KALDI: büyük +%6,06 (+0,094ms)|
|Idle /kontrollü sorgu bütçeleri|GEÇTİ|
|Oracle /CRC /kill /eski okuyucu|GEÇTİ|
|Paralel test deadlock'u|ÇÖZÜLDÜ; seri moda kaçılmadı|
|256KiB entry sınırı|AYNI|
|100k yeni max200KB corpus|BEKLİYOR|


28 Ekim güncel sonuç: **50k capped N=50 arama KALDI; 100k FDB ingest KALDI;
bağımlı aşamalar durdu.** [Türkçe corpus raporu](TRWIKI-SCALE-20261028.md).
50k iki dengeli kolda: ingest 38,44–39,13sn, disk 300,84MB, temiz idle private
2,23MiB altı, ingest peak 19,95MiB altı, strict-open p95 281,83 ms: RAM/açılış
kapıları geçti. Melez arama 37 kapılı sorgunun 9'unda kaldı (yanıklarda 582ms,
külliyatı 459ms). Exact ayrıca raporlandı; varsayılan exact/serial değişmedi.

100k ingest, tek encoded entry 256 KiB sınırında durdu: 66498 numaralı text 444345B.
İlk 66000 belge/sequence 132 tutarlı; reddedilen 500 anahtar görünmez. Corpus
kırpılmadı, owned fallback/limit/format değişimi yok. SQLite 100k iki bağımsız
ingest/disk/RAM/41-case tekrarı tamam; tam 100k dengeli A/B ve FDB açılış/arama
ölçümü yok. 444KB cancel ölçülemedi. [Aktif slot kimliği](benchmarks/active-benchmark-slots.json) artık FDB 66000
commit + SQLite 100k; eski kitap-DB slot pointer'ları güncel değildir.

Tanı: 66000 commit'te yanıklarda 380033 adet 4B posting probe'u, seri tanı
süresinin %70,58'i; metin doğrulama %20,32, payload CRC %0,66. Sonraki aday
biçim değiştirmeden posting okuma isteğini azaltmak; henüz uygulanmadı.
Oracle, eski okuyucu ve Pending kill/reopen geçti. İlk paralel test paketi
takıldı/durduruldu; sebebi açık. Seri tekrar ve fmt/clippy geçti; ayrıntı raporda.

Açık sıra: bu iki engel için kullanıcı kararı → 50k tekli/dirty500/4R+yazıcı/
100'lük commit-RAM kök nedeni → uzun snapshot/maks ömür → gerçek-soğuk cache.
Case34/parçalı geniş tarama, sorgu RAM'i, signed-zero normal light/owned farkı
ve paralel test takılması açık. Melez200+cancel opt-in; join/CRC reuse ve
reclaim default kapalı. Ön filtre/format değişimi, Blok3/4, C ABI ve dış proje
entegrasyonu yok. Testten kalan 6729B Temp temizliği otomatik denetimce reddedildi.
Aşağıdaki eski karar ve sonuçlar tarihsel kayıttır.

| Güncel kapı | Durum |
|---|---|
|50k temiz idle≤15MiB / ingest peak≤60MiB / strict≤1000ms|GEÇTİ|
|50k capped N50: ortak≤30ms, diğer≤150ms|KALDI: melez9/37|
|Bol-pozitif melez CPU≤serial+%5|GEÇTİ: en kötü+%3,46|
|Negatif melez p95≤4 işçi+%10|KALDI:0,369→0,612ms (+0,244ms)|
|100k FDB ingest|KALDI: tek kayıt 256 KiB|
|100k FDB open/query /444KB cancel|BLOKE, ölçülmedi|
|SQLite 100k bağımsız iki tekrar|TAMAMLANDI|
|Oracle / eski okuyucu / Pending kill-reopen|GEÇTİ: ölçülen kapsamda|
|fmt / clippy / tek-thread test tekrarları|GEÇTİ; ilk paralel hang açık|



28 Ekim son kullanıcı kararı ve ölçüm: [melez/cancel raporu](HYBRID-CANCEL-50K-20261028.md).
**200 adaylı melez REDDEDİLDİ / kapı KALDI; burada duruldu.** Aynı eski50k,
iki dengeli FDB/SQLite sırası; negatif p95 serial233,912 /4 işçi84,412 /
melez89,896ms:4'e göre+5,484ms/+%6,50. CPU1000-query blokları harpoon melez
+%1,93, presumption−%1,74, darcy eşit; yeni tolerans eklenmedi. Positiflerde
93/160/92 aday ve worker0; negatifte7563 toplam, serial prefix tekrar okunmuyor.
Holmes elementary melez64,895ms/serial36,478ms; kötü sonuç korunur.

Query cancel240/240 çalışan sorguda Cancelled; pooled p950,4108ms,
max1,4362ms (sıcak2–50KiB kitap fixture). Seri/4/melez/exact4,32/256
candidate-start witness. Gerçek-soğuk I/O,200–444KB yeni TR metinleri ve
Pending background açılış cancel latency'si ölçülmedi. Senkron I/O zorla
kesilmez. Melez/cancel API opt-in; normal search exact/serial ve search_first
serial/opt-in, join/CRC reuse default kapalı. Aktif delta signed-zero exact
uyumsuzluğu yeni iptal yolunda düzeltildi; son239 test/diagnostic145/fmt/clippy/
compat/kill geçti. Mevcut normal light/owned exact signed-zero eşitliği farklı;
semantiği birleştirmek ayrı açık iş, bu tur normal davranış değişmedi.

**Yeni corpus kullanıcıdan geldi:** D:/frunner-corpus/trwiki-100k/.
100k kayıt/100k unique body, CRC/SHA/anahtar-link kimliği doğrulandı.
[Türkçe41-case offline3/4-gram aday/gerçek analizi](TRWIKI-OFFLINE-20261028.md):
100k çalışmalarıyla10755/505 (21,30×),4-gram4155/505; uygulama yok.
Kaynak yalnız okundu, private/ okunmadı, gövdeler kırpılmadı/çoğaltılmadı.
Veri Türkçe wiki, kod/PDF/DOCX karışımı sayılmaz. Eski havuz da korunur.
**Yeni corpus'ta DB ingest/query/open henüz başlamadı:** melez kapısı
geçmediğinden slotlar resetlenmedi. Sonraki aşamaya geçmek için kullanıcı kararı.

Açılış yeni hedef50k ilk arama≤1000ms,100k≤2000ms. Eski300ms kapısı
kullanıcıca değiştirildi; önceki306–757ms aynı kitap fixture'ına ait tarihsel
sonuç, yeni corpus'ta GEÇTİ sayılmaz. **Kaynak başına lazy yapılmayacak;
doğrulama atlanmayacak.** Ön filtre/bitset/position uygulaması yapılmayacak;
yalnız offline oranlar. Key sırası kabul; {:016x}|yol ve mtime değişiminde
atomik delete+insert;1007 bayt sonrası uzun yol stratejisi Frunner kararı.

Açık sıra: bu kapının kullanıcı kararı → yeni corpus50k/100k temel ölçümler ve
yeni açılış sınırları → kalan tekli/dirty500/4R/100'lük commit-RAM profili →
uzun snapshot/maks ömür ve gerçek-soğuk. Yazma/bakım/diskte önceki kabul edilen
10k kazanımları korunur; yeni corpus'a otomatik taşınmış sayılmaz. Case34,
geniş/parçalı okumalar, sorgu RAM'i ve4R throughput izlemeleri açık. Reclaim
default kapalı. Biçim değişikliği, Blok3/4,C ABI ve dış proje entegrasyonu yok.
Aşağıdaki eski kararlar/takvim tarihsel kayıttır; son karar bu giriştedir.


28 Ekim son durum: **capped N=50 ve exact deneyleri uygulandı; hızlı açılış
prototipi KALDI, duruldu.** [Arama raporu](CAPPED-EXACT-50K-20261028.md): iki dengeli
FDB/SQLite çifti, aynı50k/model. CRC korunan exact4 p95 max141,766ms; capped4
max99,831ms:150ms kapısı GEÇTİ. Serial capped negatif288,635ms: KALDI.
4 işçi CPU tüketimini yükseltiyor; pozitiflerde serial capped daha az aday okur.
Join ve CRC reuse tek başına kapıyı geçmedi, default yapılmadı.

Yeni opt-in Rust API `search_first[_with_execution]`, dürüst `Exact/AtLeast`
total ve snapshot desteği. Normal exact/strict, WAL/manifest/payload/SEG05
biçimleri korunur. [Anahtar sırası/ters-mtime notu](KEY-ORDER-FIRST-N-20261028.md).
[Ön filtre maliyet/aday analizi](PREFILTER-OPTIONS-50K-20261028.md): yalnız offline
analiz, **format değişikliği uygulanmadı; uygulama kullanıcı onayı bekliyor**.
4-gram adayları transubstantiation7563→0, holmes elementary4620→530; yaklaşık
+599MB ham posting tahmini. Trigram bitset mevcut posting presence bilgisini
tekrarlar; ek yanlış-pozitif eleme sağlamaz.

[Hızlı oturum tasarımı](CAPPED-SEARCH-FAST-OPEN-DESIGN-50K-20261028.md) onaylı;
yeni kapı oturum dönüşü değil **ilk kullanılabilir arama≤300ms**. Yeni
`OpeningDatabase` prototipi kaynak/SEG05 dizin/indeks CRC'yi birlikte en fazla4
işçiye taşır; ilk sonuçtan önce bütün strict kontrolü bekler. Pending yazı API'si
yok; cache yok/bozuksa ERR_REBUILD, kaynak ve cache sessizce onarılmaz.
İlk cevap **306,268–756,744ms**; her sorguda4 örneğin p95'i300ms üstü:
**KALDI ve duruldu**, sonraki50k işlerine geçilmedi. Oturum17–23ms
Pending döner; bütün strict kontrolü bitmeden sonuç dönmez.
[İlk cevap/tam kontrol/CPU/bellek ve kötü örnekler](BACKGROUND-OPEN-50K-20261028.md).
Default237 test, diagnostic143 lib, fmt/clippy/no-default/all-features ve native
kontrolleri geçti.50k yeni API38-case, Pending kill/reopen ve donmuş eski
okuyucu50k/100 deleted/38 original query geçti.0.1/corpus/source/model SHA aynı.
Kaynak başına gerçek lazy index/öncelikli kontrol henüz uygulanmadı; başarısız
kapı nedeniyle yeni düzeltme için kullanıcı kararı bekleniyor. Varsayılan yapılmadı.

50k tekli commit → dirty500 →4R+yazıcı →100'lük commit p95/RAM profili →
2c uzun snapshot/maks ömür →2b gerçek-soğuk cache sırası açık.100k gerçek
dosya corpus'unu kullanıcı sağlayacak; kitap havuzuyla100k koşusu yok.
Reclaim default kapalı. Case34, zx/the zx/parçalı1112→2013 read, sorgu RAM'i,
4R throughput≥%80 ve quixote whale/the5000 izlemeleri açık. Önceki Blok1
yazma/bakım/disk kapıları kabul edildi;50k'ya otomatik taşınmış sayılmaz.
Blok3/4, C ABI ve dış proje entegrasyonu başlamaz.

Aşağıdaki eski5× kapısı ve sonuçlar tarihsel kanıttır; yeni mutlak kapı
yaygın≤30ms, orta/nadir50k≤150ms / gerçek100k≤300ms. SQLite güncel aynı-model
[slot pointer](benchmarks/block2-query-open-50k-20261028-v1-slot-sqlite.json).

28 Ekim: **Blok1 kabul edildi. Blok2, ilk 50k kontrol kapısında KALDI ve durdu.**
[Güncel kapı tablosu, bütün 38 sorgu ve ham kanıt](BLOCK2-SCALE-50K-20261028.md).
İki dengeli FDB/SQLite tekrarı, aynı mevcut ilk 10k/50k ve sabit slotlar:

- 50k FDB temiz idle private max **4,203 MiB**, ingest tepe **20,246 MiB**;
  ortak the/man/he ve sayfalarında pooled p95 max **7,392 ms**: GEÇTİ.
- Ingest+bakım **65,365–76,628 s**, SQLite **163,807–206,204 s**;
  disk **1754,921 MB / 2906,251 MB**. Temiz sıcak strict-open FDB **813–815 ms**;
  SQLite açılışı aynı kaynak doğrulama sözleşmesine sahip değil.
- **15/38 pooled p95**, 10k→50k için 5× sınırını aştı: KALDI.
  Beagle **16,589→109,066 ms (6,575×)**; harpoon **53,917→352,960 ms (6,546×)**.
  Corpus frekansı ve case37'de boş sayfanın 50 hit'e dönüşmesi bazı artışları
  açıklar; tüm aşımın kök nedeni henüz aşama profiliyle ölçülmedi.
- Tam payload/version ve sorgu oracle'ları, dört gözlenmiş 50k kill/reopen,
  eski 24 Ekim okuyucuyla 50k get/38-case, **233 test / fmt / clippy** geçti.
  İlk merge fixture'ı merge başlatamadı; kapsam sayılmadı, retry ve ayarı
  raporda. Python cp1252 metadata okuması iki Unicode sorguyu bozdu; açık UTF-8
  düzeltmesi ve tüm sayısal sonuçları aynı kalan v2 audit raporda korunur.
  Kill sonrası tek idle çağrısı/kısa pin ve eski okuyucu yeniden geçti;
  unreferenced kaynak ve scratch artık 0 byte. Bu, 10dk/4R ölçümü değildir.
- **100k, gerçek-soğuk, 10dk snapshot/maks ömür API'si başlamadı.** 50k tekli
  commit, dirty500, snapshot+yazıcı ve 100'lü commit/bellek profili yapılmadı;
  durma kapısının ardından yeni kullanıcı kararı bekleniyor. Sonraki dar öneri:
  10k/50k posting, metadata/cache, payload/CRC ve text doğrulama aşamalarını
  ayırıp artışın nedenini bulmak; henüz motor optimizasyonu yapılmadı.

Motorun 64 Rust kaynak SHA'sı kabul edilmiş Blok1 ile aynı; biçim, varsayılanlar,
corpus ve 0.1 fixture değişmedi. Reclaim varsayılan KAPALI; Blok3/4 ve C ABI
başlamayacak. Havuzda mevcut 100000 farklı gerçek kitap pasajı doğrulandı;
8 kitaptan örtüşen pencereler, 100k bağımsız dosya iddiası yok. Yeni corpus yok.
[Havuz kanıtı](benchmarks/block2-20261028-corpus-audit.json).
Case34 izleniyor; geniş zx/the zx, parçalı okuma1112→2013, önceki 100'lü4R
arama/RAM, yazma/bakımın kalan sınırları ve soğuk/uzun pin işleri açık kalır.
İlk N kullanımı yalnız ölçek bloğunun kullanıcı istisnası; diğer testlerde ilk10k.

27 Ekim son tur tamamlandı: [tek sayfa güncel kapılar](WRITE-HARDENING-GATES-10K-20261027.md).
Yeni≥%75/SQLite ölçütünde tekli önceki%77,22 ve yeni100'lü%76,59 (%61,23SQLite)
GEÇTİ.1c/1d iki30turda son1,107×/max1,199× disk; son600 tombstone, artık0byte,
oracle/kill/eski okuyucu geçti. Üç trace+üç trace-kapalı4096'lık4R koşuda0>50ms;
kapalı max29,022ms.419ms yeniden üretilmedi: nedeni kanıtlandı/düzeltildi denmez,
koşullu worker-handle değişikliği yapılmadı; sequence izleyicisi varsayılan kapalı.
Her adımın ayrı7kill'i (21toplam),son233 test/fmt/clippy geçti. Format/corpus/0.1
değişmedi;Blok2/3/4,C ABI için yeni onay beklenir.
**Açık kötü sonuçlar:**100'lü4R'de20/38 sorgu eski2× sınırının üzerinde;proses
peak private77,94MiB (harness/oracle dahil);100'lücommit p95≈1004ms,max1110ms.
Case34,zx/the zx,sorgu RAM'i,soğuk yük ve uzun pin/geçici disk açık. Bu aşım ve
bellek bileşenleri profillenmedi; throughput geçti diye kapatılmadı.
Raporlar:[30tur](RECLAIM-IDLE30-10K-20261027.md),[sequence](WAL-SEQUENCE-PROFILE-10K-20261027.md),
[100'lük](HUNDRED-PAIR-10K-20261027.md). Aşağıdaki devam/beklenti satırları tarihsel durumdur.

27 Ekim yeni30tur sonucu: [1c/1d GEÇTİ, gözlenen kapsam](RECLAIM-IDLE30-10K-20261027.md).
İki FDB koşusunda bakım sonrası max1,199×/son1,107×; metadata tepe1201,
son600 tombstone; ölü payload son29,75MB. Yeni7kill/eski okuyucu/pin geçti,
artık0byte. Motor src SHA önceki nihai kodla aynı. Bakım72,5–74,1s/30tur ve
geçici disk örnekli1,45–1,47× maliyeti saklanmadı;30tur sonsuz garanti değildir.
Şimdi sequence profili;100'lük tek çift nihai motor üzerinde. Blok2/3/4,C ABI kapalı.

2026-10-27 son kullanıcı kararı: [güncel tek sayfa kapılar](WRITE-HARDENING-GATES-10K-20261027.md).
1b tekli sınırı **≥%75 ve SQLite pooled üstü** oldu: mevcut%77,22/%70,38
bu ölçüte göre GEÇTİ.100'lük grup tek çift ölçülecek. Öncelik gerçek10k/30tur
1c/1d: her tur2000 kesintisiz işlem, bir maintain_idle(), sonra2sn idle.
Motoru değiştirmeden yeni ölçüm başladı; kötü sonuçta düzeltme/sonraki adıma
girilmez. Sonra419ms için sequence eşleştirmeli profil ve gerekirse worker'da
reader handle hazırlığı; üç uzun koşu0 adet>50ms şart. Blok2/3/4,C ABI yeni
onaya kadar kapalı. Aşağıdaki%80 KALDI sonuçları tarihsel ölçüm olarak korunur.

2026-10-27 **Blok1 KALDI; kullanıcının durma kuralı uygulandı.**
[Sonuç ve bütün kötü örnekler](WRITE-HARDENING-10K-20261027.md),
[arka plan WAL kesiti tasarımı](WRITE-HARDENING-DESIGN-20261027.md).
İlk diagnostic768 koşusunda513. commit446,804ms;268,484ms indeks hazırlığı,
113,027ms source/index hazırlığı, worker drain0,0054ms. Bunlar diagnostic
build süreleridir; önceki379ms ile doğrudan A/B sayılmaz.
Arka plan prototipinin dört normal768 koşusu:0/3072 aşım,max26,366ms;
normal p95 bazı çiftlerde yükseldi. İlk20,555ms tek keşif koşusu ayrı korunur.
**1b tekli throughput KALDI:**%77,85/%76,94/%76,86; gözlenen3 çift pooled%77,22,
0 geçen.İlk iki başarısızlıktan sonra≥3/4 imkânsız olduğundan kalan koşular
durduruldu;100'lük throughput ve gerçek10k/30tur bu turda ölçülmedi. SQLite
iki tekli referans pooled%70,38; dördüncü çift sonucu uydurulmadı.
Ek4096'lık4R yükte915. commit419,587ms: genel uç gecikme sorunu kapanmadı.
Bu koşudaki max snapshot hazırlığı408,446ms; toplam WAL reader hazırlığı
151,845→587,413ms, fakat tek commit ile sayaç sequence eşleştirmesi yok.
Sonraki dar öneri: yeni WAL reader handle'ını worker'da hazırlamak ve
bakım aralığı kontrol≈0,3s/yük≈1,1s farkını alt aşamalara ayırmak.
4R pooled aramada case6/22 önceki2× sınırını aştı; her çiftin diğer kötü
sonuçları ham tabloda. Writer-owned max read wait7,361ms; private peak
58,23–60,50MiB (harness/oracle dahil), genel60MB hedefi geçmiş sayılmaz.
Tek idle çağrısı ve strict-open scratch temizliği eklendi; küçük30tur
tombstone testi gerçek10k sürekli yazı ölçümünün yerine geçmez. Son incelemede
scratch temizliği recovery flush/worker başlangıcından önceye taşındı;
kirli-open regresyon testi eklendi. Son kaynak232 test/fmt/clippy geçti;
nihai kill/reopen/eski okuyucu ve tek-idle cleanup kanıtı rapordadır.
Küçük WAL yolu ve revizyon reclaim varsayılan KAPALI; biçim ve0.1 fixture
değişmedi. Sonraki blok/C ABI/entegrasyona geçilmedi. case34, geniş zx/the zx,
parçalı tarama read sayısı, sorgu RAM'i ve gerçek-soğuk yük açık kalır.

2026-10-26 **Adım3: kısmi hedefler tutuldu; genel kapı KALDI.**
[Rapor/ham tablolar](SMALL-COMMIT-DIRTY-OPEN-10K-20261026.md),
[tasarım ve atomik sınırlar](SMALL-COMMIT-DESIGN-20261026.md).
Son kodda bütçe-miss sonrası sparse maskenin shadow coverage'ını yanlış
bildirmesi de segment bazında düzeltildi; v7 regression/oracle/kill geçti.
Yeni küçük WAL yazma yolu **varsayılan KAPALI**, açık
`set_streamed_wal_layer(true)` çağrısıyla denenebilir. Artımlı snapshot maskesi,
WAL read-handle yeniden kullanımı ve adresli düşük RAM recovery korunur.
Reclaim ve önceki query pruning deneyi de varsayılan kapalı.

- Opt-in normal tekli commit p95 update/delete/insert1,810/1,149/1,950ms;
  görünürlük p95≤2,089ms.226 test,7 normal kill+3 küçük-WAL sınırı ve eski okuyucu
  geçti. Kalıcı format/entegrasyon/C ABI değişmedi.
- **Asıl engel:**768'lik koşuda513. işlem eşik flush'ı nedeniyle379,050ms
  görünürlük;1/768 adet50ms üstü. P95 2,712ms; kötü örnek atılmadı. Sonraki dar
  hedef bounded aktif katmanı boşaltırken foreground source/index/manifest
  hazırlığını asenkron tasarlamak; tek seferlik maliyeti saklamak değil azaltmak.
- Dirty500 strict open294,576/285,147ms; idle private5,91/6,19MiB. Temiz idle
  private3,52–3,57MiB; normal ingest peak≤12,85MiB, helper16,39MiB,4R≤51,22MiB.
  Bunlar sıcak OS cache/n2 open ve ölçülen proseslerdir;300ms marjı küçük,
  gerçek-soğuk ve büyük/owned dirty frame tepesi için garanti yok.
- Son4R+writer38/38 her grup ve her çiftte2×/kısa sorgu+2ms içinde.
  quixote whale/the5000 izleme tekrarda tutuyor; kalıcı arama işi kapanmadı.
  **≥%80 throughput açık:** pooled tekli%76.65,100'lü%74.90.
  Boşta zx/the zx, parçalanma1.112→2.013read ve case34 izleniyor.
- Atomik sınırlar belgelendi; non-atomic `commit_streamed_chunks` ack sequence/
  chunk_sizes/partial failure döndürür. Aynı5000 işlem atomik reddedildi;
  helper263 parçayla8,078s/16,39MiB'de oracle geçti.
- Sürekli100'lük/fallback writer revision işini erteleyebilir. Üç100'lük grup
  sonrasında1sn idle+explicit bakım1,840s: ölü payload118,341→0,968MB.
  Yalnız1/3 çağrı başında worker hâlâ aktifti;3 gerçek iptal iddiası yok.
  Otomatik idle timer/sınırsız sürekli yazıda disk üst sınırı kanıtlanmadı.

Adım2 kullanıcı kabulü ve o adıma özel kapı kapanışı korunur. Önceki10/30tur
disk/bakım kabulü geri alınmadı, bu tur30tur yeniden ölçülmüş sayılmaz. Genel
query RAM, uzun snapshot pinleri/disk/geçici tepe ve gerçek-soğuk yük açık.
C ABI ve Frunner/SDB/Fundops entegrasyonu yapılmadı.


2026-10-26 kullanıcı kararı: **Adım2 kabul edildi; o adımın kapısı kapatıldı.**
Throughput%76–79 ve iki sorgu gerilemesi aşağıdaki ölçümlerde korunur;
açık izleme: (a)4R+writer `quixote whale` ve `the /5000/50`, (b)throughput≥%80,
(c)boşta `zx/the zx`, önceki parçalanma ve case34. Reclaim varsayılan kapalı.
**Adım3 başladı:** önce artımlı yayın maskesi; sonra düşük RAM'li küçük streamed
commit(p95≤10ms/görünürlük≤50ms), dirty500 open≤300ms/idle≤15MB, açık atomik
sınırlar ve non-atomic parçalı helper, sürekli writer sonrası boşta bakımın
yetişmesi. Oracle/kill/eski okuyucu zorunlu; C ABI kapsam dışı.


2026-10-26 **Adım2 snapshot prototipi: KALDI; Adım3 başlatılmadı.**
[Rapor/kapılar](SNAPSHOT-CONCURRENT-10K-20261026.md).
Hazır immutable görünüm kısa pointer kilidiyle ediniliyor; segment/aktif WAL
pinleri, son-reader GC, rewrite cancellation ve atomik epoch oracle çalışıyor.
Güncel kod9 snapshot testi dahil216 test geçti;7/7 yeni process-kill/reopen
ve24Ekim eski okuyucu geçti. Kalıcı biçim/protokol/entegrasyon değişmedi.

Dengeli v2, grup başına iki çift: writer throughput pooled tekli%75,96,
100'lü%78,68 (<%80); yalnız1/2 çift/grup sınır üstünde. Aynı4-reader boşta
tabanda38/38 geçti,1-reader tabanda9/38 ve10/38 kaldı. Son-release sayaç
yarışı `Arc::into_inner` ile giderildi; v3 ek yükte admission0/1520 bekleme,
writer-owned gözlenen tek bekleme max1,325ms, release max14,893ms.
v3 ek100'lüde case22 `quixote whale`7,678→15,691ms ve case32
`the /5000/50`3,628→8,023ms 2× kapısını aştı; **arama kapısı da açık**.
v3 ek koşu writer-only/dengeli throughput tekrarı değildir; v2 başarısızlığı
silinmedi veya v3 kabulü sayılmadı. Sonraki dar iş bakım/worker drain bedeli ve
yayın başına görünürlük hazırlığını ayrıştırıp artımlı hazırlama imkânını ölçmek.

Revizyon geri kazanımı **varsayılan KAPALI**. Önceki görünürlük adımının ±%5
kapısı yalnız o adım için kullanıcı kararıyla kapalı; geniş `the zx`
yerleşim/parçalanma1.112→2.013 read ve case34 **izleniyor**. Genel RAM/temiz
boşta15MiB, küçük commit/dirty500 açılış, query RAM, uzun snapshot pinlerinin
disk/RAM etkisi, geçici disk ve gerçek-soğuk yük açık. Önceki10/30tur disk ve
bakım kabulü korunur; bu tur bu ölçümler yeniden yapılmış sayılmaz. Sürekli
writer'ın revision işlerini iptal edip boşta bakıma ertelemesi Adım3 raporuna
bilinen sınır olarak taşınacak. C ABI bu işler bitmeden yapılmayacak.

2026-10-26 kullanıcı kararı: görünürlük raporu kabul; ±%5 pooled p95 kapısı
**bu adım için kapatıldı**, ek pruning reddi korunur. Revizyon geri kazanımı
varsayılan kapalı. Açık arama işleri: (a) geniş `the zx` taramalarında parçalı
yerleşim1.112→2.013 read, (b) case34 izleniyor.
Adım2 başlangıcındaki karar: ≤100ms mutlak kapı kaldırıldı. Yeni kapı her sorguda
loaded p95≤2×idle, idle<1ms ise mutlak artış≤2ms; 4 reader+1writer ve writer
throughput≥%80. Admission/release beklemeleri, model oracle, tam merge/rewrite,
pin/son-reader GC ve rewrite cancellation testleri zorunlu.
[Ön tasarım](SNAPSHOT-DESIGN-20261026.md). Sürekli writer'ın revision işlerini
iptal edip bakımı boşta zamana ertelemesi Adım3 bilinen sınırı olarak kalır.

2026-10-26 ayrı arama kapısı **KALDI: 6/37 pooled p95 +%5 sınırının üstünde**.
Maske zaten seed döngüsünde ölü ID'yi payload doğrulamasından önce eliyordu;
`the zx`: aday11.951 ID→1.951 hidden skip→10.000 canlı doğrulama;
referans10.183→183→aynı10.000. İstenen268,304MB aynı, ama aday2.013 read /
7.987 window hit; referans1.112 /8.888: yerleşim okuma pencerelerini parçalıyor.
Dar deney (boş segmenti önce atla, secondary küçük posting cache'ini maskeyle
temizle) canlı payload sayısını değiştirmedi; varsayılan kapalı kalır.
**Ek pruning deneyi reddedildi.** Aynı oturumda eski aday da referansa göre
6/37 sınır üstündeydi; yeni deney kendi eski adayına göre14/37 durumda
pooled p95+%5 üstünde çıktı. Başarı veya kararlı hızlanma diye kapatılmadı.
`zx`157,564→173,816ms (+16,252ms); diğer kalanlar zeuglodon+0,167ms,
mesopotamia+0,227ms, invertebrata+2,079ms, quixote whale+0,287ms ve uzun
negatif zx+0,0293ms. Küçük farklara kapı istisnası tanınmadı. Önceki24→6
değişimi tek başına deney kazancı sayılmadı; kontrol zamanları da değişti.
Ek10tur bakım13,111s, retained420,644MB (1,2004×); politika/eşik/kalıcı biçim
aynı. Case34 izleniyor. Arama kapısı geçmeden snapshot Adım2 başlatılmadı.
Snapshot'ın100ms mutlak maksimum kapısı için boşta başlangıç engeli de var:
bu matriste zx en kötü197,378ms. Kilit beklemesini kaldırmak bu tarama
maliyetini tek başına çözmez; 4 okuyucu+1 yazıcı koşusuyla geçilmiş sayılmadı.
[Yeni profil, mutlak farklar ve kanıtlar](REVISION-VISIBILITY-SEARCH-10K-20261026.md).

2026-10-26 kullanıcı kararı: bakım maliyeti adımı **kabul edildi** (12s hedefi
13,5–13,95s ile ölçümde tutulmadı; kabul bu farkı açıkça kapsıyor).
Revizyon geri kazanımı varsayılan **kapalı** kalır. Snapshot öncesi ayrı kapı:
case34 dışında 37 sorguda referansa göre pooled p95 +%5 sınırı; küçük sürelerde
mutlak ms farkı da raporlanacak. Önce posting/görünürlük/payload profili,
sonra görünürlük maskesiyle erken elemenin ölçülebilen ek imkânı araştırılır.
Kod zaten seed ID'sini payload doğrulamasından önce maskede eliyor; daha geç
eleme varmış gibi varsayılmayacak. Case34 izlenen maddede kalır.
Adım3 raporuna bilinen sınır: sürekli yazma, revision worker'larını iptal edip
bakımı boşta zamana erteleyebilir; bu koşulda kalıcı disk üst sınırı kanıtlanmadı.
Arama kapısından sonra Adım2 snapshot/4 okuyucu+1 yazıcı ölçülecek. Genel RAM,
küçük commit/dirty open ve gerçek-soğuk yük işleri açık; C ABI henüz kapsam dışı.

<!-- revision-reclaim-cost-20261025 -->
2026-10-26 maliyet kapısı **KALDI; varsayılan kapalı, Adım2/3 başlatılmadı**.
İki dengeli normal koşuda eski reclaim bakım toplamı35,351/36,679s;
aday13,950/13,500s:12s hedefi tutulmadı. Disk10. turda420,644MB (1,2004×),
önceki daha agresif reclaim357,954MB idi. Kaynak kopyası sırasında64 tek belge
commit örneğinde en kötü82,594ms; bu bütün CRC/posting/fsync/install evrelerine
varış üst sınırı değildir. Eşlenmiş sıcak yük okumalarında38/38 p95≤2×idle,
en kötü oran1,533×. Normal38 sorgunun24'ünde kontrol+%5 aşıldı; bu arama işi
kapanmaz. Case34 bu kez+%2,83; kullanıcı kararıyla **izlenen** kalır.
[Aşama profili, ham örnekler ve bütün kapılar](REVISION-RECLAIM-COST-10K-20261026.md).
Son diagnostic profilde pacing0; posting remap/akış yazımı4,127s (%32,78),
indeks yazma/açma2,051s (%16,29) en büyük kalan işler. Bakım pencerelerinde
29 posting stream /82,638 milyon giriş ID'si var; bu salt map lookup süresi
değildir. Sonraki öneri arama kapısını koruyarak bu işi azaltmak; eşik gevşetme
tek başına kabul edilmedi. 30 tur400,074MB (1,1417×), en yüksek bakım sonrası
1,2036×; son10 tur399,542–419,329MB aralığında. Süresiz plato garantisi yok.
90 normal/SQLite/uzun tur oracle'ı, yedi gözlenen kill/reopen ve eski okuyucu
geçti. İlk retirement-after hazırlığı hedefi normal merge'e kaptırdı; bu deneme
geçti sayılmadı, ayrı retry loguyla kapsandı. Kalıcı codec/0.1 fixture aynı.
Maliyet düşüşü daha az rewrite ve idle pacing kaldırılmasıyla geldi; tam ölü
tombstone0 kaynaklar çıktı yazmadan emekli edilir, writer yayımlanmamış işi
iptal ettirir. Sürekli writer altında bakım ilerlemesi/disk ve kaynak kopyası
dışındaki evrelerde en kötü yazma gecikmesi ayrıca açık. Yeni kalıcı biçim yok.

2026-10-25 kullanıcı kararı: önceki Adım1'in disk/30tur/oracle/kill kazanımları
**kabul edildi**. Case34 (ishmael offset130/limit1, önceki pooled p95+%9,77)
**izlenen** madde; tek başına snapshot'a geçiş engeli sayılmıyor.
Adım2'den önce yeni bağımsız kapı: 10tur bakım≤12s, disk≤1,3×;
rewrite altında tek commit p95≤100ms/max≤250ms, okuma p95≤2×idle,
38-case kontrol±%5, oracle/kill/eski okuyucu uyumluluğu.
Önce aşama profili, sonra ölçüme göre iyileştirme; politika varsayılan kapalı.
Snapshot/küçük commit ve dirty open/RAM, çok okuyucu, soğuk yük ve uzun vadeli
tombstone/geçici dosya temizliği açık kalıyor. C ABI uygulanmayacak.

<!-- revision-reclaim-20261025 -->
2026-10-25 sıralı kapı çalışması [revizyon raporunda](REVISION-RECLAIM-10K-20261025.md).
**Tarihsel ilk rapor kararı: Adım 1 KALDI; Adım 2 ve 3 başlatılmadı.**
Kullanıcı disk/oracle/kill kısmını sonradan kabul etti; yeni maliyet kapısı
yukarıdadır. Ölü payload teşhisi kesinleşti:
kontrolün ilk beş ~53–54MB segmentinde payload %100 ölü; ikili toplamları
64MiB merge sınırını aşıyor. Seçim ölü ağırlığına bakmıyordu.
Tek segment rewrite prototipi mevcut codec/posting ve Weak/pin yollarını kullanır.
İki dengeli 10 tur kıyasında retained 876,347→357,954MB (1,0215× başlangıç),
SQLite 630,485MB. Ayrı 30 tur adayı 365,633MB (1,0434×), en yüksek bakım sonrası
375,357MB; örneklenen geçici tepe 483,678MB ve görünür payload alt sınırına göre
en kötü 1,900×. Akışlı churn OS lifetime tepe private 28,111MB.
90 tur oracle, 38×30 background query, beş gözlenmiş kill/reopen ve eski frozen
okuyucu kontrolleri geçti; fixture/corpus SHA ve kalıcı biçimler aynı.
**Açık arama kapısı:** 60 örnekli birleşik p95, ishmael offset130/limit1
6,098→6,694ms (+%9,77). Ayrı çiftlerde 5/76 +%5 artış var; aynı sorguda iki
çiftte tekrar etmiyor. Bu nedenle bütün artışları dalgalanma sayıp kapatmadık.
Prototip kodu korunur, varsayılan kapalı; `set_revision_reclamation(true)` veya
doğrudan `start_revision_reclamation()` ile açıkça denenebilir.
**Yazma/bakım bedeli:** 10 tur ortalama commit toplamı 34,734→37,461s (+%7,85),
bakım 5,617→32,415s (5,77×), ikisi toplam 40,351→69,876s (+%73,17).
Bakım sonrasında solo görünürlük kapısı tutuldu; aktif rewrite sırasında tek
akışlı yazı 751,524ms, görünürlük804,227ms (tek gözlem, p95 değil).
Önce kalan ishmael sayfasını okuma/doğrulama/normalleştirme/sonuç aşamalarına
ayırmak ve bakımın pahalı aşamasını profillemek gerekir; bunlar bu tur yapılmadı.
En yeni tombstone'lar korunuyor; 30 tur gözlemi süresiz sabit alan garantisi değil.
Snapshot/4 okuyucu+1 yazıcı, küçük commit p95≤10ms, dirty500 açılış/RAM,
genel arama, soğuk yük ve kill sonrası geçici dosya temizliği açık.
Background query probu bağımsız foreground writer içermez; Adım 2 kapısı sayılmaz.
Gözlemci bir geçici `.pending` stat yarışında durdu; hata logu korundu, gözlemci
düzeltildi ve kalan iki kill ayrı kayıtla geçti. Güç kesintisi iddiası yok.
C ABI/DLL tasarımı yalnız sonraki aşama notudur.

<!-- churn-concurrent-20261025 -->
2026-10-25 churn/concurrent ölçümü [yeni raporda](CHURN-CONCURRENT-10K-20261025.md).
92 ana worker bölümü ve dört process-kill/reopen denemesi tamamlandı; bütün
oracle'lar geçti. Motor/format değişmedi. Solo streamed tek belge görünürlük
üst sınırı184,919ms ve stream tepe private47,079MB/WS45,978MB gözlenen kapıları
tuttu. Kirli500 owned delta ile private31,003MB/WS34,800MB:15MB kapısı kaldı.
Churn bakım sonrası350,413→876,347MB(2,501×) iki koşuda da tekrarlandı;
alanın neredeyse tamamı15 manifest-live segmentte, eski nesil temizliği değil
güncel segmentlerde superseded kayıtların tutulması araştırılmalı.
OrtakMutex ile concurrency2× kapısı kaldı; en kötü FDB read1,364s,
kısa negatif sorgu örnek-p95 oranı84464,6× (5/10 örnekte p95=max).
Öncelik okunabilir snapshot/admission ve ardından churn merge politikası;
bu tur optimizasyon yok. Stream her commit sonunda delta0 bırakır; owned
active delta ayrı ölçüldü. Atomik5000 her iki API'de reddedildi;100'lük
fallback ayrı ve atomik değil. Kill sonrası input/build artıkları da açık.
C ABI/DLL/opaque handle/stream/panic-catch sonraki aşama notudur, uygulanmadı.
Önceki yazma/son bakım, arama regresyonları, RAM/disk, gerçek-soğuk ve çok-okuyucu
başlıkları yalnız bu raporun kanıtladığı kapsamda kapanabilir.

2026-10-24 toplu kıyas: `8a92384` (24 Ekim gram-sort/posting/cursor
öncesi,hızlı intake fold dahil) / `2a9fc2c` / native SQLite aynı ilk10k,
iki ters sıralı çift/API. Güncel akışlı toplam17,386→14,944s(-%14,04),
owned14,791→12,289s(-%16,92),ikisinde2/2 düşük;CPU-%16,67/-%18,19.
**Ayrı son bakım+%4,27/+%4,85 ve iki API’de2/2 çift yüksek**; sonraki
yazma/bakım hedefidir,toplam kazanç bunu kapatmaz. Akışlı OS private
10,133→10,154MiB/SQLite8,418MiB,WS+208KiB;owned80,029→79,955MiB/
SQLite8,385MiB. Owned caller Vec / SQLite streaming aynı input RAM işi
değildir;genel RAM açık. DiskFDB349.805.698B/SQLite583.860.224B;
dinamik geçici alan/sıkıştırma açık.12 süreçte full10k oracle,API içi
source/index/ready byte eşitliği,corpus/0.1 SHA koruması geçti.
Sıcak okuma 38 durum×100 örnek/motor: güncel/eski p95 29 düşük/8 yüksek/
1 eşit; güncel/SQLite 38/38 düşük. quixote /28/10 +%12,37, man +%5,50,
zzxqnever +%3,50 iki çiftte yüksek. Diğer artışlar the /0/1 +%7,54,
ishmael /130/1 +%5,45, frankenstein +%1,91, fossil +%1,81,
elizabeth +%0,54 (hepsi1/2 çift düşük). Uzun zx pooled p95 eşit ama
tipik blok +%5,68; arama işi açık. Get p95 dört dolu boyut grubunda eskiye
göre yüksek, eksik key’de eşit; SQLite’a göre beş grupta düşük.
SQLite JSONL’nin UTF-8/cp1252 rapor
okuma hatası yalnız 8 sorgu adı alanındaydı; ham UTF-8 ile diğer tüm
alanlar/süreler eşit doğrulandı, özgün kayıt korundu, benchmark tekrarı yok.
Önceki arama/CLI regresyonları,açılış ve eşzamanlı/gerçek-soğuk yük
bu sonuçla kapanmaz. [Birleşik sonuç ve kanıtlar](CONSOLIDATED-COMPARISON-10K-20261024.md).

2026-10-24 merge posting cursor tekrar kullanımı dar toplam kazancı için
korundu. Input başına mevcut8KiB tampon merge ömrünce tutulur;terim
değişiminde tüketim/pencere/sıra durumları sıfırlanır. Normal aynı ilk10k/
iki çift/API akışlı toplam19,841→19,243s(-%3,01),owned14,903→14,525s
(-%2,54),ikisi2/2 düşük. Akışlı CPU-%1,75 ama1/2 çift düşük;owned-%3,19/
2 çift düşük. Ayrı son bakım akışlı-%4,45/owned-%0,69,ikisinde yalnız1/2
çift düşük;owned çiftleri+%6,18/-%6,88. Bakım işi ve önceki+%11,97 artışın
kesin nedeni açık. Tek diagnostic owned koşusunda drain öncesi9run+
1000resident/compactionfalse,ingest merge0;beş merge drain'de tamamlanır:
bu koşuda çalışan worker carryover yoktur,genel nedensellik kanıtı değildir.
Dar read-only aynı-program posting probe-%6,09/4 blok düşük;gerçek DB
drain/OS RAM sonucu sayılmaz. Akışlı private/WS+2/+244KiB,owned+136/
+304KiB,bütün çift yönleri karma;genel RAM kapısı geçmedi. Disk349.805.698B
ve API içi source/index/ready byte'ları aynı;sekiz full10k/dört contains
oracle,corpus/0.1 SHA eşitliği ve kesik/bozulma/kill kontrolleri geçti.
Geniş38-case20 örnek/yol12 düşük/26 yüksek p95;seçilmiş yedi durumda
100 örnek/yol QUİXOTE+%12,60(iki çift yüksek),the1+%5,68(1 çift yüksek)
p95 ve tipik blok artışları açık. The200-%13,32/iki çift düşük olsa da
önceki farklı oturum artışları otomatik kapanmaz;uzun negatif/son sayfa/
quixote28/10 düşük p95 yanında tipik blok artışları korunur. Oracle ve
iki okuma serisinde21 dosya SHA eşitliği geçti. Önceki arama p95/CLI
kuyrukları,caller/query/genel RAM,kaynak encode/yazma,
açılış,disk sıkıştırma/geçici alan ve eşzamanlı/gerçek-soğuk işler açık.
Yeni corpus/DB kopyası/format/feature/dependency/WAL/protokol yok.
[Sonuç ve sınırlar](MAINTENANCE-WORKSPACE-10K-20261024.md).

2026-10-24 RAM gram posting ekleme dar adımı normal bounded profilde tutuldu.
64 referanslı sınırlı sözlük taraması/exact fallback;önceki fold ve gram
sıralama kazanımları korunur. Normal aynı ilk10k/iki çift/API akışlı toplam
14,381→13,783s(-%4,16),CPU-%6,21;ikisi2/2 düşük. Owned CPU-%4,96/2 çift
düşük fakat toplam12,779→12,803s(+%0,19),yalnız1/2 düşük:owned gecikmesi
açık. Son bakım akışlı+%26,07/owned+%11,97,ikisi2/2 yüksek;worker/yerleşim/
bellek nedenleri kanıtlanmadı,bakım işi kapanmadı. Akışlı private+166KiB ve
WS+396KiB,ikisi2/2 yüksek;owned private-4KiB/1 çift düşük,WS-190KiB/2 çift
düşük;genel RAM kapısı geçmedi. Disk349.805.698B ve API içi source/index/
ready byte'ları aynı;sekiz full10k/dört contains oracle geçti. Corpus/0.1
SHA'ları diagnostic öncesinden normal seri sonrasına eşit. İlk38-case20
örnek/yol23 düşük/15 yüksek. Yoğun100 örnek/yol beagle-%2,14/1 çift hızlı,
frankenstein-%2,01 pooled ama0/2 çift hızlı;eski açıklar otomatik kapanmaz.
The/1+%11,56 iki çiftte yüksek;the200+%3,95/quixote28/10+%8,53 pooled,
ikisi1/2 çift hızlı;tipik blok kazancı tail artışını silmez. Genel arama,
önceki CLI kuyrukları,caller/query/genel RAM,owned latency,son bakım,açılış,
disk sıkıştırma/geçici alan ve eşzamanlı/gerçek-soğuk yük açık. Yeni corpus,
DB kopyası,format,feature veya bağımlılık yok. Yeni SQLite/açılış/cold/
concurrent ölçümü yapılmadı. [Sonuç ve sınırlar](POSTING-MERGE-10K-20261024.md).

2026-10-24 gram sıralamanın dar yazma adımı normal bounded profilde etkin.
Önceki hızlı intake fold korunur;uzun gövdede aynı packed anahtarlar en fazla
8192 pending girdide sort/dedup,taşmada sayısal ağaç kullanır. Normal iki
çift/API:akışlı toplam21,410→19,218s (-%10,24),owned22,436→18,138s
(-%19,16);CPU-%14,86/-%18,05,toplam/CPU her iki API'de2/2 düşük.
Owned toplam çiftleri-%13,17/-%24,51;genel veya evrensel hız tahmini yoktur.
Akışlı son bakım+%9,36/1 çift düşük,owned-%6,08/1 çift düşük:ayrı bakım
işi açık. Private yaklaşık aynı,owned yaklaşık80MiB;akışlı WS+400KiB/2 çift
yüksek,owned+170KiB/1 çift yüksek;genel RAM kapısı geçmedi. Disk349.805.698B
aynı,geçici alan tepesi ölçülmedi. Sekiz süreç full10k+dört contains oracle
ve API içi source/index/ready byte eşitliği geçti;corpus/0.1 kaynakları aynı.
Yeni corpus/DB kopyası/format/feature/WAL/protokol yok. İlk38-case durum başı
20 örnekte13 düşük/25 yüksek p95. Altı seçilmiş durumda100 örnek/yol yoğun
tekrarda beagle+%6,38,frankenstein+%8,96,the200+%1,96 p95 iki çiftte de
yüksek kaldı. Man-%15,93/son sayfa-%0,58 iki çiftte düşük,zx-%1,36/1 çift
düşük. Genel sorgu kapısı geçmedi;artışlar ve önceki p95/CLI kuyrukları
kapatılmadı. Bu tur yeni açılış/soğuk/eşzamanlı yük/tam SQLite kıyası yok.
Caller/query RAM,son bakım,
arama,açılış,disk sıkıştırma/geçici alan ve eşzamanlı/gerçek-soğuk yük açık.
[Tasarım,ölçüler ve sınırlar](GRAM-SORT-10K-20261024.md).

2026-10-22 yazma kazanımı korunarak normal bounded profilde etkinleştirildi.
Yeni `fold_for_intake`,hızlı normalleştirme+scalar ile son kapasite eşlemesi+
write-only call sınırı kullanır. Referans scalar,normal API/format/feature/
WAL/guard/bütçe/delta eşikleri aynı;test-only mod seçimi üretimde yoktur.
Normal4 çift/API:akışlı toplam19,661→18,774s (-%4,51),owned17,922→17,060s
(-%4,81);CPU-%5,11/-%4,95,toplam ve CPU iki API'de4/4 düşük. RAM yaklaşık
aynı:owned private79,89→79,85MiB;fiziksel/toplam RAM değildir. Akışlı son
bakım+%1,85/3 çift yüksek,owned son bakım2/4 hızlı:ayrı bakım işi açık.

Arama ayrıştırmasındaki ilk worker'ın ara Value ömrü CLI ile farklıydı;
düzeltilmiş tek binary/üç mod kontrolünde büyük JSON artışı tekrarlanmadı.
NormalCLI eski/eski A/A da quixote+%3,94 verdi;yeni A/B+%4,23/4 çift yüksek.
Bu iki değer çıkarılıp kesin etki hesabı yapılmaz,CLI kuyruğu açık. AND yeni
A/B+%1,30/2 çift hızlı;önceki+%7,20/4 çift yüksek aynı tutarlılıkta kalmadı.
Yeni aynı-program native kontrolünde altı sorguda rounded p95 düşük,fakat
bu release test binary'si normal genel arama performans garantisi değildir.

Karma dört sorgu yoğun kontrolde man p95+%19,74/4 çift yüksek,tipik blok
+%0,53;zx+%7,16/3 çift yüksek. Bunlar ayrı açık tail işleri. Man tek başına
kontrolde p95+%1,26/3 çift hızlı,cycle p95 yaklaşık aynı. Karma yük/ortam
payları kesin ayrıştırılmadı;"dalgalanma" diye kapanmadı. Genel38-case tam
doğruluk az-örnek smoke geçti,p95 kolonları genel hız sonucu sayılmaz.
Yazma kazanımı bu açıkları çözülmüş ilan etmeden kalıcı tutuldu.
16 normal süreçte10k tam payload+dört contains oracle,API içi core SHA-eşit;
SQLite bu follow-up'ta yazılmadı. Diğer caller/query RAM,açılış,disk/geçici
alan,eşzamanlı/gerçek-soğuk yük işleri açık. [Ölçüler ve etkin karar](INTAKE-FOLD-RECOVERY-10K-20261022.md).

2026-10-21–22 bağımsız intake fold deneyi tamamlandı/reddedildi. Aynı10k,
normal4 çift/API:akışlı yazma+bakım20,251→19,488s (-%3,77),owned19,263→
18,180s (-%5,62),ikisi4/4 hızlı. Akışlı son bakım+%5,58/4 çift yüksek;
owned CPU3/4 düşük,ayrı son bakım2/4 hızlı. RAM kazancı yok:owned private
+150KiB/3 çift yüksek,WS+274KiB/4 çift yüksek;akışlı private+68KiB/3 çift
yüksek. Bunlar OS lifetime sayaçları,fiziksel/toplam RAM değildir.
Unpinned1k sıcak CLI kontrolünde5/6 sorgu4/4 p95 yüksek;aynı çekirdekte
AND+%7,20 yine4/4 yüksek. Native API/JSON ayrımı kök nedeni kesin atfetmedi.
Tam10k/38-case15 düşük23 yüksek;quixote/man/zx/quixote-whale p95 dört
çiftte yüksek,son-sayfa+%3,13/2 çift hızlı. Genel arama kapısı geçmedi;
runtime fold değişikliği geri alındı,eski normal motor korundu. Dar fold
ön testindeki-%81,6 DB'nin toplam kazancı gibi sunulmaz.
24 normal yazma sürecinde10k tam oracle,16 FDB'de dört contains oracle;
API içinde core byte'ları aynı. Boundary sonrası normal10k restore edildi.
194 default/136 all-feature hedef/113 referans;geri dönüşte128+1 test,
fmt ve üç profil Clippy geçti. Yalnız test/probe/worker/tool/kanıt eklendi;
format/feature/dependency/protokol/dış entegrasyon veya yeni corpus yok.
Owned/caller/query RAM,yazma/son merge,genel/son-sayfa p95,açılış,disk/
geçici alan,eşzamanlı/gerçek-cold yük açık. Normalizer'a yeniden geçmeden
önce ölçülen query artışının nedeni ve kayıpsız geçişi kanıtlanmalı.
[Bütün ölçüler,ret ve final kanıt](INTAKE-FOLD-10K-20261021.md).

2026-10-20 RAM sıkıştırma ön testi tamamlandı/reddedildi:aynı ilk10k,
en fazla200 kaynak metin,4 read-only süreç. Bağımsız LZ4 block+UTF-8 alanı
-%34,17;50 metin yeni sonuç p95 medyan0,462→1,250ms,tampon tekrar
0,095→0,930ms.1/50/200 ve CRC-açık/kapalı bütün karşılaştırmalarda4/4
süreç yavaş. Bu yalnız metin allocation kapasitesi/geri-hazırlama zamanıdır;
proses RAM'i veya gerçek DB get/arama kaybı değildir. Ön kapı geçmediği
için motorun RAM yapısı değiştirilmedi;LZ4 bağımlılığı yalnız ayrı araçta.
5 test/root+probe fmt/Clippy geçti;21 DB/cache/0.1 dosyası ve corpus SHA-eşit.
DB açma/reset,yeni corpus/kalıcı codec/engine feature veya dış entegrasyon
yok. Normal Vec/caller/query RAM,son sayfa/genel p95,yazma/son merge,
açılış/disk sıkıştırma,eşzamanlı/gerçek-cold işler açık.
[Ön test ve kanıtlar](RAM-TEXT-LZ4-10K-20261020.md).

2026-10-20 owned RAM kök nedeni ölçüldü: sonraki500 input, önceki1k
özgün+folded delta ile üst üste; max aşama71,39MiB requested-live, bunun
41,13MiB'si input+özgün belge kökeni,28,91MiB'si RAM arama indeksi. Bu
OS/physical RAM değildir; o anda WAL frame0. Erken flush+hızlı intake fold
normal4 çiftte private80,10→66,75MiB/toplam15,726→15,110s,CPU-%3,91,
disk/core byte'ları aynı verdi. Ancak ilk1k watermark sonrası6 CLI sorgusunun
tamamı4/4 çiftte yavaş: +%19–516p95. Genel geçiş reddedildi, iki runtime
değişikliği geri alındı; normal motor ve önceki yazma kazanımı korundu.
Opt-in aşama gözlemleri/paired araçlar kaldı. Yeni corpus/DB kopyası yok,
boundary sonrası sabit FDB slotu eski normal10k'ya döndü. Normal Vec RAM'i
kapanmadı: yalnız flush zamanını değiştirmek yeterli değil; sıcak yeni
belge okumasını koruyan input/delta tasarımı gerekli. Son sayfa/genel arama
p95,yazma/son merge,query/caller RAM,açılış/disk sıkıştırma,eşzamanlı/cold
yük açık. [Rapor ve bütün örnekler](OWNED-MEMORY-10K-20261020.md).
Geri dönüş193 default/135 all-feature hedef/112 referans ve diagnostic example2
test,fmt/üç profil Clippy,10k/38-case/256-key oracle ve CLI ile doğrulandı;
core/corpus/0.1 fixture byte'ları aynı,SQLite read-only integrity başarılı.

2026-10-18–19 yazma/bakımın dar kimlik eşleme adımı uygulandı/ölçüldü:
19.221.340 posting girdisi10.000 Key aramasıyla eşleniyor. Normal akışlı
yazma+bakım27,277→22,334s (-%18,12;4/4 çift),owned23,274→17,246s
(-%25,90;2/2); CPU bütün çiftlerde düşük. Kaynak/indeks byte'ları API başına
aynı. Streamed son bakım +%0,96/2/4 hızlı: ayrı merge kazancı kanıtlanmadı.
Owned private+310KiB/WS+454KiB,ikisi2/2 yüksek ve açıklaması açık. Ayrı
query/get private -52KiB/WS -72KiB,3/4 düşük; owned RAM'i kapatmaz.
Geniş38'de11 düşük/27 yüksek p95; yoğun9/200'de8/1. Son sayfa
1,8581→1,9965ms (+%7,45) açık; genel arama/RAM kabulü geçmedi.
SQLite yazma kıyası ve iki çift38-case FTS5+LIKE okuma kıyası tamamlandı;
38/38 p95 FDB düşük,bu kendi okuyucumuza karşı artışları kapatmaz.
193 default/135 all-feature hedef/112 referans test;fmt/üç profil Clippy,
kesilme/bozulma/kill,full10k/38-case oracle ve CLI geçti.21 okuma dosyası,
corpus/0.1 fixture SHA-eşit;format/feature/protokol/entegrasyon değişmedi,
yeni corpus/DB kopyası yok. [Rapor ve ham kanıtlar](WRITE-STAGES-10K-20261018.md).
Metin parçalama/RAM posting CPU'su,son merge,normal Vec/caller RAM'i,kalan
arama p95'i,açılış/disk sıkıştırma ve eşzamanlı/gerçek-soğuk yük açık.

2026-10-18 kullanıcı "bu motora geç" kararıyla ölçülen V3'ü normal bounded-engine
profiline aldı. `search_into` etkin; önceki sayfayı tekrar veren çağıran uygun
metin tamponlarını kullanır. `search` uyumlu kalır. Geçiş doğrulandı: normal
paket 191 test/7 ignored; fmt ve üç profil Clippy geçti. Normal release'te
search38 + search_into38 tam belge/sıra/sürüm oracle kontrolü başarılı.
Sayaçlar ikinci the200 çağrısında 200 tamponun yeniden kullanıldığını ve aynı
okuma/CRC/schema/kimlik kontrollerini doğruladı.21 veri/fixture dosyası ve
bütün corpus SHA-eşit; yeni corpus/DB/reset/kopya/format/feature yok.
Önceki kabul reddi aşağıda tarihçedir; kapı geçildi denmiyor. Tek sonuç/normal
okuyucu p95 artışları, OS private+28KiB/WS+48KiB ve geniş sorgu farkları açık.
[Güncel geçiş kaydı](RESULT-BUFFERS-ACTIVE-20261018.md).

Yazma/bakımın ilk yeni adımı yukarıda ölçüldü. Normal Vec ingest/query/
caller RAM'i, Harpoon/genel arama p95'i, açılış/disk sıkıştırma ve eşzamanlı/
gerçek-soğuk yük kapanmadı.

## Geçiş öncesi kabul değerlendirmesi

2026-10-18 sonuç tamponu deneyinin genel geçişi reddedildi. Arşiv prototip
aynı the200 tekrarında p95 -%38,78 (4/4 çift,16/16 blok), değişen dört sayfada
-%10,18 verdi; tek sonuç p95 +%10,68 açık. Geniş38'de the200 p95 yaklaşık aynı
(+%0,01). Eski normal okuyucuya karşı 38-case kontrolünün ardından yoğun400
tekrarda normal API/the200 +%10,01 p95 kaldı (yalnız1/4 çift hızlı); tipik
blok +%0,76. Bekleme/dalgalanma denilerek kapatılmadı. Oracle'sız OS private
medyan +28KiB/WS+48KiB; RAM kazancı yok. Motor/test kaynakları f89b827'ye
döndü; yeni API/helper yalnız source patch'te. Prototip191/7ignored ve üç
profil Clippy geçti. Geri dönüşte engine18/payload2/grouped5/fixture1/aktarim1,
fmt/üç profil Clippy ve normal38-case full oracle geçti.21 veri/fixture dosyası
ve tüm corpus SHA-eşit; yeni corpus/DB/reset/kopya/format/feature yok.
[Güncel rapor](RESULT-BUFFERS-10K-20261018.md).

Sonraki bağımsız öncelik yazma/bakım aşamalarını ayırmak. Normal Vec ingest
RAM'i, tek sonuç/Harpoon/genel arama p95'i, açılış/disk sıkıştırma ve eşzamanlı/
gerçek-soğuk yük açık. Büyük sayfa tekrarındaki dar kazanç bu işleri kapatmaz.

## Önceki hydration profili

2026-10-18 the200 hydration profili tamamlandı; bu tur hız kazancı yok.
Diagnostic30 tekrar: read115/1,810ms, CRC200/0,577ms, schema200/0,586ms,
materialize200/3,631ms; içindeki text String tahsisi+kopyası2,907ms baskın,
fields0,557ms, key0,050ms, links0,042ms. Span'ler nested/instrumented;
normal p95/CPU yüzdesi değildir. Dönen metin5.383.655B; tahsis/memcpy/
ilk erişim payı ayrılmadı. Codec/CRC ayarı ana maliyeti açıklayan çözüm
diye seçilmedi. Sonraki hipotez caller-owned sonuç tamponu tekrar kullanımı;
ayrı API/ömür sözleşmesi ve ölçüm gerekir, henüz uygulanmadı.

İki tek-geçiş prototipi reddedildi: ilk400 örnek the200 p95+%11,58,
tipik+%11,33; eski tahsis sırasını koruyan ikincide p95-%0,42, yalnız8/16
blok hızlı. Ayrı sonuç penceresi64→128KiB çağrıyı115→47 azalttı fakat
normal400 örnekte the200 p95+%8,32/tipik+%16,38,1/4 çift hızlı; reddedildi.
Üçü de kod/test patch'inde arşivlenip geri alındı. Algoritma/source-check/
codec/format aynı, yalnız mevcut diagnostic feature'da sayaçlar kaldı.

The200 uçtan uca hedefi, Harpoon p95, kalan arama farkları, normal Vec/
query/caller RAM, yazma/bakım, genel açılış/disk sıkıştırma ve eşzamanlı/
gerçek-soğuk yük açık. Hız kabulü geçmediği için yeni38-case hız/OS RAM
koşusu yok; final normal38-case full oracle var. Default185/7 ignored,
referans engine17, all-features payload5/grouped5, fmt/üç profil Clippy
geçti; son restore kaynak checkpoint'e byte-eşit, grouped/fmt/default+
all-features Clippy tekrar geçti. Yeni corpus/DB/reset/kopya yok.
[Son hydration raporu](HYDRATION-10K-20261018.md).

## Önceki arama ve kapasite takibi

2026-10-18 sonraki dar takip tamamlandı: ölçülmüş2.464B ek canlı sonuç
kapasitesi giderildi. 38/38 sorguda kapasite artmadı; canlı heap farkı
tam olarak kapasite farkı×176B. Boş sonuçta capacity/live delta0; hemen
elenen negatiflerin tahsis/tepe sayıları aynı. Candidate metni tarayan
negatif ve pozitiflerde yeni4KiB scratch ile geçici peak yaklaşık12KiB
artabilir; genel RAM işi kapanmadı.

Profil beagle19.483→5.520, harpoon46.903→14.039 body fold/scan çağrısı;
38/38 candidate CRC/schema/accepted/payload request-byte/reuse sayıları
aynı. Normal80 örnek/case/variant:38 sorgu31 düşük/7 yüksek p95, beagle
-%20,33 (4/4 çift,8/8 blok). Aynı SHA'larla yoğun9-case200 örnekte beagle
-%3,49 (4/4,8/8), tipik -%4,24. Harpoon tipik -%2,33/8/8 hızlı fakat
yoğun p95 -%0,43/2/4: genel p95 kazancı kanıtlanmadı. The200 hydration
algoritması değişmedi, yoğun p95 -%0,51; büyük kazanım/kök neden işi açık.
Geniş man+%11,60/İSHMAEL+%10,51 yoğun yükte tekrarlanmadı; Unicode-fold
ve sayfa artık artışları açık tutulur. Önceki38/80 ve9/200 örnekler ayrı
dağılımlardır; «bütün regresyonlar çözüldü» denmez.

Oracle'sız4 çift/24search771get OS peak private8,75391→8,78906MiB (+36KiB),
WS12,71289→12,72266MiB (+10KiB); ikisi4/4 artış. Yazma/bakım, diğer sorgu
regresyonları, normal Vec/query/caller RAM, genel açılış, disk sıkıştırma,
eşzamanlı/gerçek-soğuk yük açık. Default185/7ignored, referans engine17+
scratch2, all-features engine1+scratch4, fmt ve üç profil Clippy geçti.
Normal bütün38+yoğun9 full oracle ve CLI kontrolleri geçti.21 dosya ve
tüm corpus SHA-eşit; yeni corpus/DB/reset/kopya/format/feature yok.
[Son arama/kapasite takibi](SEARCH-FOLLOWUP-10K-20261018.md).

## Varsayılan geçişi ve önceki ölçümler

2026-10-18 güncel karar: kullanıcı talebiyle ölçülen checked-page algoritması
varsayılan `bounded-engine` motoruna alındı. Aynı arşiv kodu/beş test;
feature/API/kalıcı format değişikliği yok. Kaynak ve candidate doğrulaması
korunur. Default185 test (7 ignored), referans engine17 ve all-features
hedefli5 test, fmt ve üç profil Clippy geçti. Normal release38 sorgu tam
oracle ve CLI kontrolü, diagnostic default reuse kanıtı geçti.

Son normal release A/B: aynı10k,38 sorgu,80 örnek/motor/sorgu, sıcak cache,
dört dengeli süreç çifti. P95:20 düşük/18 yüksek; quixote -%6,62
(3/4 çift, tipik blok -%18,40,8/8 hızlı), quixote-whale -%11,03 (4/4).
Beagle +%14,33 (4/4 yüksek), harpoon +%14,91, the/200 +%8,88 ve
ishmael/130/1 +%13,12 açık; he/zx ve uzun negatif tipik blok maliyeti de
kapanmadı. Ayrı oracle'sız24 search/771 get,4 çift: OS peak private
8,7090→8,7363MiB (+28KiB,3/4 artış); WS12,5859→12,6797MiB
(+96KiB,4/4 artış). Genel bütün-sorgu/OS RAM kapısı geçti denmiyor;
varsayılan geçiş kullanıcı kararıdır. Önceki tek-executable tekrar ve
bu iki-executable sonuç birbirine karıştırılmaz.

Öncelikli küçük takip: ölçülmüş2.464B fazla sonuç Vec kapasitesi ve ortak
boş/negatif yol. Bu geçişte kapasite veya eşik ayarı yapılmadı; yeni hız
iddiası bunlara atfedilmez. Beagle/harpoon/sayfa p95 payları, yazma/bakım,
normal Vec/query/caller RAM, genel açılış, disk sıkıştırma, eşzamanlı ve
gerçek-soğuk yük açık.21 dosya ve tüm corpus SHA-eşit; FDB349.805.698B,
SQLite583.860.224B, fixture/Cargo aynı. Yeni corpus/DB/reset/kopya yok.
[Varsayılan geçiş raporu](DEFAULT-CHECKED-PAGE-10K-20261018.md).

## Önceki ölçümler ve kararlar (varsayılan geçişinden önce)

2026-10-18 arka plan işleri kapatıldıktan sonraki tekrar tamamlandı.
Aynı SHA’lı program, aynı 10k, 38 sorgu /120 örnek/koşul: quixote p95
-%11,64/-%10,59 (iki kapalı kontrol), ikisinde 4/4 süreç ve 23/24 blok hızlı.
Yoğun dört sorgu /240 örnek: quixote -%13,68/-%14,96; 4/4 süreç, 24/24 blok.
Holmes genel p95 kazancı hâlâ tutarsız; zx’in eski büyük artışı bu koşuda
tekrarlanmadı. Uzun negatif yoğun p95 +0,9/+1,7µs (+%2,86/+%5,54), ikinci
kontrole göre 4/4 süreçte yüksek; açık. the/1 ve ishmael/130/1 artışları
dört-sorguluk yükte iki kontrole göre tutarlı tekrarlanmadı; geniş sorgu
setindeki artışlar kapatılmadı. Sıra/durum/yerleşim payları tam ayrılmadı.

Geniş koşuda blok CPU/wall medyanı %99,60; blok süreleri kararlı, tamamen izole sistem iddiası yok. Genel 38-case/OS RAM kabulü geçmedi;
aktif motor kaynakları aynı, prototip varsayılana alınmadı. Sonraki küçük
kod işi: 2.464 B sonuç kapasitesi fazlasını gidermek ve ortak boş/negatif
hızlı yolu korumak. Henüz uygulanmış çözüm değil. Yazma/bakım, diğer arama
regresyonları, normal Vec/query/caller RAM, açılış, sıkıştırma ve eşzamanlı/
gerçek-soğuk işler açık. fmt/Clippy ve tüm oracle kontrolleri geçti; 21 dosya
ve tüm corpus SHA-eşit, yeni corpus/DB/reset/kopya yok.
[Son tekrar](REUSE-REPEAT-10K-20261018.md).

2026-10-18 tek-program kontrolü tamamlandı; yeni çalışma yönü daraldı.
38-case /120 örnek/koşulda off1/off0 20 düşük/18 yüksek p95; on/off0
22/16, on/off1 19/19. Genel p95 kabulü yok. Quixote dar tipik blok kazancı
iki kapalı kontrol karşısında sürüyor; holmes genel kazancı kanıtlanmadı.
Uzun negatif karışık/tek-sorgu normal düzende off0'a göre 4/4 süreçte daha
yüksek p95; kapatılmadı. Payload read/CRC/retention sıfır, requested heap
sayaçları aynı: CRC/codec ayarı bu kalemi hedeflemez. Büyük wall/CPU
farkları bekleme payını kanıtladı; bütün eski artışları veya belirli bir
uygulamayı açıklayan kök neden olarak sunulmadı. AboveNormal da plasebo
oynaklığını gideremedi.

Pozitiflerde sorgu sonrası +2.464B canlı heap: sonuç Vec kapasitesi
52→66, 14×176B ile eşleşti. Bu, önceki +64KiB private/+170KiB WS'nin
tamamının açıklaması değildir; yeni oracle'sız OS RAM koşusu yok. Sonraki
kod işi: ortak boş/negatif yolu korumak, yeniden kullanım helper'ını gerçek
pozitif aşamasında tutmak ve sonuç vektörünün fazla kapasitesini düzeltmek.
Bu henüz uygulanmış/hızlanmış bir çözüm değil. 2MiB/50 eşik turu veya
format değişimi yok. Genel geçiş için plasebo kontrollü bütün 38 sorgu ve
ayrı proses RAM kapısı gerekiyor.

Prototip 190/111/209 test (7/3/9 ignored), fmt ve Clippy geçti; aktif
runtime/test/Cargo başlangıç byte'larına döndü. Geri dönen motorda 7 window
testi, fmt/default+all-features Clippy geçti. On fazda 21 dosya ve bütün
corpus SHA-eşit; yeni corpus/DB/reset/kopya yok. Yazma/bakım, diğer arama
regresyonları, normal Vec/query/caller RAM, genel açılış, disk sıkıştırma,
eşzamanlı/gerçek-cold yük açık. [Son rapor](REUSE-CONTROLS-10K-20261018.md).

2026-10-18 pozitif contains sonrası ikinci payload okuması ölçüldü. Son
izole prototipte quixote read API131→81, ikinci CRC/decode50→0, candidate
CRC56→56; holmes1514→1467 read/1285 candidate CRC korunur. Aynı mevcut10k,
400-örnek/variant quixote p95-%11,11/tipik-%17,92 (4/4 süreç,15/16 blok),
holmes-%13,52/tipik-%3,82 (4/4,15/16). Dar8-case8/8 düşük, önceki he/the200
artışları bu tekrarda yok. Buna rağmen geniş38-case15 düşük/23 yüksek p95;
quixote-%6,17, zx+%15,14, the200+%10,83. Ortam/yerleşim/kod payları tam
ayrılmadı; artışlar kapatılmaz. Query/get peak private medyan+64KiB,
WS+170KiB; ikisi4/4 süreçte arttı. Genel geçiş reddedildi, prototip/beş
test patch'te saklanır. Sonraki iş bu dar iş azalmasını genel sorgu ve bellek
regresyonu olmadan koruyan tasarım olmalı; henüz çözülmedi. Daha fazla2MiB/
50/eşik ayar turu yok. Yazma/bakım, genel arama, normal Vec/query/caller RAM,
açılış, disk sıkıştırma ve eşzamanlı/gerçek-cold yük açık kalır.
[Bütün sonuçlar ve sınırlar](CHECKED-PAGE-10K-20261018.md).
Final: prototip185/107/204 test, fmt ve default/all-features Clippy geçti.
Runtime ve test kaynakları97f6ef7'a byte-eşit döndü;7 window testi ve fmt/
Clippy yeniden geçti. Normal CLI10k/sequence20, dört sorgu total/hit/version
kontrolü ve21-file SHA eşitliği geçti;12 ölçüm snapshot'ı ve tüm corpus da
SHA-eşit. Yeni hız/RAM sonucu aktif, geri dönülen motora atfedilmez.
[Final doğrulama](benchmarks/checked-page-final-proof-20261018.json).

2026-10-18 CRC/UTF-8 parçalama hipotezi ölçüldü ve reddedildi. Baseline
12 diagnostic örnekte holmes CRC3,491ms/yapı4,215ms; zx26,849/26,569ms.
Normal4-case/400 örnek kontrolünde holmes p95+%1,80 (3/4 çift yüksek),
zx+%0,32 (4/4 yüksek), tipik blok+%0,79/+%1,77. Yeni helper'a girmeyen
the/200-%2,35 farkı algoritma kazancı sayılmaz; kod/yerleşim/ortam payları
tam ayrılmadı. Runtime cb2c19e'a byte-eşit döndü; private unsafe modül
kaldırıldı, kod/testler patch'te saklandı. Yeni38-case/RAM koşusu yok.
Gruplama ve CRC chunk ayar turları kapalı. Ayrı sonraki hipotez: eşleşen
belgenin sonuç hazırlamada tekrar okunması/doğrulanması; henüz uygulanmadı.
Yazma/bakım, genel arama, normal Vec/query RAM'i, açılış, sıkıştırma ve
eşzamanlı/gerçek-cold işler açık. [Son kanıt](VALIDATION-CHUNK-10K-20261018.md).
Üç prototip ve yedi geri dönüş testi, fmt ve default/all-features Clippy
geçti; normal release tekrar hazır.21 dosya ve corpus SHA-eşit. Tam-suite
bu tur yeniden koşulmadı. Pozitif tekrarda quixote56+50, holmes1285+50
CRC/decode çağrısı ölçüldü; negatif zx'te ikinci hydration işi yoktur.

2026-10-17 gruplamayı hızlı döngüden ayıran ikinci prototip de reddedildi.
Kaynakta eski döngüler korundu; aynı10k/4 çift/16 blok/400 örnek kontrolünde
darcy p95-%2,74 (3/4 çift), holmes+%0,98 (2/4 düşük), the/200-%2,98.
Tipik blok -%2,32/-%1,39/-%0,88; holmes'ta tekrarlanan p95 kazancı yok.
the/200 artışı bu koşuda tekrarlanmadı; kök nedeni kesin çözüldü sayılmaz.
Dar kapı geçmedi, yeni38-case/diagnostic/RAM koşusu yapılmadı. Runtime ve
window_tests f6d18dd'a byte-eşit döndü; kod/testler patch'te saklandı.
Gruplama ayar denemeleri burada kapandı; sonraki bağımsız arama işi kalan
byte doğrulama/tarama/hydration tekrarını ölçüp tek hedef seçmek olmalı.
Yazma/bakım, genel arama, normal Vec/query RAM'i, açılış, disk sıkıştırma,
eşzamanlı/gerçek-cold işler açık. [Son kontrol](PAYLOAD-ISOLATED-10K-20261017.md).
18 Ekim final kontrolü:180 default/all-targets test, fmt ve default/all-features
Clippy geçti;21 dosya ve tüm corpus SHA-eşit. Yeni RAM/38-case sonucu yok.

2026-10-17 payload adaylarını gruplama prototipi reddedildi/default'a alınmadı.
Aynı mevcut10k'da holmes read1285→1106, darcy2129→1700, watson1954→1553;
ek byte%0,1 altı, bütün38 senaryoda doğrulama ve tarama iş sayıları aynı.
Normal38-case34 düşük/4 yüksek; holmes p95-%9,18 (4/4 çift), tipik-%2,73.
the/200 ilk p95+%10,38, yoğun800 örnek/variantta+%6,02 ve tipik+%2,78.
A/A the/200 p95+%1,69/tipik-%3,74; kod/yerleşim/ortam payı ayrılmadı,
artışlar dalgalanma sayılıp kapatılmadı. Query/get peak private+46KiB,
WS+72KiB medyan; disk349.805.698 B/hash aynı. Runtime ve test kaynağı
6eb3a89'a döndü, prototip patch'te saklandı. Sonraki adayda planlama ayrı
yolda tutularak mevcut hızlı döngü korunmalı; bu henüz ölçülmüş çözüm değil.
Yazma/bakım, genel arama/RAM, normal Vec, açılış, sıkıştırma, eşzamanlı/
gerçek-cold işler açık. [Son deney ve kanıt](PAYLOAD-BATCH-10K-20261017.md).
Final default180/reference107/all199 test (örnekler dahil), fmt ve default/
all-features Clippy geçti;21 dosya snapshot'ı ve tüm corpus SHA-eşit.

2026-10-17 seçilen belgelerde metadata tekrarı azaltıldı: aynı 350 MB /10k
DB'de the/200 metadata çağrısı 714→514; CRC/schema/key/version korunur.
İki A/B dizisinde dar kazanç var; yoğun 400 örnek/sayfa/variantta p95
6,496→5,779 ms (-%11,04), 4/4 süreç ve16/16 blok hızlı, tipik -%12,75.
Ayrı query/get private medyanı -30 KiB, WS -6 KiB; genel RAM kapısı değil.
Geniş 38-case23 düşük/15 yüksek; p95 sapmasının kesin nedeni ayrılmadı.
Yeni A/A'da 29 düşük/9 yüksek, yoğun aynı-mod A/A tipik farklar küçük;
kontrol oranları A/B'den çıkarılmaz ve kalan artışlar kapatılmaz.
holmes payload okuması hâlâ1285 /35,9 MB; quixote56 /1,95 MB aynı.
Sıradaki arama hedefi normal kelimelerde gerçek payload okuma/aday maliyeti.
Yazma/bakım, normal Vec/query/caller RAM'i, açılış, disk sıkıştırma ve
eşzamanlı/gerçek-cold yük açık. Default180/reference107/all199 test geçti,
fmt/Clippy temiz; format/feature/bağımlılık ve0.1 fixture değişmedi.
[Bu adımın kanıtı ve ayrıntılar](SEARCH-HYDRATION-10K-20261017.md).
Güncel aynı-veri SQLite read-only karşılaştırması tamamlandı: 38/38 p95,
her sorguda4/4 çift FDB düşük. Ayrı query/get peak private FDB8,78 /
SQLite12,83 MiB, WS12,53/16,70 MiB; disk350/584 MB. Aynı mevcut8 kitap/
ilk10k, query/get full-payload oracle ve8 snapshot çiftinde hash eşitliği
geçti; corpus'un tamamı SHA-eşit. İlk iki hız çifti kota kesintisi öncesi,
son ikisi aynı binary/DB hash'leriyle sonra tamamlandı; koşullar raporda.
Bu sonuç önceki FDB'ye göre15 p95 artışını, payload okuma maliyetini,
normal Vec ingest RAM'ini, açılışı veya yazma/bakımı kapatmaz.

2026-10-17 dar arama kazancı tamamlandı: aynı350MB/10k DB'de uygun kısa
ASCII yolunda gövde fold263.627→0; CRC/schema/UTF-8/key/version aynı.
Son normal strict blok p95 zx277,138→190,633ms (-%31,21), the-zx
266,181→175,714ms (-%33,99); ikisi4/4 süreç çiftinde,32/32 blok hızlı.
Tipik blok kazancı%30–31. Tüm38-case28 düşük/10 yüksek; genel p95 kapısı
açık. Aynı SHA A/A uzun38/38, kısa36/38 yüksek tail; tipik blok farkları
-%2,41…+%2,74. Kalan artışlar dalgalanma sayılıp kapatılmadı.
Diğer36 sorgunun izlenen bütün iş sayıları aynı.4KiB chunk reddedildi.
Son query peak private/WS medyanı -%0,38/-%0,37; genel RAM kapısı değil.
Açılış gözlemi -%6,81, algoritmik kazanç sayılmadı.18 dosya349.805.698 B
hash-eşit, yeni corpus/reset/repack yok. Yazma/bakım, normal Vec/query/
caller RAM'i, genel açılış, sıkıştırma, concurrent/cold hâlâ açık.
[Sonuç, bütün38 tablo, A/A ve sınırlar](SEARCH-STAGES-10K-20261017.md).

Standart eski nesil temizliği tamamlandı: mevcut10k'da105 dosya,
622.859.277 B kaldırıldı; toplam972.664.975→349.805.698 B (-%64,04).
Canlı kaynak/cache/ready byte'ları ve10k/38-case oracle aynı; yeni
corpus/kopya yok. İki yeni ingestte de350MB, canlı17 core hash-eşit.
Yazma+bakım iki çiftte+%1,34 (1/2 düşük), bakım+%2,82; open ilk+%8,40,
tekrar-%2,86, aynı-program+%3,00. Performans etkileri gürültü diye
kapatılmadı. Default159/reference90/all177 tam test, ayrıca üç profilde
automatic publication/cleanup kill1'er test; fmt/Clippy temiz.
Arama22/38 artış, yazma/kabul/CRC ve spool tekrarları, normal Vec/query RAM,
açılış, eşzamanlı/gerçek-cold ve güç kesintisi hâlâ açık. Dynamic geçici
isimler ve root'tan ileri orphan'lar için genel alan geri kazanma sınırları
raporda. [Güncel temizlik raporu](RECLAIM-10K-20261017.md).

Kullanıcı kararı: SEG05 flag1 yeni native indekslerde varsayılan. Commit/
flush, merge ve cache onarımı gerçek kaynak entry adresini doğrudan yazar;
önce kopyalı SEG04 oluşturulmaz. Okunabilir eski cache'ler korunur, kaynak/
WAL/manifest/0.1 fixture değişmez. Default147/reference78/all165 test,
fmt ve üç profil Clippy temiz. Yeni4 çiftte yazma+bakım28,559→25,744s
(-%9,86), strict open259,443→169,180ms (-%34,79), canlı indeks353,7→
81,9MB, retained core1,521GB→972,7MB. Ayrı query private8,883→8,766MiB;
akışlı write private10,156→10,301MiB (+%1,42;4/4 yüksek).38-case16 düşük/
22 yüksek p95; arama ve genel RAM kapısı kapanmadı. Yeni Run'ın son
kabulündeki sahipli replay tekrarı, geçici JSON spool maliyeti, normal Vec
RAM'i, eski nesiller ve concurrent/
gerçek-cold açık. [Geçiş raporu](DEFAULT-SEG05-10K-20261017.md).

Önceki isteğe bağlı prototipin tarihsel sonucu:
Son SEG05 deneyi: JSON dictionary73→41ms (kopya korunurken instrumented),
source referansıyla267.849.329B payload kopyası çıkarıldı. Son normal4 çiftte
strict open260,075→170,024ms (-%34,62;4/4), ilk kullanım264,784→173,884ms.
Canlı indeks353.688.186→81.904.473B; ayrı query/get private8,891→8,795MiB,
WS13,301→13,260MiB,4/4 düşük. Kayıp read-ahead1104→10000 isteğe çıkmıştı;
5/42B kaynak başlıkları tanınınca1104/8896 hit geri geldi,10k CRC/schema aynı.
Geniş38-case32 düşük/5 yüksek/1 eşit, yoğun8 sayfa5/3; artışlar kapanmadı.
Normal yazıcı SEG04; isteğe bağlı prototype otomatik/default'a alınmadı.
Sonraki kalıcı adım source adresini streamed builder'a bağlamak ve yazma/
bakım/query/get/bellek kapılarını birlikte ölçmek. Vec RAM'i, eski nesiller,
kernel/file cache, concurrent/gerçek-cold açık. Yeni corpus/reset/DB kopyası
yok; eski okuyucu38-case kontrolüyle SEG04'e döndü,133 dosya byte-eşit.
[Son rapor](COMPACT-INDEX-10K-20261017.md).

Önceki indeks açılışı adımı: kaynak/WAL ve sözlük yolunu koruyan bağımsız
exact-read CRC helper'ı. İki ayrı dört dengeli çiftte strict open+ilk
get+search279,712→267,971ms (-%4,20),282,370→264,915ms (-%6,18);8/8 hızlı.
Yalnız open -%1,08/-%8,16; tek sabit yüzde iddiası yok. Yoğun8 sayfa p95
düşük; son adayda geniş38-case performansı yeniden ölçülmedi. Ayrı dört
query/get memory çiftinde private/WS tepe artışı yok; genel/Vec RAM kapısı
kapanmaz. İlk COW/sözlük adayı yoğun8/8 p95 +%5,17…10,08 ile geri alındı.
Metadata/sözlük maliyeti, yazma/bakım, önceki arama artışları, disk ve
eşzamanlı/gerçek-cold yük açık. Kaynak/indeks byte'ları korunur; yeni
corpus/reset/kopya yok. Son dört-çift instrumented profilde CRC83,831→
78,336ms, toplam indeks155,886→158,377ms; indeks toplamı hızlandı iddiası
yok. Son testler155/94/174, fmt/Clippy ve normal CLI geçti.
[Son rapor](INDEX-OPEN-10K-20261017.md).

Güncel dar açılış adımı: aynı mevcut10k/dört dengeli çiftte normal strict
open430,303→270,116ms (-%37,23;4/4), açılış+ilk get+search423,924→281,714ms
(-%33,55;4/4). Kaynak CRC/schema/key/link/version kontrolleri tam; pending0.
Sağlam cache varken kaynak belge nesneleri kurulmaz, tek doğrulama geçişi
kullanılır.38-case son kontrol23 düşük/15 yüksek p95; genel arama kapısı
kapanmadı. Kaynak/cache/SQLite hash'leri aynı; yeni corpus/reset/kopya yok.
İndeks CRC/directory hazırlığı, normal Vec RAM'i, yazma/bakım tekrarları,
disk ve concurrent/cold açık. Yoğun8 sayfa kontrolünde p95 +%1,13…6,22;
aynı-kod A/A'da7/8 yüksek, kod payı sıfır diye kapatılmadı. Son testler
154/93/173 ve fmt/Clippy geçti. Yeni sıcak teşhiste kaynak100ms/indeks162ms;
sonraki açılış hedefi indeks CRC/directory hazırlığıdır.
[Güncel rapor](STRICT-OPEN-10K-20261017.md).

Son SQLite karşılaştırması: aynı mevcut10k, normal default release,
dört dengeli akışlı/SQLite çifti ve dört38-case okuma çifti. Yazma+bakım
23,598/34,509s (-%31,62;4/4);38/38 p95 ve her durumda4/4 FDB hızlı.
Ayrı oracle'sız query/get peak private9,189/12,740MiB, WS12,824/16,695MiB.
Akışlı ingest private9,156/8,402MiB (+%8,97); normal Vec78,912MiB hâlâ
yüksek. Strict open433,686/1,535ms, disk1.521/584MB; Vec son bakım5,104/
1,646s. Bu karşılaştırma tamamlandı; önceki eski/yeni arama artışları,
mutlak olumsuz tarama gecikmesi, Vec/query RAM kapsamı, bakım tekrarları,
disk/eski nesil ve concurrent/gerçek-cold kapıları açık. Yeni corpus/DB
kopyası/engine değişikliği yok; tüm belge, query ve hash/integrity kontrolleri
geçti. [Güncel kanıt ve sınırlar](SQLITE-DEFAULT-COMPARISON-10K-20261016.md).

Kullanıcı isteği: sonraki performans sonuçlarında bu listeyi hatırlat ve
tamamlanan işi kanıt/rapor bağlantısıyla kapat. Zamanlanmış otomasyon değildir;
bu repo içindeki çalışma takibidir. Yeni corpus yok; aynı ilk10k belge ve sabit
iki DB slotu kullanılır. Büyük koşu için önce10k sonuçları iyileştirilir.

Güncel varsayılan `bounded-engine` olarak kalıcılaştırıldı: aynı ölçülmüş
birleşim, eski feature adı uyumluluk alias'ı, özel bayrak gerektirmeyen
streamed API; normal Vec/strict open/WAL sync/format aynı. Default151,
no-default92,all170 test ve Clippy/fmt geçti. Streamed tepe private9,252MiB
(ayrı tekrar9,182MiB), WS13,139/13,043MiB; Vec79,111MiB, boşta1,889MiB.
İlk write+bakım+%4,88, ayrı tekrar-%0,87; A/A-%2,33: artış kanıtsız
kapatılmadı. Geniş arama24/14, yoğun sayfa5/3; üç küçük sayfa artışı
%0,26…1,30.16 streamed koşu122 core hash'i aynı; önceki profile de eşit.
Bu dar taşıma tamamlandı; genel hız/Vec-query RAM/disk/concurrent/cold
kapıları açık kalır. [Son ölçüm ve karar](DEFAULT-PROFILE-VALIDATION-10K-20261016.md),
[normal kullanım ve sınırlar](DEFAULT-PROFILE.md).

Önceki kısa-blok kontrolü: iki farklı-sürüm serisinde8/8 sayfanın yeni p95'i
düşük; ishmael tek-sonuç -%6,51 / -%3,05, quixote /28/10 -%4,39 / -%2,45.
Aynı-kod kontrolünde the tek-sonuç +%6,44 ve4/4 yüksek olabilir. Bu düzende
gerileme tekrarlanmadı; yeni worker/codegen ve cache oturum ömrü nedeniyle
eski kesintisiz koşulların tüm payları veya genel kabul kapısı kapanmadı.
Motor değişmedi; %11,49 yazma+bakım önceki ölçümden korunur, RAM/disk ve
concurrent/cold performansı yeniden ölçülmedi.
[Son kontrol ve sınırlar](INTERLEAVED-SEARCH-10K-20261016.md).

Önceki teşhis: sekiz sayfada tüm query iş sayaçları birebir aynı ve yazma gram
çıkarımı0 çağrı. Aynı program/aynı CPU kontrolünde ishmael p95 +%4,23;
farklı-sürüm yeni aynı-CPU testinde +%3,45, quixote +%9,64. Ortam
kararsızlığı kanıtlandı; ilk farkın tamamı kod regresyonu veya tamamen
gürültü diye kapatılmadı. Kod/yerleşim katkısı ve genel kabul kapısı açık.
[Son teşhis ve araçlar](SEARCH-ATTRIBUTION-10K-20261016.md).

Önceki yazma adımının yoğun sayfa kontrolü:800 örnek/sayfa,1 düşük/7 yüksek
p95; ishmael /130/1 +%4,87 ve4/4 yüksek, quixote /28/10 +%4,03 ve3/4
yüksek. Bunlar dalgalanma diye kapatılmadı. %11,49 yazma+bakım kazancı
deneysel profilde tutulur; genel/default kabul kapısı geçmedi.
[Yoğun kontrol ve sınırlar](GRAM-BODY-WRITES-10K-20261016.md).

| İş | Durum / kapanış kanıtı |
|---|---|
| CRC ve payload/UTF-8 geçişlerini yakın parçalarla yürüt | Reddedildi. Aynı10k/400 örnekte holmes p95+%1,80/3 çift yüksek, zx+%0,32/4 çift yüksek; tipik blok da yavaş. Kontroller korunmuştu, runtime geri alındı; private unsafe helper yalnız arşivde. Yeni38-case/RAM sonucu yok; chunk ayar turu açılmayacak. Pozitif sonuçta aynı belgenin tekrar okunması ayrı, uygulanmamış hipotez. [Ölçüm/patch](VALIDATION-CHUNK-10K-20261018.md) |
| Gruplamayı hızlı sorgu yolundan ayır | İkinci prototip reddedildi; aynı10k/400 örnekte darcy -%2,74, holmes +%0,98/2 çift düşük, the/200 -%2,98. the/200 artışı bu koşuda yok; hedefte tekrarlanan p95 kazancı yok. Eski döngüler byte-eşit korunmuştu, runtime geri alındı. Yeni38-case/RAM koşusu yapılmadı. Gruplama için yeni ayar turu yok; genel arama ve diğer performans işleri açık. [Kanıt/patch](PAYLOAD-ISOLATED-10K-20261017.md) |
| Bilinen payload adaylarının yakın okumalarını birleştir | 2026-10-17 ilk prototip reddedildi; runtime 6eb3a89'a döndü. 19/38 senaryoda read azaldı, holmes 1285→1106 ve p95 -%9,18; the/200 ilk +%10,38, yoğun tekrarda +%6,02. A/A oynaklığı kod payını sıfırlamaz. Ayrı query/get private +46KiB/WS +72KiB medyan, disk aynı. Kuyruk/planlamayı hızlı döngüden ayırma henüz ölçülmüş çözüm değil; genel arama, yazma/bakım, Vec/genel RAM, açılış, sıkıştırma ve eşzamanlı/soğuk yük açık. [Patch ve kanıt](PAYLOAD-BATCH-10K-20261017.md) |
| Aynı temiz veride arama gerilemelerini ayır, en pahalı aşamayı azalt | Dar kısa-ASCII adımı tamam: body fold263.627→0; iki negatifte normal p95 -%31,21/-%33,99 (4/4 süreç,32/32 blok). Tüm38-case28/10; A/A36/38 tail artışı nedeniyle genel p95 kapısı açık. Diğer36 senaryoda izlenen iş sayıları aynı; dar/uzun kelimelerde payload okuma ve sonuç hazırlama hâlâ maliyetli. Query peak medyanları artmadı, disk349.805.698 B/18 dosya aynı. Yazma/bakım, Vec/genel RAM, açılış, sıkıştırma ve concurrent/cold kapanmadı. [Son ölçüm/kanıtlar](SEARCH-STAGES-10K-20261017.md) |
| JSON sözlük ve indeksteki267,8MB belge kopyası | SEG05 flag1 kullanıcı kararıyla native default yazıcıya taşındı: commit/flush, merge ve cache onarımı doğrudan kaynak adresi yazar, payload kopyası üretmez. Eski okunabilir SEG03/04 korunur; kaynak/WAL/manifest/fixture aynı. Varsayılan ve referans/all-feature testleri, kesilme/bozulma ve builder/repack kill kontrolleri geçti. Yeni4 çiftte write+bakım-%9,86 ve open-%34,79; canlı idx353,7→81,9MB, retained core1,521GB→972,7MB. Yeni38-case16/22; write private +%1,42/4 çift yüksek, query private düşük. Önceki yoğun sayfa artışları da açık.72 kaynak/ready ve prototip wire karşılaştırmasında122 core dosya hash-eşit. Yazma/kabul tekrarları, RAM/disk-retention ve concurrent/cold açık. [Güncel geçiş/ölçüm](DEFAULT-SEG05-10K-20261017.md), [ilk prototip](COMPACT-INDEX-10K-20261017.md) |
| İndeks açılışında checksum okuma ve hazırlığı azalt | Dar okuma adımı ölçüldü: indekse özel max1MiB exact reads; bütün indeks CRC'si ve diğer doğrulamalar tam, kaynak/WAL ve sözlük algoritmaları aynı. İki4-çift seride ilk kullanım -%4,20/-6,18;8/8 hızlı. Yalnız open kazancı oturumlara bağlı%1–8. Yoğun8 sayfanın p95'i düşük; genel arama kapısı değil. Ayrı query/get tepesinde artış yok; Vec ve concurrent RAM ölçülmedi. COW/reuse prototipi %5–10 arama artışıyla geri alındı. Hazırlık maliyeti ve genel açılış işi açık. [Son rapor](INDEX-OPEN-10K-20261017.md) |
| Tam doğrulamalı açılışta kaynak tarama ve belge hazırlığını azalt | Dar kaynak adımı ölçüldü:4 dengeli normal release çiftinde430,303→270,116ms (-%37,23;4/4), pending0; ilk kullanım toplamı423,924→281,714ms. Frame+source CRC, UTF-8/schema/key/link/version/sınırlar ve source lease sürer. Sağlam cache yoksa önceki builder yolu, WAL/0.1 kaynaklar aynı. Query/get peak private9,197→8,637MiB; bu Vec ingest veya toplam sistem RAM'i değildir. Son38-case23 düşük/15 yüksek; genel arama garantisi yok. İndeks CRC/directory maliyeti ve genel açılış işi açık; SQLite normal open seviyesine ulaşılmadı. [Rapor ve ham kanıt](STRICT-OPEN-10K-20261017.md) |
| Varsayılan FDB'yi SQLite ile aynı10k'da yeniden karşılaştır | Tamamlandı, kapsam sınırlı:4 dengeli streamed ve2 Vec yazma çifti;38-case ve256 get için4 dengeli okuma çifti;4 opening ve2 oracle'sız query/idle memory çifti. Streamed toplam23,598/34,509s;38/38 p95 ve bütün durumlarda4/4 FDB hızlı. Query private9,189/12,740MiB; normal Vec78,912/8,402MiB, strict open433,686/1,535ms ve retained disk2,61 kat. İlk iki SQLite write süresi yüksekliği ayrıştırılmadı; SQL prepared cache64, FTS5/LIKE/native3.53.2; validator3.53.1. Kaynak/fixture/corpus/hash/10k payload/FTS integrity aynı. Motor, storage, protokol değişmedi; eski/yeni arama regresyonları ve genel kapılar bu kıyasla kapanmaz. [Rapor](SQLITE-DEFAULT-COMPARISON-10K-20261016.md) |
| Kabul edilen birleşimi normal derlemeye taşı ve yerelde sabitle | Tamamlandı (dar kapsam): checkpoint42116f7; bounded-engine default, eski feature alias'ı ve no-default reference korunur. Runtime algoritmaları/bağımlılıklar/kalıcı biçim/protokol aynı; bağımsız rkyv/WAL-delta/shared-documents/sync-off deneyleri kapalı.151/92/170 test, Clippy/fmt, eski alias ve comparator check, varsayılan fdb.exe stats/get/search geçti.2 çift Vec,4 çift streamed+2 SQLite referansı,2 çift A/A ve2 çift tekrar,38-case/yoğun sayfa/açılış/idle ölçüldü. İlk streamed+%4,88 tekrar-%0,87; broad24 düşük/14 yüksek ve pages5/3. Kalan hız artışları kapatılmadı; genel hız/Vec-query RAM/disk/eşzamanlı/cold kapıları açık.122 dosya16 streamed ingestte ve önceki profille byte-eşit. Yeni corpus/DB kopyası yok; yalnız sabit slotlar sıfırlandı. [Sonuç/karar](DEFAULT-PROFILE-VALIDATION-10K-20261016.md) |
| Kısa bloklarla eski/yeni aramayı ve etiket etkisini sınama | Ölçüldü:4 süreç çifti×8 blok×25 tur,800 örnek/sayfa/variant/seri; ilk A/B ve ters etiketli BA8/8 yeni p95 düşük. Ishmael /130/1 -%6,51 / -%3,05 (4/4 ve3/4 hızlı), quixote /28/10 -%4,39 / -%2,45 (3/4 ve2/4). A/A6 düşük/2 yüksek, the /0/1 +%6,44/4 çift yüksek fakat blok medyanı-%1,01; tek p95 yönü kod nedeni ilan edilmez. Kilit/CRC/kaynak/format/default ve motor aynı; yeni corpus/reset/DB kopyası yok,139 dosya hash'i aynı. Bu kısa-oturum/codegen düzeninde gerileme tekrarlanmadı; kesintisiz oturumun yerleşim/ortam katkısı ve genel kabul kapısı açık. Yazma/bakım, query/normal API RAM'i, disk ve concurrent/cold işleri korunur.8 example testi/fmt/Clippy geçti. [Kanıt/sınırlar](INTERLEAVED-SEARCH-10K-20261016.md) |
| Yazma sonrası arama gerilemesinin nedenini ayır | İncelendi, tam kapanmadı. Normal dört-çift aynı-CPU A/B8 yüksek p95; A/A2 düşük/6 yüksek, aynı kodda ishmael +%4,23. İlk A/A son çift bütün sayfalarda+%44,79…54,91. Profilde sekiz sayfa/1.920 doğrulamanın aday/read/byte/CRC/doğrulama/ham-kanıt sayıları iki sürümde aynı; ek body fold/scan ve write gram çağrısı0. Normal yeniden derlemeler eski measured kontrol/aday `.text`'leriyle eşleşir; sorgu kaynakları aynı ama machine code/yerleşim aynı değil. Motor aramasına tahmine dayalı düzeltme yapılmadı; kalan quixote ve kod/yerleşim katkısı açık. %11,49 yazma+bakım kazancı önceki ölçümdür, yeniden ölçülmedi. Yeni RAM/disk kazancı veya concurrent/cold sonucu yok. [Kanıt/sınırlar](SEARCH-ATTRIBUTION-10K-20261016.md) |
| Uzun gövdede indeks parçası üretim CPU maliyetini azalt | Dar kazanç uygulandı/ölçüldü: son body-only sürüm, aynı10k/dört dengeli çift, yazma30,859→27,290s; yazma+bakım31,908→28,241s (-%11,49),4/4 hızlı, çift farkları-%10,81…11,93. CPU-%11,86/4/4. Son bakım0,988→0,940s,3/4 düşük; ayrı merge optimizasyonu sayılmaz. Geçici8KiB tablo/63-bit scalar keys yalnız BodyCache'te, query grams eski haliyle aynı. Yeni format/feature yok,122 core dosyanın byte'ı sekiz koşuda aynı. OS private commit9,021→9,107MiB (+88KiB),WS12,986→13,014MiB (+28KiB); sıfır RAM artışı şartı kanıtlanmadı. Read matrix33 düşük/5 yüksek; genel/default kapısı açık, feature kapalı. Payload tekrar çöz/kodla, merge tamponları, kalan arama artışları, query/normal API RAM'i, disk/eski nesil ve concurrent/cold açık. SQLite önceki adımın iki unpaired referansı, son FDB'yle paired gate değil. [Sonuç/kanıtlar](GRAM-BODY-WRITES-10K-20261016.md) |
| Dar aramada gereksiz body normalleştirmesini azalt | Dar kazanç uygulandı/ölçüldü: aynı10k/dört dengeli pair/800 örnekte quixote /28/10 -%10,41, /57/50 -%15,04; ishmael /130/1 -%7,28, /60/200 -%4,17; dördü4/4 hızlı. Geniş38-case21 düşük/17 yüksek, AND quixote whale -%23,35/4/4. ASCII raw pozitif kanıt56 adayda815→0 body fold/scan yapar;56 payload read/CRC/schema korunur.64KiB/8 denemede6 başarı sınırı düşük isabetli ek taramayı durdurur; yeni büyük cache/feature/format yok. Builder-budget içinde/default kapalı; genel kabul kapısı geçmedi.17 artış, yazma+bakım önceki+%3 gözlemi, warm query/normal API RAM'i, disk/eski nesil ve concurrent/cold açık. İlk kullanım proses belleği ve ölçüm sınırları raporda; indeksleme RAM'i/yazma yeniden ölçülmedi. [Sonuç/ham kanıtlar](RAW-TEXT-PROOF-10K-20261016.md) |
| Arama artışlarını aynı sürüm kontrolüyle değerlendir | Ölçüm aracı düzeltildi/doğrulandı; motor hız işi açık. Aynı SHA'lı reader üç çiftte8/8 pooled p95 yüksek (+%0,31–6,39); bunlar kod regresyonu olamaz. Dengeli dört çift/800 örnekte aynı kod3 düşük/5 yüksek (-%1,79…+%2,94); sıfır fark veya otomatik tolerans iddiası yok. Runner artık dengeli4 çift, açık candidate, sıra/hash tasarımı ve örnek doğrulaması; özet paired fark/medyanını da verir ve eski logları okur. Dar sorguya adaptif pencere prototipi hedefte56→56 read/0→0 window hit,38-case9 düşük/29 yüksek; reddedildi ve runtime geri alındı. Source lease korunur; önceki24 artış, yazma/bakım, RAM/disk ve concurrent/cold işler açık. Yeni corpus/DB reset/RAM/write/SQLite performans ölçümü yok. [Kanıt ve sınırlar](BENCHMARK-CONTROL-10K-20261015.md) |
| Tek-sonuç sayfasının guard maliyetini azalt | Dar adım uygulandı/ölçüldü: Windows/plain-path immutable source doğrulamadan önce read-share ile açılır, aynı handle index sahibi/merge worker ömrünce tutulur; write/truncate/delete/rename engellenir. WAL/Legacy/reparse/non-Windows eski guard'da; index guard ve ilk10k source doğrulaması kalır. Aynı10k/üç pair/600 örnekte the /0/1 p95 0,8123→0,2459ms (-%69,73), ileri5000/9950 -%18,27/-%20,34; üçü3/3 hızlı. Geniş38-case14 düşük/24 yüksek; the /0/1 burada da -%72,18/3/3. Üç yoğun-sayfa artışı, diğer matrix artışları ve önceki+%66,89 farkın tam nedensel açıklaması açık. Ayrı instrumented guard0,3663→0,0357ms, source path çağrı5→0/index5→5. Genel kapı geçmedi/default kapalı; RAM/write sonuçları son raporda. Query tepe/normal API, yazma-bakım, RAM/disk, uzun tarama ve concurrent/cold yük açık. [Son kanıt/sınırlar](SOURCE-LEASE-10K-20261015.md), [ilk teşhis/reddedilen deneyler](PAGE-GUARD-10K-20261015.md) |
| Değişmeyen Unicode işaretlerinde normalleştirme aralığını koru | Dar kazanç ölçüldü: mevcut10k/üç çift matrix35 düşük/3 yüksek; zx309→222ms, the zx307→236ms, quixote whale5,83→5,00ms, üçü3/3 hızlı. Query normalizer'ı aynı byte sonucunu daha az aralıkla kopyalar; ek buffer/cache/format/feature yok, builder-budget içinde. Üç çift indexing private9,13→9,18MiB, bakım7,54→8,48MiB, WS12,84→13,21MiB; disk/hash aynı. Toplam32,34→32,03s,2/3 hızlı; genel yazma kazancı değildir. Tek-sonuç the sayfası+%66,89/0,5843ms,0/3 hızlı; diğer iki p95 artışı da açık. Genel RAM/hız kapısı geçmedi/default'a geçiş reddedildi. Query tepe/normal API/genel heap, kalan normalleştirme-tarama, yazma/bakım, RAM/disk ve concurrent/cold yük açık. [Kanıt/sınırlar](CHANGED-RUNS-10K-20261015.md) |
| Metin parçalarının ikinci kopyasını azalt | İki deneme reddedildi ve runtime değişiklikleri geri alındı (2026-10-15). Aynı mevcut10k/üçer pair doğrudan fold32 düşük/6 yüksek; tek residual varyant21/17. quixote whale her iki batch'te0/3 hızlı (+%6,14/+%10,58). İlk the zx3/3 kazancı genel kapıya yetmedi. Prototype Unicode/chunk/reuse ve final default/feature/all-features all-targets, cut/byte/kill/interop tests, Clippy/fmt ve38-case check geçti. Normal release önceki kodla yeniden build edildi. DB yazması/RAM checkpoint yok; önceki RAM sayıları yeni ölçüm değil. Corpus/FDB/cache/SQL hash/format aynı. CPU normalleştirme/tarama, mevcut arama artışları, yazma/bakım, RAM/disk ve eşzamanlı yük açık. [Reddedilme kanıtı](CHUNK-COPY-REJECTED-10K-20261015.md) |
| Uzun/olumsuz taramada normalleştirmeyi hızlandır | İlk dar adım ölçüldü: builder-budget içinde güvenli32-bayt ASCII-prefix kontrolü; Unicode/fold/source/format aynı. Aynı10k/3 pair zx336→309ms/the zx337→317ms,3/3 hızlı; matrix33 düşük/5 yüksek. Default geçişi reddedildi, beş yeni artış açık. Tek RAM/write teyidi private9,14MiB/WS13,34MiB; bakım+0,66MiB, toplam32,36→33,47s; disk aynı. Tek instrumented the zx normalleştirme135,81ms/scan20,84ms; normalizer payı hâlâ büyük, ayrı paired normalizer oranı iddia edilmez. Query tepe ve1000 aktif performansı tekrar ölçülmedi. Tests/Clippy/fmt geçti. Kalan normalleştirme/tarama, chunk kopyaları, genel yazma/bakım/RAM/disk/eşzamanlı yük açık. [Kanıt/sınırlar](WIDE-FOLD-10K-20261014.md) |
| İki karakterli olumlu aramada genel indeks kanıtı | Dar adım ölçüldü: tam-live gramdan scoped alt-parça kanıtı, 64 entry/16 KiB/run; aynı 10k/3 pair he132,27→1,81ms,3/3 hızlı. Profilde candidate payload read0; source kontrolü/hit hydration korunur. Yazma+bakım32,87→32,25s,3/3 düşük; indexing private9,09MiB (+4KiB medyan), disk aynı, WS+0,30MiB. Genel matrix15 düşük/23 yüksek; kanıtsız/olumsuz iki karakter ve uzun parça taraması, diğer p95 artışları açık. Default kapısı başarısız. Default/feature/all-features tests, cut/byte/kill/interop, Clippy/fmt ve son38-case check geçti. Query tepe/1000 aktif belge performansı bu adımda ölçülmedi. [Kanıt/sınırlar](SHORT-COVERAGE-10K-20261014.md) |
| Kesin gram kanıtıyla payload tekrarını azalt | Dar adım ölçüldü: genel3 karakterli parçalar, early-out öncesi source izni/fingerprint guard ve mevcut posting-count. Son3 pair the145→2,30ms/man147→2,63ms; offset5000/9950 önceki büyük fark3/3 çözüldü. Geniş matrix15/38 p95 düşük,23 yüksek; aktif-data17/18 düşük,1 yüksek. Diğer uzun/2 karakterli tarama ve yeni p95 artışları açık. Son tek RAM teyidi private9,19MiB/WS13,32MiB; disk aynı. Önceki3 pair bakım+0,40MiB/yazma+bakım33,22→33,79s, hız işi kapanmadı. İlk source kontrolü228ms search'ün225ms'si; sıfırlanmadı. Default kapısı başarısız/feature aynı. [Kanıt/sınırlar](COVERED-TEXT-10K-20261014.md) |
| Düşük RAM profilinde hızı geri kazan | İlk adım geçmiş kanıtı: borrowed record cursor, genel tüm-gram preflight, mevcut1MiB içinde64KiB hot posting cache. İlk üç paired aktif-data15/18/geniş36/38 p95 düşük;10k indexing private9,07→9,09MiB, disk aynı/bakım+0,46MiB. Yazma+bakım40,69→40,16s (2/3 hızlı) bir hız kapısı değildi. O adımın the ileri offset5000/9950 farkı sonraki covered ölçümünde3/3 çözüldü; güncel23/38 p95 artışı ve iki karakter/uzun tarama işi üst satırdadır. Toplam hız hedefi/default geçiş açık. [İlk adım kanıtı](BOUNDED-SPEED-10K-20261014.md), [son durum](COVERED-TEXT-10K-20261014.md) |
| Giriş/delta/bakımı ortak bütçeye al, disk sözlüğünü sayfalardan oku | Uygulandı/ölçüldü; `experimental-builder-budget`+`commit_streamed`, default kapalı. Corrected3 çiftte indexing111,13→9,13MiB,bakım100,11→7,94MiB,idle21,48→1,74MiB; WS114,73→12,92MiB. SQL3 ayrı referans indexing8,40MiB. Toplam27,24→31,54s (3/3 yavaş), immutable matrix17/21 vewrite-after1000 belge0/18 p95: default hız kapısı reddedildi. Genel Bloom/AND/cache/incremental gram admission var; cold-cache/budget deadlock'u düzeltildi, tam suite/mixed writer/cut/kill/old-reader kontrolleri geçti. Normal API/global heap hedefi kapanmadı. [Kanıt/sınırlar](BOUNDED-MEMORY-10K-20261014.md) |
| SQLite / FDB RAM farkının kök nedenini önce teşhis et | Teşhis raporlandı; RAM çözümü açık. Eski tek allocation snapshot'ında belge27,35MiB+delta indeks29,48MiB+metadata12,51MiB; güncel live5 run103.667 terim girdisi.16MiB payload eşiği total RAM değil ve bu corpus'ta~26MiB'ye aşılır.500 owned girişin yalnız title/text'i12,20–13,08MiB; SQLite aynı transaction'ı tek belgeyle besliyor. Genel field/link indeks kapsamı da farklı. Yeni performans/uygulama iddiası yok. [Kanıt ve sınırlar](ROOT-CAUSE-MEMORY-10K-20261014.md) |
| Tam belge/folded metin çift kopyasını WAL referansıyla azalt | Ölçüldü, hız şartı nedeniyle reddedildi/default kapalı: indexing111→84MiB,bakım102→76MiB; toplam31,09→31,89s,2/3 yavaş. Delta arama1/18 p95 düşük,pozitif16 case3/3 yavaş. Tek-frame encode ve harness row/resident ayrımı düzeltildi; kalıcı codec aynı. Hızlı tek temsilli belge tasarımı açık. [Kanıt](COPY-REDUCTION-10K-20261013.md) |
| Mevcut builder/write bütçeli kombinasyonu ölç | Ölçüldü ve hızdan ödün vermeyen çözüm olarak reddedildi: üç çift, toplam35,17→38,59s (3/3 yavaş), bakım private99,86→96,07MiB.256KiB/2MiB pool'ları total RSS sınırı değil; peak reservation64KiB/1MiB, waits0. Default kapalı kaldı. Gerçek delta/body/caller/metadata bütçesi açık. [Kanıt](BUDGET-MEASURE-10K-20261013.md) |
| Delta RAM gram sözlüğündeki scope/kopya tekrarını azalt | Dar adım ölçüldü: nested scope sözlüğü,3/3 pair toplam hızlı ve indexing/bakım private düşük. Medyan toplam42,995→36,803s, indexing111,75→110,36MiB, bakım100,54→97,58MiB; disk aynı. Delta alt örnek arama17/18 p95 düşük,tek+14µs fark kayıtlı. Belge/body kopyaları hâlâ açık. [Kanıt](DELTA-DICTIONARY-10K-20261013.md) |
| Çok sayıda küçük payload okumasını birleştir | Adaptive kullanım kontrolü tamamlandı; presumption overread%22→%0,78. Yeni38-case36 düşük/2 yüksek; önceki11'in tümü düşük. Kalan artışlar2026-10-13 kullanıcı kararıyla ölçüm dalgalanması olarak kabul edildi. Grouped-read default kapalı kalır. [Kanıt ve kabul](REGRESSION-READS-10K-20261013.md) |
| Normalleştirmede ASCII aralığı ve query token maliyetini azalt | Güvenli8-byte prefix araması ve query fold_into eklendi; tüm Unicode scalar/hizalama/chunk testleri geçti. Aynı grouped features ile11 önceki case p95%4–18 düşük. Reusable finder deneyi17/21 sonucu ile reddedildi ve kaldırıldı. [Kanıt](REGRESSION-READS-10K-20261013.md) |
| OFF1 UTF-8 doğrulama maliyetini düşür | Dar adım ölçüldü: first208→173 ms,5/5 pair hızlı; dört warm query p95%18–27 düşük,12/12 pair hızlı. WS first-use~30 MiB; sampled proses ölçümü, geniş RAM kapısı değil. Strict ilk5 median%3,73 arttı, ek5 karışık; genel opening işi kapanmadı. [Kanıt](UTF8-READS-10K-20261013.md) |
| Kaynak frame tamponunu reuse/pre-plan ile değiştir | Reddedildi ve runtime değişiklikleri geri alındı. İlk deneme RAM+8 MiB; ikinci deneme ilk search hızlı fakat bütün warm p95 eşleşmeleri yavaş. [Kanıt](FRAME-PLAN-10K-20261013.md). Reuse kaldırıldı; bounded multi-frame testi ve proses bellek gözlem aracı korundu |
| Ortak IEEE checksum aritmetiğini hızlandır | Bu dar adım ölçüldü: ilk search381→229 ms, strict open962→582 ms;5/5 eşleşme hızlı. Dört warm query p95 toplam12/12 eşleşmede düşük. CRC/formatlar ve DB hash'leri aynı. [Kanıt](CRC-READS-10K-20261013.md). RAM/yazma ve38-query tekrarlı performans kapsamı açık |
| İlk deferred aramada kaynak belge kopyalama maliyetini kaldır | Bu dar adım ölçüldü: aynı record-read API ve5 pending source ile5/5 çiftte ilk search529→336 ms (%36,44); open+get+search602→407 ms. [Kanıt](BORROWED-SOURCE-10K-20261013.md). Bütün kaynak kontrolleri korunur; CRC/read ve genel açılış işi açık |
| Açılış CRC / source replay / index maliyetini ölç ve tekrarları azalt | Strict ilk adım946→747 ms. Opt-in deferred ikinci adım:752→319 ms, ilk get92 /ilk search360 ms; [kanıt](DEFERRED-OPEN-10K-20261012.md). VFY blok kontrolü298→60 ms open,383→150 ms open+get; [kanıt](BLOCK-OPEN-10K-20261012.md). Record-get ilk107→0,20 ms; [kanıt](SOURCE-RECORD-READS-10K-20261013.md). Warm search%1–4 arttı, opt-in/default değil. SQLite~9 ms seviyesine ulaşılmadı; kaynak search kökeni ve directory maliyeti açık |
| Güncel kodda yazma + flush/merge bakımını SQLite ile yeniden ölç | 2026-10-13 merge+bitmap profili karşılaştırıldı: FDB35,81+1,92=37,73s / SQLite44,95+1,46=46,41s; FDB2/3 çift hızlı, bakım SQLite hızlı. Bu tarihli sonuç korunur. Güncel source-lease builder-budget/streamed profili üç çiftte kontrol26,667+1,007 / yeni27,445+0,991s; toplam medyan27,609→28,436s (+%3,00),1/3 hızlı; bakım2/3 hızlı. Güncel profilin SQLite yazma eşleştirmesi bu adımda yapılmadı; genel yazma/bakım işi açık. [Güncel kontrol](SOURCE-LEASE-10K-20261015.md), [SQLite ile önceki profil](WRITE-MAINTENANCE-10K-20261013.md) |
| Bütün temel test başlıklarını birlikte raporla | Açık: yazma, bakım, get,38 arama/sayfa, açılış, RAM ve disk |
| Arama senaryolarındaki p95 artışını incele | Kapalı —2026-10-13 kullanıcı kararıyla kalan grouped2/default3 artış ölçüm dalgalanması kabul edildi. Ham36/2 ve35/3 sonuçlar korunur; ek istatistiksel kanıt veya bütün iş yüklerinde hız garantisi değildir. [Ölçüm ve kullanıcı kabulü](REGRESSION-READS-10K-20261013.md) |
| RAM: boşta ve indeksleme/bakım tepesini düşür | Bu10k streamed/sayfalı profilin düşük RAM sonucu2026-10-14 kullanıcı tarafından kabul edildi; öncelik bu seviyede hız. Son source-lease3 çift indexing private9,195→9,129MiB ve bakım8,457→8,145MiB, ikisi3/3 düşük; idle1,695→1,527MiB,2/3 düşük. OS peak WS13,000→13,027MiB,2/3 yüksek; sıfır RAM artışı iddiası yok. Bunlar arama/oracle olmayan ayrı proses sayaçları; query tepe belleği, kernel handle belleği ve toplam sistem RAM'i değildir. Normal/default API, genel heap, büyük entry, WAL replay ve concurrent kapsamı açık; düşük RAM kabulü default'a geçiş değildir. [Son üç çift](SOURCE-LEASE-10K-20261015.md), [önceki üç çift](CHANGED-RUNS-10K-20261015.md), [kök neden/uygulama](BOUNDED-MEMORY-10K-20261014.md) |
| Disk: source/index kopyaları ve tutulan eski nesiller | Standart eski nesil temizliği tamam:105 dosya/622.859.277 B, retained core972.664.975→349.805.698 B; source+WAL267.900.709 B, idx+MET81.904.473 B, ready516 B. Canlı byte/hash aynı,10k full-doc ve38-case oracle geçti; eski okuyucu da açar. İki streamed ingestte aynı350MB; current17 core hash-eşit. GC güvenliği, root/source/WAL bozulması, interrupted unlink, explicit/automatic kill, reader/worker pin ve retry testleri geçti. Genel sıkıştırma, dynamic temp/orphan sınırları, concurrent/cold ve genel RAM/hız kapıları açık. [Güncel ölçüm ve sınırlar](RECLAIM-10K-20261017.md) |
| Bakım sürerken okuma/yazma gecikmesini ölç | Açık; eşzamanlı yük ve bloklanma kapsamlı ölçülmedi |
| Soğuk cache ve farklı iş yüklerinde sonuçları doğrula | Açık; mevcut karşılaştırmalar sıcak OS cache, belirli SQLite ayarları |

Bağımsız Rust motoru; SDB/Fundops/Frunner entegrasyonu kapsam dışı.
0.1 fixture korunur; `.fdb/.ready` kaynak, `.idx` cache. Valid cache bozuk kaynağı
gizleyemez. Yeni format gerekirse sürüm/uyumluluk testleri şarttır.


29 Ekim profil devamı açık notları:100lü arama kapısı ve162,41MiB4R process tepe;100lü max2,67sn aşama nedeni henüz ölçülmedi. Büyük yeni tekli uçlarda bağımsız WAL File::open çağrısı140–215ms ölçüldü; eski74,84/125–200ms örneklerinin aynı nedenle olduğu bilinmiyor. Saf scheduler ve fiziksel OS cache miss payı ölçülmedi.1–2 işçi sonuçları karışık; varsayılan ayar değişmedi. İlk idle CLI unsupported-mode hatası, amaçlı SQL iptali ve önceki envanter-audit gözlem açığı korunuyor.
