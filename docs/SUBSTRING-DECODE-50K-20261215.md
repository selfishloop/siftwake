# C ABI alt dize gerilemesi: kelime yolu profili ve düzeltme — 50k, 15 Aralık 2026

Durum: kod, testler ve ölçüm tamam; commit edilmedi.

Açık iş: SWWRD005 ile C ABI alt dize araması bakımdan sonra +%5–8 yavaştı
([WORD-BLOCKS-50K-20261214](WORD-BLOCKS-50K-20261214.md)). Bu iş o
gerilemeyi kapatıyor. Disk biçimi değişmedi; `words.idx` (SWWRD005) ve
`grams.idx` (SWGRM001) aynı.

## Ne bulundu

- **Gerileme bütün sorgulara yayılmıştı.** Sorgu başına 10–70 µs ek süre
  vardı; en çok iş yapan sorgular (`sanat`, `büyük`, `toplam`) ise
  hızlanmıştı.
- **Motor matrisinde görünmüyordu, C ABI'de görünüyordu.** C ABI araması
  yalnız ID döndürüyor (`Hits::Keys`). Motor matrisi belgeleri de okuyor ve
  süre belge okumada geçiyor. Kelime yolundaki fark orada gürültüde
  kayboluyor.
- **Profil.** Geçici sayaçlar kullanıldı ve geri alındı. Ölçüm C ABI
  biçimindeki aramalarla, süreç içinde yapıldı: 37 sorgu, ID sırası, 50
  sonuç, `Hits::Keys`, 300 tur. Tur başına:

| Adım | Süre |
| --- | ---: |
| Toplam | ~25 ms |
| Kelime planları (gram araması + gram listeleri) | 4,3 ms |
| ↳ gram araması (484 gram) | 0,56 ms |
| ↳ gram listesi çözme + kesişim (254 liste, 427.708 numara → 3.209 aday) | 3,6 ms |
| `term_slots` | 2,7 ms |
| ↳ blok yükleme (383 grup) | 0,18 ms |
| ↳ blok çözme | 0,36 ms |
| ↳ belge listesi okuma | 0,58 ms |

SWWRD004'te blok çözme adımı yoktu; kelime kaydı doğrudan okunuyordu. En
büyük kalem olan gram listesi çözümü ise iki sürümde de aynıydı.

## Ne değişti (`src/segment/words.rs`)

1. **Sıralı listelerin çözümü (`read_sorted`).** Gram listeleri ve belge
   listeleri bu fonksiyonla çözülüyor.
   - Tek baytlık boşluklar için hızlı yol eklendi.
   - Önceki değer `Option` ile tutulmuyor, hata kapanışları döngü dışında,
     bellek baştan ayrılıyor.
   - Denetimler aynı: sıfır boşluk, sınır aşımı, taşma (doygun toplama +
     sınır), kesik varint. Ayrıca değer sayısı kalan bayttan fazlaysa
     baştan reddediliyor.
2. **Alt dize adaylarında blok, son adaya kadar çözülüyor**
   (`decode_loaded_upto`).
   - Bloğun sonundaki denetimler (toplam liste uzunluğu, metin sonu) yalnız
     sonuna kadar çözülen bloklarda çalışıyor.
   - Kelime sırası denetimi, çözülen bütün kelimelerde sürüyor.
   - Diğer yollar (önek/kelime aralıkları, pencere araması) bloğu yine
     tam çözüyor.

### Adım başına etkisi

Süreç içinde, eski/yeni ikili dönüşümlü, 5 çift, tur başına:

| Adım | Önce | Sonra |
| --- | ---: | ---: |
| Gram listesi çözme + kesişim | 3,73–4,09 ms | 3,27–3,37 ms |
| Belge listesi okuma | 0,60–0,70 ms | 0,51–0,55 ms |
| Blok çözme (tam / son adaya kadar) | 0,58–0,72 ms | 0,44–0,50 ms |

Yalnız kısmi çözme ile yapılan ilk DLL denemesinde (`upto1`, `upto2`) fark
gürültüden ayırt edilemedi (alt dize/ID 1,003).

## C ABI ölçümü (DLL, `tools/native_capi`)

- **Corpus:** trwiki-cap200k, 50.000 belge, özgün gövdeler.
- **Cache:** sıcak.
- **Doğruluk:** her matris çağrısı oracle ile doğrulandı, hepsi eşit.
- **Slot:** her oturumun başında ve sonunda boşaltıldı, kopya tutulmadı.
- **Script:** [run.ps1](benchmarks/substring-decode-20261215/run.ps1).
  Veritabanı bir kez `-A` DLL'i ile kuruluyor (`sw_tick` IDLE olana kadar),
  sonra matris her DLL ile ABBA sırasıyla, her biri ayrı süreçte koşuyor.
- **Hesap:** [pooled.mjs](benchmarks/substring-decode-20261215/pooled.mjs).
  Her DLL'in bütün örnekleri sorgu başına havuzlanıyor; medyan toplamı ve
  sorgu başına medyan oranının geometrik ortalaması veriliyor.
