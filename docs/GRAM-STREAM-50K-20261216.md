# Gram listesi kesişimi akışlı — 50k, 16 Aralık 2026

Durum: tamamlandı, commit edilmedi. Disk biçimi, C ABI yüzeyi ve
`sw_abi_version` (2) değişmedi.

## Soru

15 Aralık raporu ([SUBSTRING-DECODE](SUBSTRING-DECODE-50K-20261215.md)) gram
listesi çözümünü kelime yolunun en büyük kalemi olarak bıraktı. Plan:
atlama tablolu yeni gram listesi biçimi (SWGRM002). Önce gram listelerinin
sorgu başına ne kadar çözüldüğü ölçüldü.

## Ölçüm koşulları

- Corpus: `trwiki-100k-cap200k`, ilk 50.000 belge, özgün gövdeler; katalog
  `trwiki-cap200k-20261029-v3-catalog.json`.
- Veritabanı: C ABI `seed` (bakım `sw_tick` ile IDLE'a kadar), iki run, her
  birinde ayrı `grams.idx`. Yalnız `data/benchmark-work/fdb/large-comparison`;
  kopya tutulmadı, koşulardan sonra boşaltıldı.
- Sorgular: C ABI matrisindeki 37 alt dize sorgusu (`Hits::Keys`, limit 50,
  scope `frunner`, koleksiyon `files`). Sıcak cache, tek iş parçacığı.
- Süreç içi profil geçici kodla yapıldı ve kaldırıldı (`src/diag.rs` ve
  `words.rs` temiz; örnek program silindi).

## Bulgular

Tur başına 88 plan çağrısı; en nadir listelerden 75.510, diğer listelerden
en çok 352.198 numara çözülüyor. Listeler küçük: çoğu 1–12 bin kelime,
numara başına ~1,15 bayt.

| Kalem, tur başına | Eski | Akışlı |
| --- | ---: | ---: |
| Gram arama (dizin) | 0,63 ms | 0,63 ms |
| Liste okuma | 0,10 ms | 0,10 ms |
| En nadir liste çözümü | 0,41 ms | 0,41 ms |
| Diğer listelerle kesişim | 2,79 ms | 1,99 ms |
| Plan toplamı (medyan, 3 koşu) | 3,83–3,89 ms | 3,05–3,07 ms |

Eski ve yeni yol aynı süreçte, turlar dönüşümlü ölçüldü (400 tur × 3).

**SWGRM002 neden yapılmadı:** atlama tablosu, adaylar seyrekken gereksiz
blokları atlar. Burada ilk kesişimde aday sayısı listenin 1/2–1/5'i (ör.
`arasinda`: 2.590 aday, 10.131'lik liste), sonrakilerde de liste/128 blok
sayısından fazla (`arasinda` 645 aday – 88 blok, `toplam` 412 aday – 39
blok). Neredeyse her blok yine çözülür; kazanç biçim değişikliğinin
bedelini (sürüm, uyumluluk ve bozulma testleri, yeniden kurulum) karşılamaz.

**Asıl maliyet kesişimin biçimiydi:** diğer liste önce bütünüyle bir diziye
açılıyor, sonra her aday için ikili arama yapılıyordu. Yalıtılmış çözme
numara başına 1,8 ns; gerçek akışta ~5,5 ns.

**64 kuralı değiştirilmedi:** "liste aday sayısının 64 katından uzunsa
kesiştirme" eşiği yalnız hız ayarı değil. Kesişim, ilk sayfa kararını da
belirliyor: tek terimde 64'ten fazla aday kalırsa sorgu trigram yoluna
düşüyor. Karar handle başına önbelleğe alındığı için süreç içi eşik taraması
anlamlı ölçülemedi; tarama durduruldu.

## Değişiklik

`src/segment/words.rs`:

- `retain_sorted`: diğer gram listesi çözülürken adaylarla aynı geçişte
  yürünür; ara dizi ve ikili arama yok. Son aday geçilince çözme durur.
- Bozuk veri denetimleri aynı: sayı (0 ya da bayttan fazla), sınır, sıfır
  boşluk, kesik varint, liste sonuna kadar çözüldüyse tam uzunluk. Erken
  durulursa listenin geri kalanı okunmaz; o kısım bu sorgunun sonucunu
  etkilemez ve blok CRC'si yine denetlenir.
- Liste tamponu kesişimler arasında yeniden kullanılır (`gram_bytes`).
- Test: `streamed_intersection_matches_a_set_intersection_and_refuses_damage`
  (küme kesişimiyle eşitlik, liste dışı ve liste sonrası adaylar, bozuk
  girdiler, erken durunca bozuk kuyruğun okunmaması).

## C ABI ölçümü

`tools/native_capi` matrisi DLL üzerinden; her çağrı oracle ile
karşılaştırıldı, hepsi eşit. Betik
`benchmarks/substring-decode-20261215/run.ps1`, 6 ABBA turu, 12 örnek.
master = `08a1572`. Oran akışlı/master; 1'in altı daha hızlı.

| Grup | ab1 (master kurdu) | ab2 (akışlı kurdu) |
| --- | ---: | ---: |
| Alt dize / ID, geomean | 0,946 | 0,935 |
| Alt dize / ID, medyan toplamı | 0,973 (20,12 / 20,68 ms) | 0,969 (20,30 / 20,94 ms) |
| Alt dize / mtime, geomean | 0,957 | 0,989 |
| Önek / ID, geomean | 1,002 | 0,996 |
| Kelime / ID, geomean | 1,009 | 1,024 |

ab2'nin oranları master/akışlı olarak ölçüldü ve ters çevrildi. Önek ve kelime
bu yolu kullanmıyor; oradaki ±%2–3 gürültü. Ham çıktı:
[results.txt](benchmarks/gram-stream-20261216/results.txt).

## Testler

- `cargo test --workspace --release --no-fail-fast`: 369 geçti, 0 hata, 27
  yok sayıldı (C ABI testleri dahil).
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`:
  temiz.

## C ABI durumu

Yüzey değişmedi, `sw_abi_version` 2. Değişiklik yalnız okuma yolunda;
`sw_content_search` alt dize araması aynı plana giriyor ve DLL ile ölçüldü.
`sw_tick`/bakım yolu ve istatistikler etkilenmedi.

## Açık kalanlar

- Plan hâlâ tur başına ~3 ms: kesişim 2,0, gram arama 0,63, en nadir liste
  0,41. Sonraki adaylar: blok başına sabit genişlikli (bitpack) gram
  listeleri ile daha hızlı çözme (biçim değişir; tavan tur başına ~1,5 ms,
  toplam ~20–25 ms içinde) ya da daha nadir listeler için daha uzun gramlar.
- Gram listesi olmayan alt dize taraması (ilk bakımdan önce) SWWRD005 ile
  +%11; bu değişiklik o yola dokunmadı.
- Ölçülmeyenler: eşzamanlı yük, soğuk cache, Linux, 50k üstü.
