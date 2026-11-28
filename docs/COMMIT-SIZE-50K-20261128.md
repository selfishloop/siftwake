# Commit boyu ve indeks bütçesi, 50k — 28 Kasım

Loglar: [commit-size-20261128](benchmarks/commit-size-20261128/). Kod
değişmedi; commit boyu ve indeks bütçesi geçici ortam değişkenleriyle
denendi ve geri alındı.

## Sonuç

**1.000 belgelik commit, bugünkü 500'e göre yüklemeyi %29 kısaltıyor ve RAM'i
artırmıyor.** Mevcut 4 MiB'lık indeks bütçesine sığıyor: bütçe bu corpus'ta
~1.100 belgede doluyor. Bütçeyi gevşetip 2.000 ya da 5.000 belgelik commit
atmak daha fazla hızlandırmıyor. RAM sınırını gevşetmek gerekmiyor.

**50k yükleme + bakım, 2 tur (sıra ikinci turda ters):**

| Commit boyu | Siftwake toplam | Yazma | Bakım | Tepe private commit | Tantivy toplam | Tantivy tepe |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 500 (bugünkü kıyas) | 20,52 / 20,48 s | 14,52 / 13,57 s | 3,27 / 3,64 s | 20,0 / 19,9 MiB | 9,22 / 10,14 s | 43,0 / 43,3 MiB |
| 1.000 | **13,52 / 15,69 s** | 9,57 / 11,21 s | 1,31 / 1,39 s | 19,8 / 19,0 MiB | 8,00 / 7,83 s | 46,4 / 47,0 MiB |
| 2.000 (bütçe 10 MiB) | 16,61 / 16,13 s | 10,14 / 9,77 s | 3,15 / 3,03 s | 19,3 / 18,4 MiB | 6,48 / 6,21 s | 52,2 / 53,4 MiB |
| 5.000 (bütçe 24 MiB) | 16,35 / 16,32 s | 10,86 / 10,83 s | 1,96 / 1,92 s | 25,6 / 25,8 MiB | 5,51 / 5,37 s | 63,3 / 59,9 MiB |

- **Commit başına sabit maliyet büyük.** 500'den 1.000'e yazma ~4 s kısalıyor:
  run sayısı 100'den 50'ye iniyor, merge'ler azalıyor.
- **2.000 ve 5.000 daha iyi değil.** Yazma ~10 s'de kalıyor, bakım dalgalanıyor.
  Nedeni ölçülmedi; aday: büyük commit'te gram tablosu büyüyor ve bellek
  erişimi pahalılaşıyor, merge deseni değişiyor.
- **RAM:** 2.000'e kadar tepe aynı (~19–20 MiB); 5.000'de 25,7 MiB.
- **Tantivy büyük commit'ten daha çok kazanıyor:** 9,7 → 5,4 s. Aynı commit
  boyunda oran 500'de 2,1 kat, 1.000'de 1,85 kat, 5.000'de 3,0 kat.
  En iyi ayarlar karşılaştırılınca: Siftwake 1.000'de 14,6 s, Tantivy
  5.000'de 5,4 s; Tantivy'nin tepe belleği o ayarda 60–63 MiB.