- **Ham çıktı:** [results.txt](benchmarks/substring-decode-20261215/results.txt).
- **DLL'ler (SHA-256 başı):**
  - SWWRD004: `0CF345C3` (dünkü `shared13/14` ile aynı)
  - 0.3.2: `951BC7DE` (HEAD `8fafdae`)
  - yeni: `6949D55A`
  - ölçüm aracı: `00685EB5`

### Yeni / SWWRD004 (asıl soru: gerileme kapandı mı?)

Biçimler farklı olduğu için her DLL kendi veritabanını kurdu. Oturum sırası:
eski, yeni, yeni, eski, eski, yeni. Her oturumda 4 matris koşusu var (×12
örnek); her DLL için sorgu başına 144 örnek.

| Grup | Medyan toplamı (yeni / eski) | Geometrik ortalama | Dün (SWWRD005 / SWWRD004) |
| --- | ---: | ---: | ---: |
| Alt dize / ID | 25,68 / 26,14 ms | **0,981** | 1,066–1,077 |
| Alt dize / mtime | 34,71 / 35,20 ms | 0,990 | — |
| Önek / ID | 8,04 / 8,30 ms | 0,956 | 0,970–1,035 |
| Önek / mtime | 13,63 / 14,36 ms | 0,924 | — |
| Kelime / ID | 3,37 / 4,03 ms | 0,846 | 0,939–0,965 |
| Kelime / mtime | 8,98 / 9,81 ms | 0,914 | 0,920–0,942 |

Çift çift alt dize/ID geometrik ortalaması 0,973, 1,014 ve 0,931.

### Yeni / 0.3.2 (aynı veritabanı)

| Oturum | Alt dize/ID | Alt dize/mtime | A/A gürültüsü (alt dize/ID) |
| --- | ---: | ---: | ---: |
| `final1` (0.3.2 kurdu) | 0,958 | 0,974 | 1,030 |
| `final2` (yeni kurdu) | 0,964 | 1,003 | 0,976 |

- İki oturumda da alt dize yönü aynı, ama makinenin A/A gürültüsü %2–3.
- Önek grupları iki oturumda ters yönlere ±%7 oynadı; bu kadarı gürültü.
- Makine dünden yavaş: aynı 0.3.2 kodunda alt dize/ID medyan toplamı dün
  20,3–20,9 ms, bugün 25–29 ms. Bu yüzden yalnız aynı oturum içindeki
  oranlar karşılaştırılıyor.

## Testler

- `cargo fmt --check` ve `cargo clippy --workspace --all-targets -D
  warnings` temiz.
- `cargo test --workspace`: 368 geçti, 0 hata, 27 yok sayıldı (önceki 367 + 1
  yeni test; C ABI testleri dahil).
- Yeni test `sorted_lists_decode_every_gap_width_and_refuse_damage`:
  - 1, 2 ve çok baytlı boşluklarla gidiş-dönüş, başta atlanacak bir bayt;
  - bozuk veri: ilk değer ve sonraki değerde sınır aşımı, `u64::MAX` taşması,
    sıfır boşluk, kalan bayttan fazla değer, kesik ve bitmeyen varint.
- Kısmi çözme mevcut testlerle de sınanıyor:
  - Gidiş-dönüş testi, gram listeli ve listesiz iki dosyada alt dize
    planlarını ve `term_slots` sonuçlarını sıralı listeyle karşılaştırıyor.
  - Bozuk blok testi, CRC'si yeniden hesaplanmış bozuk bloklarda panik
    olmadığını sınıyor.

## C ABI durumu

- Yüzey değişmedi, `sw_abi_version` 2'de kaldı.
- Değişiklik okuma yolunda. `sw_content_search` ile aynı kod çalışıyor;
  `sw_tick` ve bakım yolu değişmedi.
- C ABI testleri tam takımda koştu.
- DLL üzerinden ölçüm yukarıda.

## Kalan ve ölçülmeyenler

- **Gram listesi olmayan alt dize taraması (ilk bakımdan önce) hâlâ +%11.**
  37 sorgu toplamı SWWRD004'te 2,71–2,97 s, yenide 3,20–3,31 s. Bu yol
  (`scan_containing`) bu değişikliğe girmedi.
- **Kelime yolunda en büyük kalem hâlâ gram listesi çözümü** (tur başına
  ~3,3 ms). 427 bin numara çözülüp 3,2 bin aday kalıyor. Atlamalı listeler
  (biçim değişikliği, SWGRM002) ya da kesişim kuralının ayarı ayrı iş.
- Turun ~%70'i kelime yolu dışında (trigram yolu, sayfa kurma).
- Ölçülmeyenler: eşzamanlı yük, soğuk cache, Linux, 50k üstü. RAM ve disk bu
  değişiklikle değişmez; ayrıca ölçülmedi.
