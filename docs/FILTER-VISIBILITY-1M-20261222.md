# 1 milyon belgede iki arama yavaşlığı — 22 Aralık 2026

0.3.4 doğrulamasının gece koşusunda ekle/sil adımı 7 saat sürdü. Sonuçlar
doğruydu, aramalar saniyeler alıyordu. İki ayrı neden bulundu ve düzeltildi.

## Güncelleme ve silmeden sonra her arama

- **Neden:** Yeni sürümün gizlediği eski kayıtların listesi, bütün parçalar için
  toplam 64 KiB'ta sınırlıydı. Yaklaşık 16 bin gizli kayıttan sonra liste
  saklanmıyor, her arama bütün yeni anahtarları eski parçalarda yeniden
  arıyordu. Yazıcı ve anlık görüntü (DLL) yolu aynı sınırı kullanıyordu; aynı
  kod 0.3.3'te de var.
- **Düzeltme:** Liste her zaman saklanıyor; kayıt başına en çok 1 bit
  (1 milyon kayıtta 125 KB). Commit ve birleştirme yazıcının listesini
  silmiyor, sonraki arama yalnız yeni parçaya bakıyor.

| Ekle/sil, 1 milyon belge, sıcak p50 | Önce | Sonra |
| --- | ---: | ---: |
| Kelime, silmeden sonra | 15.310 ms | 1,6 ms |
| Önek | 15.346 ms | 23 ms |
| Alt dize | 15.330 ms | 6 ms |
| Nadir alt dize | 15.483 ms | 82 ms |
| Bakımdan sonra, kelime | 9.558 ms | 1,0 ms |
| Üç turun toplamı | 7 saatte bitmedi | 35 dakika, yanlış belge 0 |

## Çok farklı değerli alanda aralık filtresi

- **Neden:** Her farklı değerin ayrı kayıt listesi var. Metin araması aralık
  filtresiyle birleşince her aday, aralıktaki bütün listelere tek tek
  soruluyordu.
- **Düzeltme:** 16'dan çok listeden oluşan grup bir kez okunup kayıt başına bir
  bite çevriliyor. Arka arkaya duran listeler tek okumayla geliyor.

| Kelime + `size >= X`, sıcak p50 | Önce | Sonra |
| --- | ---: | ---: |
| 100 bin belge, 1.000 sonuçlu kelime | 31.499 ms | 18,6 ms |
| 100 bin belge, belgelerin yarısı | 26.384 ms | 18,5 ms |
| 1 milyon belge, belgelerin yarısı | 31.422 ms | 163 ms |
| 1 milyon belge, olmayan kelime | 138 ms | 136 ms |

Tantivy 1 milyonda 5–19 ms, SQLite 0,1 ms'nin altında. Kalan süre açık işlerde.

## Testler ve sınırlar

- Yeni testler: saklanan liste, rastgele yazma/silme/birleştirmede her adımda
  sıfırdan hesaplananla karşılaştırılıyor (yazıcı ve anlık görüntü, iki WAL
  modu); aralık filtresi 12 bin farklı değerde bütün belgelerle karşılaştırılıyor.
- Linux: 411 motor ve 23 C ABI testi, clippy temiz. C ABI yüzeyi değişmedi.
- Diğer aramalar, 100 bin belge, sessiz makine, dönüşümlü dört tekrar: çoğu
  ±%5; tam sayım %7 yavaş (50 bin sonuç), önek ve alt dize %11 hızlı.
- Ortam: Google n2-standard-4, pd-ssd, 1 KB sentetik belge (sabit tohum), release
  derleme. "Sonra" ekle/sil koşusunun bir bölümünde aynı makinede başka
  derleme ve ölçüm de vardı; yazma süreleri kıyaslanmaz. 1 milyonluk filtre
  sonucu, sonradan yalnız sık yolu ayrılan bir önceki derlemeyle alındı.
- "Önce" ekle/sil koşusu üçüncü turda durduruldu; ara satırları süreç
  belleğinden alındı (`churn-dig.txt`).
- Ham veriler: `docs/benchmarks/validation-0.3.4/linux/fix-20261222`.