- **Disk:** Siftwake 270,5 MB (1.000'de 273,8, 4 run); Tantivy 124,9–128,4 MB.

**Arama** (yükleme sonrası, sıcak cache, 10 sorgu, 20 tekrar, medyanların
toplamı; aynı makinede Tantivy de):

| Commit boyu | Siftwake ilk sayfa + 50 | Siftwake tam + 50 | Tantivy ilk sayfa + 50 | Tantivy tam + 50 |
| --- | ---: | ---: | ---: | ---: |
| 500 | 7,13 / 7,17 ms | 9,50 / 9,48 ms | 10,68 / 10,76 ms | 12,95 / 12,88 ms |
| 1.000 | 7,94 / 7,75 ms | 10,32 / 9,87 ms | 10,33 / 10,77 ms | 12,65 / 12,54 ms |
| 2.000 | 7,23 / 7,26 ms | 9,50 / 9,54 ms | 10,00 / 9,90 ms | 11,96 / 11,78 ms |
| 5.000 | 8,22 / 8,18 ms | 9,13 / 9,40 ms | 9,70 / 9,69 ms | 11,25 / 11,54 ms |

1.000'de son durumda 4 run kalıyor (diğerlerinde 3), ilk sayfa %10 yavaş.
Sonuçlar bütün koşularda aynı (toplam ve sonuç sayısı).

## Ne anlama geliyor

- Toplu yükleme yapan uygulamaya önerilecek commit boyu ~1.000 belge.
  `commit_chunked` girdiyi 32 değişiklik / 512 KiB'lık parçalara bölüyor;
  toplu yükleme için bu çok küçük (ölçülmedi).
- Resmî kıyaslar 500'lük commit kullanıyor. Siftwake'in en iyi noktası
  1.000, Tantivy'ninki daha büyük. Hangi boyda kıyas yapılacağı karar ister.
- Commit'in sabit maliyetini düşürmek (yeniden açma, dosya ve manifest
  işlemleri) küçük commit'leri doğrudan hızlandırır.

## Yöntem ve sınırlar

- Motor `a9ae393` + geçici `FDB_INDEX_ALLOWANCE_MB`, düzenek + geçici
  `BENCH_BATCH`. 50k trwiki (SHA `881756DA…CF12`), özgün gövdeler,
  `maintain_idle` + türetilmiş önbellekler. Tantivy 0.27.0, 1 işçi, 32 MB arena.
- 2 tur; ilk tur 500 → 5.000 sırasıyla iki motor dönüşümlü, ikinci tur ters.
  Makine bu koşuda kararlıydı (aynı ayarda turlar arası fark çoğunlukla
  %5'in altında; Siftwake 1.000'de %16).
- Bütçe sınırı: varsayılan 4 MiB ile 2.000 belgelik commit 1.118. belgede
  reddedildi ([fit](benchmarks/commit-size-20261128/fit/)).
- Ölçülmedi: soğuk cache, eşzamanlı arama, 1.000–2.000 arası boylar, nedenler.

## Ek: commit boyu aynı, RAM bütçesi büyük

İstenen deney commit boyunu değil, motorun bellek bütçesini büyütmekti. Hızı
etkileyen bütçe: run indeksi yazılırken her terimin dizin kaydı JSON'a
çevrilip geçici dosyaya dökülüyor, sonra geri okunup ayrıştırılıyor
(`posting_spool`). Kayıtlar bir bütçeye kadar bellekte tutuldu, aşılınca
eskisi gibi döküldü; dosyalar byte byte aynı (test). **Geri alındı**
(kullanıcı kararı); kod değişmedi.

500'lük commit, 4 tur, temiz koşu ([log](benchmarks/posting-memory-20261128/clean/)):

| Bütçe | Toplam | Yazma | Bakım | Tepe private commit |
| --- | ---: | ---: | ---: | ---: |
| 0 (bugünkü) | 20,45 s | 13,57 s | 3,57 s | 18,3–19,9 MiB |
| 4 MiB | 19,72 s | 12,15 s | 4,17 s | 28,6–29,8 MiB |
| 16 MiB | 18,60 s | 12,08 s | 3,21 s | 38,7–39,7 MiB |

Yazma %10,5 kısalıyor, ama tepe RAM bütçeden fazla artıyor (+10 / +20 MiB):
terim başına `String` tahsisleri, `Vec` büyümesi ve ön plan commit'i ile
arka plan merge'ünün aynı anda bütçe tutması. Arama ve sonuçlar aynı.
Yeniden denenirse: kayıtları son ikili biçimde tek bir bayt tamponunda tutmak
(bütçe = gerçek bellek) ve merge bütçesini ayrı, küçük tutmak.
İlk koşu ([log](benchmarks/posting-memory-20261128/)) aynı anda test paketi
çalıştığı için kirli; sayılmadı.
