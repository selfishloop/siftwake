# Elektrik kesintisi benzetimi — 19 Aralık

Soru: elektrik herhangi bir anda kesilirse onaylanmış belge kaybolur mu,
yarım işlem kalır mı, veritabanı açılır mı?

**Cevap: onaylı belge kaybı ve yarım işlem bulunmadı. Dört durumda veritabanı
açılmıyordu; dördü de düzeltildi.** Bu bir benzetim, gerçek kesinti değil.

## Yöntem

- Motorun sync, yeniden adlandırma, silme ve klasör sync işlemleri
  `src/durable.rs` üzerinden geçiyor. Yayın derlemesinde yalnız işlemi yapar;
  test derlemesinde `src/durable/recorder.rs` kaydeder.
- Her noktada, kesintiden sonra diskte kalabilecek klasörler kurulur. Son
  sync'ten sonraki baytlar: hiç, hepsi, yalnız boyut (sıfırlar), yarısı, yarısı
  ve sıfırlar, rastgele sektörler. Klasör sync'i görmemiş ad değişiklikleri:
  - `Journal` (NTFS, ext4): değişikliklerin baştan bir bölümü kalır;
  - `Posix`: herhangi bir alt kümesi kalır.
- Her klasör açılır (mühürlü ve sıkı açılış dönüşümlü). Belgeler ve üç arama
  modelle karşılaştırılır; sonra yazma, bakım, yeniden açma ve tam denetim.
- İş yükleri: ilk oluşturma, ekleme, güncelleme, silme, birleştirme, geri
  kazanma, yeniden açma; hafif WAL katmanı; büyük belge.
- Denetimin denetimi: `.fdb` ya da `.pending` sync'i yok sayılınca test hata
  buluyor.

## Bulunan ve düzeltilen

| Durum | Önce | Kimi etkiler | Şimdi |
| --- | --- | --- | --- |
| İlk oluşturma sırasında kesinti | `source files exist without publication marker`; klasör bir daha açılmıyor | Varsayılan ayar ve C ABI; içinde belge yok | Yeni veritabanı olarak açılır |
| Günlüğün sonu sıfır | `invalid transaction header` / `checksum/footer mismatch` | Yalnız `streamed_wal_layer` (varsayılan kapalı, C ABI kullanmaz) | Onaysız son parça kesilir |
| Yayın kaydı, koşu dosyasının adından önce kalıcı oluyor | `file not found` | Adları sırasız kalıcılaştıran dosya sistemleri; Windows değil | Yayından önce klasör sync'i |
| C ABI işaret dosyası yarım | `SW_REBUILD_REQUIRED` | C ABI'nin ilk açılışı; içinde belge yok | Dosya yeniden yazılır |

- İlk üçünü benzetim buldu; dördüncüsü kod okumasıyla bulundu ve C ABI
  testiyle sınandı.
- İçinde belge olabilecek hiçbir klasör "yarım oluşturma" sayılmaz: koşu
  dosyası, daha uzun ya da farklı içerikli günlük hata kalır.
- Sıfırlı son yalnız en az bir bütün sektör sıfırsa ve arkasında geçerli işlem
  yoksa kesilir. Sync sözünü tutmayan bir diskte onaylı son işlem de böyle
  görünebilir.

## Sonuç

Düzeltmelerden sonra, bütün durumlar
([log](benchmarks/power-loss-20261219/all-states.log)):

| İş yükü | Ad modeli | Açılan durum | Hata |
| --- | --- | ---: | ---: |
| Varsayılan | Journal | 1.853 | 0 |
| Varsayılan | Posix | 2.237 | 0 |
| Hafif WAL | Journal | 1.221 | 0 |
| Hafif WAL | Posix | 1.439 | 0 |
| Büyük belge | Journal | 681 | 0 |
| Toplam | | **7.431** | **0** |

Olağan test koşusu bir örnek açar; `FDB_POWER_LOSS_ALL=1` hepsini.

## C ABI

Yüzey değişmedi, sürüm 4. Motor düzeltmeleri `sw_content_open` yolunda geçerli.
Yeni test: `a_first_open_cut_short_opens_again`.

## Kapsam dışı

- Gerçek kesinti ve diskin kendi önbelleği. Benzetim, tamamlanan sync'in kalıcı
  olduğunu varsayar.
- Linux'ta koşu: Posix modeli Windows'ta çalıştırıldı.
- Hız: Windows'ta eklenen klasör sync'i işlem yapmaz; Linux'ta yayın başına bir
  klasör sync'i ekler. Commit ve açılış süresi ölçülmedi.
- Disk dolması, okuma/yazma hatası, sonradan bozulan belge: plandaki 3–5.
