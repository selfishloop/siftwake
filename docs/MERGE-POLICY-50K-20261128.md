# Merge politikası denemesi, 50k — 28 Kasım

Loglar: [merge-policy-20261128](benchmarks/merge-policy-20261128/).
Kod değişmedi; ayarlar geçici ortam değişkenleriyle denendi ve geri alındı.

## Sonuç

**Varsayılan değişmedi.** Fark ölçüm gürültüsünün içinde. Aynı ayarın
turları 18 ile 28 s arasında oynadı.

Mevcut politika 4 benzer boyutlu run'ı birleştiriyor; bir run en fazla 64 MiB.
50k yüklemede 34 merge, sonunda 3 run. Denenenler: 8'li birleştirme ve
128 MiB sınır.

**İkinci tur, 4 tur dönüşümlü, medyanlar:**

| Ayar | Toplam | Yazma | Bakım | Türetilmiş | CPU | Run | Disk | İlk sayfa + 50 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 4'lü, 64 MiB (şimdiki) | 23,19 s | 15,27 s | 4,41 s | 3,61 s | 35,5 s | 3 | 270,5 MB | 7,68 ms |
| 4'lü, 128 MiB | 24,62 s | 15,81 s | 2,78 s | 6,75 s | 34,6 s | 2 | 263,6 MB | 7,15 ms |
| 8'li, 128 MiB | 26,64 s | 17,82 s | 2,10 s | 6,51 s | 36,5 s | 2 | 263,6 MB | 7,57 ms |

İlk turda (2 tur) 8'li + 128 MiB en iyisiydi: toplam 19,2 s'ye karşı 20,5 s,
bakım 1,5'e karşı 3,9 s, CPU 26,7'ye karşı 32,0 s. İkinci turda bu sıra
bozuldu.

- **Tutarlı olanlar:** 128 MiB sınırı sonda 2 run bırakıyor. Bakımın sonundaki
  merge'ler kısalıyor (4,4 → 2,1–2,8 s), disk %2,5 azalıyor, ilk sayfa + 50
  belge toplamı %7–12 hızlanıyor.
- **Bedeli:** sözlük kurulumu uzuyor (3,6 → 6,5–6,8 s). Daha büyük bir run'ın
  sözlüğü daha uzun sürüyor ve run başına paralellik azalıyor. Bakımdaki
  kazancı yiyor.
- **Sonuçlar** bütün ayarlarda aynı (toplam ve sonuç sayısı).
- **Ölçülmedi:** yükleme sırasında eşzamanlı arama. 8'li birleştirmede ara
  aşamada run sayısı artıyor.

## Neden karar verilemedi

Makine (Ryzen 7 7840HS dizüstü, "Dengeli" güç planı) aynı ayarda turdan tura
%50 oynuyor. %5–10'luk etkiler bu gürültüde ölçülemiyor. Önce ölçüm
ortamını sabitlemek gerekiyor: fişe takılı, "Yüksek performans" planı,
arka plan uygulamaları kapalı.

## Yöntem

- 50k trwiki (SHA `881756DA…CF12`), 100 commit × 500 belge, `maintain_idle` +
  türetilmiş önbellekler, sonra 10 sorgu × 8 varyant × 20 tekrar arama.
  Sıcak cache, tek süreç.
- Motor `3d40e7d` + geçici `FDB_MERGE_FANOUT` / `FDB_MERGE_CAP_MB`.
  Sıra her turda tersine döndü.
