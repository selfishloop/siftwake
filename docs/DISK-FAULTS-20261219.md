# Disk dolması, okuma ve yazma hatası — 19 Aralık

Soru: disk dolarsa ya da bir okuma/yazma hata verirse onaylı belge kaybolur
mu, motor ne bildirir, hata geçince çalışmaya devam eder mi?

**Cevap: onaylı belge kaybı ve yarım işlem bulunmadı. Hata bildirimi ve hata
sonrası davranışta beş sorun bulundu ve düzeltildi.** Hatalar testte bilerek
verdirildi; gerçek dolu disk ya da arızalı disk kullanılmadı.

## Yöntem

- Motorun dosya açma, okuma, yazma, uzatma, sync, taşıma ve silme işlemleri
  test derlemesinde `src/durable/fault.rs` üzerinden geçer. Yayın derlemesi
  doğrudan standart dosya türlerini kullanır.
- Üç hata: `Full` (o noktadan sonra yazan her işlem "disk dolu" der, hata
  kaldırılana kadar), `Write` (tek yazma/taşıma/silme hatası), `Read` (tek
  açma/okuma hatası). Başarısız yazma, baytlarının yarısını bırakır.
- İş yükü her seferinde başka bir işlemde hatayla koşulur: ekleme, güncelleme,
  silme, birleştirme, geri kazanma, yeniden açma. Hatadan sonra belgeler ve
  aramalar modelle karşılaştırılır, reddedilen commit tekrarlanır, sonunda
  bakım, sıkı açılış ve tam denetim yapılır.
- Varsayılan ayar ve isteğe bağlı hafif WAL katmanı ayrı koşuldu.

## Bulunan ve düzeltilen

| Durum | Önce | Şimdi |
| --- | --- | --- |
| Açılışta ya da bakımda dosya başlığı okunurken geçici okuma hatası | "Veri bozuk"; C ABI'de `SW_REBUILD_REQUIRED`, host sağlam indeksi baştan kurabilirdi | G/Ç hatası; C ABI'de `SW_IO_ERROR` |
| Commit sırasında disk doluyor | Motor kendini kapatıyor, yeniden açılana kadar arama da yapılamıyor | Commit reddedilir; motor açık kalır, arama sürer, yer açılınca aynı commit geçer |
| Reddedilen commit ya da yarım kalan birleştirme | Yarım dosyalar sonraki yayına kadar kalıyor, dolu diskte yer tutuyor | Hemen silinir |
| Arka planda önbellek kurulurken disk doluyor | O parçanın önbelleği yeniden açılana kadar bir daha denenmiyor; aramalar doğru ama yavaş | Açık çalışırken 30 saniye sonra yeniden denenir |
| Sıralama önbelleğinin adı okunurken hata | Sağlam önbellek "tanınmıyor" diye siliniyor | Dokunulmaz, hata bildirilir |

- İlkini tam tarama buldu. Yarım dosyayı yeni bir test, diğerlerini kod okuması
  buldu; sonuncusu ayrı bir testle sınanmadı.
- Geri okunan baytlar yazılandan farklıysa motor eskisi gibi kapanır; açık
  kalma yalnız G/Ç hatası içindir.
- Yayının son adımı (taşıma) hata verirse sonuç diskte belirsizdir. Motor
  yalnız o zaman eskisi gibi kapanır ve yeniden açma ister.
- Hafif WAL katmanında günlüğe yazma hatası motoru hâlâ kapatır; onaylı veri
  yerinde kalır. C ABI bu katmanı kullanmaz.
- Arka plandaki bir birleştirmenin hatası bir kez, sonraki bakım çağrısından
  (`tick`) döner. 21 Aralık'a kadar sonraki commit'ten de dönebiliyordu:
  gerçekten dolu diskte, yer açıldıktan sonraki ilk commit reddediliyordu.
- Hafif WAL katmanında aynı şey arka plan boşaltmasında da vardı ve orada
  motoru da kapatıyordu. Artık yarım boşaltma bırakılır, eksiksiz duran WAL ile
  devam edilir ve sonra yeniden denenir (21 Aralık).
- Birleştirmeye yer yokken gelen küçük commit'ler 20 parçadan sonra
  birleştirmeyi önce kendileri dener ve olmazsa onun hatasıyla reddedilir;
  yoksa parçalar ve açık dosyalar sınırsız birikiyordu.

## Sonuç

Her hata noktası ayrı bir koşudur ([önce](benchmarks/disk-faults-20261219/before-fix.log),
[sonra](benchmarks/disk-faults-20261219/after-fix.log)):

| Ayar | Hata | Nokta | Önce başarısız | Sonra başarısız |
| --- | --- | ---: | ---: | ---: |
| Varsayılan | Disk dolu | 636 | 0 | 0 |
| Varsayılan | Tek yazma | 773 | 0 | 0 |
| Varsayılan | Tek okuma | 1.544 | 4 | 0 |
| Hafif WAL | Disk dolu | 414 | 0 | 0 |
| Hafif WAL | Tek yazma | 493 | 0 | 0 |
| Hafif WAL | Tek okuma | 1.118 | 4 | 0 |
| Toplam | | **4.978** | **8** | **0** |

- Önceki koşuda "disk dolu" satırlarının 0 olması, motorun kapanıp yeniden
  açılmasını test o zaman kabul ettiği içindir. Şimdi varsayılan ayarda dolu
  disk motoru kapatırsa test başarısız olur.
- Arka plan işlerinin zamanlaması değiştiği için nokta sayısı koşudan koşuya
  birkaç adet oynar; tablo sonraki koşunun sayılarıdır. Bir noktaya (hafif WAL,
  disk dolu) o koşuda ulaşılmadı, 4.977 hata verdirildi.
- Ayrı testler: dolu diskte açma ve okuma, art arda reddedilen commit'lerin
  dosya bırakmaması, yer açılınca önbelleğin kurulması.

Olağan test koşusu hata türü başına 30 kadar nokta dener;
`FDB_DISK_FAULT_ALL=1` hepsini.

## C ABI

Yüzey değişmedi, sürüm 4. Yeni test
`refused_writes_are_io_errors_and_the_session_goes_on`: engellenen yazma
`SW_IO_ERROR` döner, arama sürer, engel kalkınca aynı oturum yazar; yalnız
belirsiz yayın `SW_POISONED` verir ve yeniden açınca düzelir. Engel, dosya
adlarını önceden klasörle tutarak kuruldu. Hata kodlarının host için anlamı
[README](../capi/README.md)'ye yazıldı.

## Kapsam dışı

- Gerçek dolu disk, kota, çıkarılan ya da arızalı disk.
- Eşlenmiş (mapped) bellekten okurken disk hatası: Windows bunu okuma hatası
  olarak değil süreç istisnası olarak verir; sınanmadı.
- Klasör listeleme ve dosya boyutu sorgusu hataları.
- Aynı anda süren okuyucularla hata; Linux; commit ve açılış hızı.
