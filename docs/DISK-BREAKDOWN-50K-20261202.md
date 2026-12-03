# Disk dökümü: Siftwake ve Tantivy, dosya türüne göre — 50k, 2 Aralık

Soru: Siftwake diskte Tantivy'nin 1,32 katı. Fark nereden geliyor? Run
dosyalarını birleştirmek (29 Kasım tasarımı, D) diski küçültür mü?

## Düzenek

- Betik: [`disk-breakdown-20261202/run.ps1`](benchmarks/disk-breakdown-20261202/run.ps1).
  Her motor bir kez seed'lendi (yükleme + bakım), dosyalar boyutlarıyla
  listelendi, slot boşaltıldı. Dosya listeleri `*.files.json`.
- İkili: `tools/native_tantivy` bench aracı, motor `2629e65`.
- Corpus: denetlenmiş cap200k Türkçe corpus'un ilk 50.000 belgesi, özgün
  gövdeler.
- Tantivy iki şemayla seed'lendi:
  - kelime (`BENCH_MATCH=word`; kelime ve önek aramasının şeması): kelimeler,
    konumsuz, fieldnorm'suz;
  - alt dize (`substring`): bütün trigram'lar.
  Başlık, metin ve öznitelikler saklanıyor; anahtar hızlı alan. Öznitelik
  alanları Tantivy'de indekslenmiyor.
- Tantivy'nin kelime seed'i iki kez Windows "Access is denied" ile düştü,
  üçüncüde geçti (`retries.log`). Daha önce de görülen düzenek sorunu.
- Boyut dosya uzunluğu. Küme artığı (NTFS 4 KiB) dahil değil.

## Sonuç

| | Siftwake | Tantivy, kelime | Tantivy, alt dize |
| --- | ---: | ---: | ---: |
| Toplam | **169,6 MB** | **127,6 MB** | **137,8 MB** |
| Dosya sayısı | 19 (2 run) | 58 (9 segment) | 58 |

Türüne göre (MB):

| İçerik | Siftwake | Tantivy, kelime | Fark |
| --- | ---: | ---: | ---: |
| Belge gövdeleri | `.fdb` 116,2 | `store` 99,9 | +16,2 |
| Kelime indeksi | `words.idx` 31,1 | `idx` 15,4 + `term` 12,2 = 27,6 | +3,5 |
| Alt dize indeksi | `grams.idx` 11,9 | yok | +11,9 |
| Alan posting'leri, kayıtlar, sıralama, mühür | `idx` 7,4 + `records04` 2,2 + `order` 0,6 + `seal` 0,2 = 10,4 | `fast` + `fieldnorm` 0,05 | +10,4 |
| **Toplam fark** | | | **+42,0** |

1. **Gövdeler, +16,2 MB.** Siftwake her belgeyi ayrı sıkıştırıyor, Tantivy
   16 KiB'lık blokları. 29 Kasım ölçümü bunu öngörmüştü: belge başına 116 MB,
   16 KiB blok 100,9 MB; blok, 50 belgelik sayfayı +0,40 ms pahalılaştırıyordu
   ([COMPRESSION-PROBE-50K-20261129.md](COMPRESSION-PROBE-50K-20261129.md)).
   Kullanıcı kararı: hızdan ödün yok, belge başına.
2. **Kelime indeksi, +3,5 MB (%13).** Sözlükler aynı işi yapıyor; fark
   biçimde. Neyin büyük olduğu (posting kodlaması mı, kelime metni mi)
   ayrılmadı.
3. **Gram dosyası, +11,9 MB.** Siftwake bakımda alt dize için de kuruyor.
   Tantivy'nin kelime şeması alt dize araması yapamıyor; alt dize için ayrı
   bir indeks gerekiyor (37,8 MB idx + term). Yani iki modu birlikte tutmak
   Siftwake'te 43,0 MB, Tantivy'de iki ayrı indeks 65,4 MB.
4. **Alan posting'leri ve kayıtlar, +10,4 MB.** Siftwake öznitelik alanlarını,
   kapsamı ve bağlantıları indeksliyor, kayıt tablosu (sürüm, CRC, ofset)
   tutuyor. Tantivy şemasında bunların karşılığı yok. Aynı iş değil.

## Run dosyalarını birleştirmek diski küçültür mü

Hayır. Baytlar aynı kalır. Kazanç yalnız başlıklar ve küme artığı: run başına
3 dosya azalınca ~6 KiB, toplamda %0,01 civarı.

Dosya sayısında da Tantivy önde değil: 50k'da 58 dosya (9 segment × 6 dosya +
meta ve kilitler), Siftwake 19.

## Diski küçültmek için seçenekler

Her biri ayrı karar ve ölçüm ister.

- **Gram dosyasını opsiyonel yapmak** (−11,9 MB, %7): alt dize araması
  istenmeyen kurulumlarda. Tantivy'nin kelime şemasıyla aynı işi yapan
  kurulum o zaman ~158 MB.
- **Gövdeleri blokla sıkıştırmak** (−15 MB): 29 Kasım'da hız için
  reddedildi.
- **Kelime sözlüğünün biçimi** (en çok −3,5 MB, Tantivy düzeyine): önce
  sözlüğün içinin dökümü.

## Ölçülmeyenler

- Küme artığı ve dosya sistemi meta verisi.
- Merge sonrası tek run'lı durum; bu seed 2 run.
- 50k üstü ve büyük belgeler.
- Sözlüğün iç dökümü (kelime metni / posting / blok CRC).
