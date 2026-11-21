# Sıkıştırılmış posting (SEG06) — 1. aşama: kodlayıcı

21 Kasım. Opt-in özellik `experimental-compressed-postings`. Bu aşamada yalnız
kodlayıcı/çözücü var; hiçbir indeks yazıcısı veya okuyucusu kullanmıyor.
Varsayılan derleme, SEG05 biçimi ve kalıcı veri değişmedi.

## Neden

40 run'lık sabit slotta (`data/benchmark-work/fdb`, salt okuma) posting'ler
indeksin %81'i.

| | Bayt |
| --- | ---: |
| İndeks (`.idx`) toplamı | 234,80 MB |
| Ham posting (47,51 milyon `u32` id) | 190,04 MB |
| Delta + varint | 50,49 MB |
| **SEG06 (128'lik bloklar, blok tablosuyla)** | **52,86 MB** (−%72) |

Bu oranla indeks ~235 MB'tan ~98 MB'a iner. Ingest sonrası 3 run'lık
yerleşimde tahmini toplam disk 308 → ~230 MB. Bu bir tahmin; o yerleşimde
ölçülmedi.

Posting'lerin uzunluk dağılımı (terim sayısı / ham bayt):

| Uzunluk | Terim | Ham bayt |
| --- | ---: | ---: |
| 1 | 595.746 | 2,38 MB |
| 2–8 | 321.897 | 4,55 MB |
| 9–128 | 184.517 | 25,63 MB |
| 129–1.024 | 46.384 | 66,41 MB |
| 1.025–16.384 | 10.092 | 91,07 MB |

[Prob çıktısı ve test](../src/segment/reuse.rs)
(`posting_compression_size_probe`, ignored)

## Biçim

- **Kısa liste (≤128 id):** ilk id varint, sonra her id için pozitif boşluk
  varint olarak.
- **Uzun liste (>128 id):** önce blok tablosu, sonra bloklar.
  - Blok sayısı `count.div_ceil(128)`.
  - Tablo girdisi 8 bayt: bloğun ilk id'si (u32 LE) ve tablodan sonraki bayt
    ofseti (u32 LE).
  - Blok, ilk id'den sonraki id'lerin boşluklarını taşır.
- **Konum ve üyelik erişimi:** "n. id" ve "id var mı" sorguları tablodan tek
  bir blok bulur ve yalnız o bloğu hedefe kadar çözer.
- **Doğrulama:** her çözme şunları kontrol eder:
  - varint uzunluğu ve aralığı;
  - kesin artan id'ler (sıfır boşluk yok);
  - id'lerin run'ın slot sayısının altında olması;
  - tablo sırası ve sınırları;
  - blok sınırlarında sıra;
  - tam bayt uzunluğu.

  Bozuk bayt `Error::Corrupt` döner, panik olmaz.

[Kodlayıcı](../src/segment/packed_postings.rs)

## Hız (aynı slot, release, sıcak cache)

| İşlem | Süre |
| --- | ---: |
| Ham `u32` okuma (Vec'e) | 2,1 ns/id |
| SEG06 tam çözme | 3,5 ns/id |
| Konumla tek id (`get`, >1.024 id'li listelerde 239.615 okuma) | 72 ns |

- **İlk sürüm:** her blokta Vec ayırıyordu; tam çözme 6,0 ns/id, `get`
  351 ns'ti.
- **İyileştirme:**
  - tampon ayırmayan tarama;
  - `get` ve `contains` hedefe ulaşınca duruyor;
  - tek baytlık varint için hızlı yol.
- **Okuma yolları için çıkarım:** konumla ikili arama yerine id ile arama
  (blok tablosu) kullanılmalı. Konumla aramada her adım bir blok açar;
  bu, 2. aşamanın tasarım kısıtı.

## Testler

- **Gidiş-dönüş:** 1, 2, 127, 128, 129, 255–257, 1.023–1.025 ve 5.000 id; beş
  farklı boşluk dağılımı; yoğun liste; en yüksek id'ler ve en büyük boşluklar.
  `decode`, `get` ve `contains` (var olan ve olmayan id'ler) her listede
  doğrulanıyor.
- **Bozuk girdi:**
  - her kesme noktası;
  - fazla bayt;
  - her bayt için üç bit değişikliği;
  - yanlış sayı ve slot sınırı;
  - altı baytlık ve aralık dışı varint;
  - sıfır boşluk.

  Hiçbiri paniğe yol açmıyor. Çözülebilen her sonuç kesin artan, sınır
  içinde ve doğru uzunlukta.
- **Kodlayıcı reddi:** boş veya sıralı olmayan liste.
- **Boyut modeli:** prob tahminiyle aynı.

`cargo fmt --check`; Clippy `-D warnings` varsayılan, özellik açık ve
özellik + sıralama profillerinde geçti.

## Sonraki aşamalar

1. **Kurucu ve okuma yolları.**
   - Dizin posting başına bayt uzunluğunu da taşıyacak.
   - Okuma yolları: tek id, tam liste, 1.024'lük sayfa, pencere, ilk sayfa
     cursor'ı, id ile arama.
   - SEG06 yalnız bayrak açıkken yazılacak; SEG05 okunmaya devam edecek.
2. **Merge ve repack.** Karışık sürüm testleri. SEG05 girdiler SEG06 çıktıya
   dönüşecek.
3. **Mühür sürümü ve ölçüm.**
   - Mühür: SWSEAL sürüm 2.
   - Ölçüm: 50k ingest ABBA, 41 sorgu p95, disk ve RAM.
   - Ölçüm iyiyse varsayılana alma kararı.
