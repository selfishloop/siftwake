# 0.3.3'e karşı hız: commit ve açılış

21 Aralık 2026. 0.3.3 etiketi ile `982a3c0` (0.3.4 adayı), ikisi de aynı
derleyici ve ayarla kurulup C ABI üzerinden ölçüldü.

**Sonuç:** Gerileme görülmedi. Dayanıklılık, tam denetim, yedek ve kurtarma
işleri commit ve açılışı ölçülür biçimde yavaşlatmadı.

## Ölçüm

trwiki, 50 bin belge (belge başına en çok 200 KB), dosyalar bellekte (sıcak).
Sekiz blok, sıra eski, yeni, yeni, eski ve bir daha aynısı. Her blok boş alana
yükleme ve bakımla başladı, sonunda 50 bin belgenin kimliği, mtime'ı ve boyutu
doğrulandı. Değerler sürüm başına dört bloğun medyanı.

| | 0.3.3 | Yeni | Yeni / eski |
| --- | --- | --- | --- |
| 1 belgelik commit, p50 | 18,67 ms | 18,82 ms | 1,01 |
| 1 belgelik commit, p95 | 29,3 ms | 30,7 ms | 1,05 |
| 100 belgelik commit, p50 | 27,99 ms | 28,43 ms | 1,02 |
| 1 belge silme, p50 | 18,80 ms | 19,05 ms | 1,01 |
| 50 bin belge yükleme | 7,20 sn | 7,24 sn | 1,01 |
| Bakım | 3,86 sn | 3,96 sn | 1,03 |
| Yüklemeden sonra ilk açılış | 6,3 ms | 6,1 ms | 0,97 |
| Sakin açılış, p50 | 4,2 ms | 4,5 ms | 1,09 |
| Commit'lerin hemen ardından açılış, p50 | 59,7 ms | 59,8 ms | 1,00 |
| Tepe RAM (private) | 35,0 MiB | 35,0 MiB | 1,00 |
| Disk | 137,0 MB | 137,0 MB | 1,00 |

- Farklar blokların kendi oynaması içinde. En büyük oran olan sakin açılışta
  bloklar 0.3.3'te 3,4–5,0 ms, yenide 4,1–4,9 ms; 0,4 ms'lik fark kesin değil.
- İlk denemedeki tek çift yeni sürümü küçük commit'te %40 hızlı gösterdi
  (31 → 19 ms). Dört çiftte tekrarlanmadı; gürültü sayıldı.
- Son commit'lerden sonra bakım bitmeden kapatılan veritabanı iki sürümde de
  60 ms'de açılıyor, sakin olan 4–5 ms'de. Bu yeni değil.

Ham çıktı, betik ve özet: `docs/benchmarks/versus-033-50k-20261221/`
(`run2`; `run1` ilk çift). Ölçüm modu: `tools/native_capi`, `versus`.

## Ölçülmeyen

Sorgu hızı, soğuk dosyalar, yavaş disk, 50 binin üstü ve Linux. Linux'ta commit
artık yayından önce klasörü bir kez daha sync ediyor; bedeli bilinmiyor.
Windows'ta bu adım yok.
