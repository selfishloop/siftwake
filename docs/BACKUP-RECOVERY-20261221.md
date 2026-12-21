# Açıkken yedek ve bozuk veritabanından kurtarma

21 Aralık 2026, 0.3.4 planının 5. işi. Sürüm hâlâ 0.3.3.

**Sonuç:** Veritabanı açıkken yedeklenebiliyor ve bozulmuş bir veritabanının
sağlam belgeleri yeni bir klasöre çıkarılabiliyor. Bozuk bir belge artık C ABI
oturumunu kapatmıyor. 50 bin belgede yedek 0,1 sn, kurtarma 1,6–2,0 sn sürdü.

| Nereden | Yedek | Kurtarma |
| --- | --- | --- |
| Rust | `Snapshot::backup` | `recover` |
| Komut satırı | `siftwake <klasör> --backup <yeni>` | `siftwake <klasör> --recover <yeni>` (kayıp varsa çıkış kodu 1) |
| C ABI | `sw_content_backup` | `sw_content_recover` |

C ABI sürümü 5 kaldı: 5 henüz yayınlanmadı, yeni çağrılar ona eklendi. Disk
biçimi değişmedi.

## Yedek

- Bir anlık görüntü kopyalanır; o sırada yazma, birleştirme ve arama sürer.
- Kopyalanan her kaynağın CRC'si karşılaştırılır. Tutmazsa yedek alınmaz.
- Yayın dosyası en son yazılır: yarım kalan kopya veritabanı olarak açılmaz.
  Hata ya da iptalde yeni dosyalar silinir.
- Ana indeksler de kopyalanır (%15 yer). Belge başına CRC yalnız orada durur.
  İndekssiz ilk sürümde yedekteki tek bozuk bayt bir commit'in tamamını, sınamada
  1.000 belgeyi, kaybettiriyordu; indeksle tek belge kayboluyor.

## Kurtarma

- Bozuk klasör yalnız okunur. Açılmıyor olması engel değildir.
- Sağlam kaynak olduğu gibi kopyalanır. Bozuk kaynakta her belge tek tek
  denetlenir, sürüm numaraları korunur.
- Bozuk belgenin yerine silme kaydı konur; yoksa eski sürümü güncelmiş gibi geri
  gelirdi. Kaybolanlar adıyla listelenir.
- İki durumda liste kesin değildir ve rapor bunu söyler:
  - `unnamed_damage`: kaynakla birlikte indeksi de bozuk.
  - `publication_lost`: `.ready` bozuk. Bulunan bütün kaynaklar kullanılır; az
    önce silinen ya da değişen belgeler geri gelebilir.
- 0.3 öncesi veritabanları desteklenmez.

## Bozuk belgeyle çalışmaya devam

- Sağlaması tutmayan belge `Error::Damaged` verir, C ABI'de `SW_DATA_DAMAGED`
  (−17). Oturum açık kalır. Önceden `SW_REBUILD_REQUIRED` idi ve kapatırdı.
- Bozuk belgeye rastlayan birleştirme bir şey yayınlamaz, o dosyayı kenara ayırır;
  bakım öbür dosyalarla sürer. Host bir kez `SW_WARNING_MAINTENANCE_LIMITED` alır.
- Hasar yalnız indeksteyse sonraki açılış indeksi yeniden kurar.

## Sınama

| Sınanan | Sonuç |
| --- | --- |
| Yazma, silme ve birleştirme sürerken 16 yedek | Hepsi anlık görüntüyle aynı |
| Yedek sırasında her yazma noktasında hata ve dolu disk | Geride dosya kalmadı |
| Kaynaklarda örneklenen baytlar, indeks sağlam | Her hasarda en çok 1 belge kayıp, hep adıyla |
| Aynı baytlar, indeks de bozuk | Raporlanmayan kayıp yok |
| Her dosya silinmiş, yarım ya da sıfırla dolu | Aynı |
| Kurtarma sırasında her okuma ve yazma noktasında hata | Yanlış belge yok, yarım klasör kalmadı |
| Süreç öldürme, işlem başına 24 kez | Yedek: 21 açılmayan, 3 tam. Kurtarma: 8 açılmayan, 16 tam. Eksik açılan 0 |
| C ABI, `tick` ile | Bozuk belge oturumu kapatmadı, yazma ve bakım sürdü, kurtarma onu adıyla bildirdi |

Bütün kurtarmalarda kaynak klasörün baytları değişmedi. Test paketi: 431 geçti,
0 hata, 28 atlanan (283 kütüphane, 126 diğer motor, 22 C ABI); fmt ve clippy
temiz. Sekiz eski testin beklediği hata türü `Damaged` oldu; iki birleştirme
testi artık hata yerine "yayınlanmadı ve kenara ayrıldı" bekliyor.

## Ölçüm

trwiki, 50 bin belge (belge başına en çok 200 KB), DLL üzerinden, dosyalar
bellekte (sıcak), bir oturum.

| | Değer |
| --- | --- |
| Yedek, 100 MB | 102–110 ms (5 koşu) |
| Yedeğin ilk açılışı | 291 ms (indekssiz: 1.385 ms) |
| Sonra arama önbelleklerinin kurulması | 8,2 sn, arka planda |
| Sağlam veritabanından kurtarma | 1,64 sn |
| Bir baytı bozuk veritabanından kurtarma | 2,04 sn; 49.999 belge, 1 kayıp adıyla |
| Süreç tepe RAM'i (private) | Yedekte artmadı; hasarlı kurtarmada 18,6 → 19,7 MB |

Yedek ara vermeden tekrarlanırken tek okuyucu (5 saniyelik ikişer blok, bütün
cevaplar doğrulandı):

| | Yedeksiz | Yedekle |
| --- | --- | --- |
| Sorgu (5 sn) | 10.742–10.998 | 8.856–9.461 (yaklaşık −%16) |
| p50 | 0,15–0,16 ms | 0,20–0,22 ms |
| p95 | 1,05–1,08 ms | 1,27–1,41 ms |

Ölçümden sonra tek motor değişikliği yapıldı: birleştirmenin rastladığı bozuk
indeksin mührünü silmek. Ölçülen yolların dışında.

Ham çıktı ve betik: `docs/benchmarks/backup-recovery-50k-20261221/`.

## Sınırlar

- Bozuk belgeye denk gelen **arama** da `SW_DATA_DAMAGED` döndürür; bozuk belgeyi
  atlayıp kalanını vermez.
- Kenara ayrılan dosyadaki eski sürümlerin yeri, kurtarmaya kadar geri alınmaz.
- Yedek tamdır, artımlı değildir; aynı klasöre ikinci kez alınamaz.
- Ölçülmedi: soğuk dosyalar, yavaş disk, 50 binin üstü, Linux, yedeğin yazma
  hızına etkisi. Commit ve açılışın 0.3.3 ile kıyası sürümden önce yapılacak.
