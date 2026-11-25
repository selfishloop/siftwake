# `Prefix` ve `Word` terimleri sözlükten — testler ve 50k ölçümü

25 Kasım. Önceki iş: [MATCH-AND-HITS-50K-20261124.md](MATCH-AND-HITS-50K-20261124.md).
Kullanıcı kararı: varsayılan `Prefix` kalır, aradaki hız farkı kapatılır.

## Sonuç

- **Varsayılan (`Prefix` + `Full`) artık eski davranıştan (`Substring`) hızlı.**
  Normal 50k'da 41 ilk sayfa sorgusunun p95 toplamı:
  - `Substring` + `Full`: 165,1 ms;
  - `Prefix` + `Full`: 183,2 → **82,7 ms**.
- **Disk biçimi değişmedi.** `words.idx` (SWWRD002) aynı; yalnız okuma
  yolu değişti.
- **`Substring` değişmedi:** 162,7'ye karşı 165,1 ms, %1,5, sayfalar aynı.
- **Sayfalar her biçimde eskisiyle aynı.**

## Neden yavaştı, ne değişti

Önceden sözlük yalnız trigram listeleriyle aday kelime buluyordu. İki
durumda kullanılamıyordu; o zaman terim belge belge doğrulanıyordu:

1. **İki harfli terimler** ("if", "id", "zx"): trigram yok.
2. **Tek terimli ilk sayfada 64'ten fazla aday kelime** ("ölümü" →
   "bölümü" de aday).

`Prefix` ve `Word`'de bir eşleşme bir kelimenin başında durur. Sözlük
kelimeleri (token) boşluktan bölündüğü için kelime başı iki yerde olabilir:

- **Token'ın başında:** sözlük kelimeleri sıralı. Terimle başlayan
  kelimeler bitişik bir aralık; ikili aramayla bulunur ve tek okumada
  okunur.
- **Token'ın içinde, harf veya rakam olmayan bir karakterden sonra**
  ("(ve", "x-if", "“if”"): bu kelimelerde o karakter ve terimin ilk iki
  harfi bir trigram oluşturur.
  - Üç harf ve üstü terimlerde mevcut trigram planı aday veriyor.
  - İki harfli terimlerde, böyle başlayan trigram'ların bellekte küçük bir
    tablosu, ilk iki harfli sorguda bir kez kuruluyor.

İki yolun birleşimi kesin: aday kelimelerin metni kontrol ediliyor, belge
okunmuyor. İlk sayfa eşiği yalnız `Prefix` / `Word` için değişti:

- tek tek okunan aday en çok 512;
- aralığın kayıt baytı en çok 64 KiB.

Çok yaygın terimler ("ve") belge doğrulamasında kalıyor; orada ilk sayfa
zaten hemen doluyor.

## Normal 50k

8 kol (ABBA + BAAB), `895c08e` ile. 41 ilk sayfa sorgusunun p95 toplamı;
okuma tepe RAM'i Windows private commit, örneklenmiş:

| | Önce (`895c08e`) | **Sonra** | Okuma tepe RAM, önce → sonra |
| --- | ---: | ---: | ---: |
| `Substring` + `Full` | 162,7 ms | 165,1 ms | 9,34 → 9,71 MiB |
| **`Prefix` + `Full`** (varsayılan) | 183,2 ms | **82,7 ms** | 9,93 → 8,04 MiB |
| `Prefix` + `Keys` | 161,7 ms | 54,1 ms | 9,16 → 6,36 MiB |
| `Word` + `Full` | 570,7 ms | 78,6 ms | 10,51 → 8,20 MiB |

**Sorgu başına en büyük değişiklikler, `Prefix` + `Full`, medyan:**

| Sorgu | Önce | Sonra |
| --- | ---: | ---: |
| "zx" | 83,2 ms | 0,6 ms |
| "if" | 8,8 ms | 2,0 ms |
| "ölümü" | 6,8 ms | 2,6 ms |
| "protest" | 6,2 ms | 1,7 ms |
| "sanat" | 3,5 ms | 2,6 ms |
| "ve" | 1,1 ms | 1,8 ms |
| "büyük" | 2,0 ms | 2,7 ms |
| "isimli" | 1,6 ms | 2,1 ms |

- **Yavaşlayan sorgular:** "ve", "büyük" ve "isimli" 0,5–0,7 ms yavaşladı.
  Bunlarda belge doğrulaması da hızlıydı; sözlük planının maliyeti (ikili
  arama, aday listeleri) öne çıkıyor.
- **`Word` ilk kez ölçüldü.** Önceki sürümde "id" 186 ms, "if" 126 ms
  sürüyordu: bütün kelime olarak nadir, alt dize olarak çok yaygınlar. Şimdi
  4,5 ve 2,1 ms.

## En kötü durum

Aynı veritabanına 2, 8 ve 32 MiB'lık belgeler anahtar sırasında en öne
eklendi; 4 kol:

| | Önce | Sonra | Okuma tepe RAM, önce → sonra |
| --- | ---: | ---: | ---: |
| `Prefix` + `Full` | 1.598,2 ms | 1.089,3 ms | 116,2 → 83,1 MiB |
| **`Prefix` + `Keys`** | 440,1 ms | **70,6 ms** | 49,2 → 36,4 MiB |
| `Substring` + `Keys` | 381,9 ms | 384,3 ms | 48,0 → 48,8 MiB |

- **`Prefix` + `Keys` neredeyse normal 50k düzeyinde** (54 ms).
  - Önceki raporda kalan yaklaşık 270 ms fark büyük belgelerin doğrulama
    için okunmasından geliyordu.
  - `Prefix`'te bu terimler artık sözlükten cevaplanıyor.
- **`Full`'de kalan maliyet sonuç sayfası:** büyük belgeler sayfaya girince
  tam metinleri okunuyor.
- **`Substring`'de kalan maliyet:** sözlüğün kapsamadığı terimler hâlâ
  doğrulanıyor. Bu, akıtarak doğrulamanın konusu.

[Özet](benchmarks/prefix-boundary-20261125/summary.txt) ·
[Ham veriler](benchmarks/prefix-boundary-20261125/) ·
[Koşu](benchmarks/prefix-boundary-20261125/run.ps1)

## Testler

| Profil (`-p … --no-fail-fast`) | Geçti / kaldı / ignored |
| --- | --- |
| Varsayılan | **307 / 0 / 24** |
| `bounded-engine` + `sealed-open` | **269 / 0 / 19** |
| Aynısı + SEG06 + sözlük | **288 / 0 / 20** |
| `--no-default-features` | **125 / 0 / 5** |
| C ABI | **8 / 0 / 1** |

**Statik kontroller:** `cargo fmt --check`; Clippy `-D warnings` dört profilde
ve workspace'te.

**Yeni ve değişen testler:**

- **Sözlük planları, düz taramaya karşı**
  (`word_and_prefix_plans_match_a_scan_of_the_run`):
  - Kapsam:
    - her biçim × 19 terim;
    - iki harfli terimler;
    - "(ve", "x-ve", "“ve”", "(if", "[id]", "kar'tal", "rapor2024";
    - Türkçe katlama ve tek harfli terimler.
  - Her run'ın sözlüğü kuruluyor. Plan ve sözlükten gelen belge listesi,
    run'daki belgelerin düz taramasıyla karşılaştırılıyor.
  - İki harfli `Prefix` / `Word` terimlerinin sözlük yolunu kullandığı
    doğrulanıyor.
  - Noktalama yolunu geçici olarak kapatınca test kalıyor; yani bu yolu
    gerçekten sınıyor.
- **Uçtan uca model testi** ([tests/matching.rs](../tests/matching.rs)):
  "x-ve", "“if”", "tarif", "ifade" kelimeleri ve "if", "ka" sorguları
  eklendi.

Depolama yolu ve disk biçimi değişmediği için yeni kesilme veya süreç
sonlandırma testi yok; mevcutlar koşuyor.

## Bellek

- **Sorgu başına:** sözlük okuması önceki gibi bloklarla.
- **Kalıcı:**
  - İki harfli ilk sorguda run başına bir tablo kuruluyor. Bu corpus'ta run
    başına yaklaşık 12 bin kayıt × 12 bayt, yani yaklaşık 140 KiB.
  - İkili aramanın ilk 10 seviyesindeki kelimeler önbellekte tutuluyor. Run
    başına en çok 1.023 kelime, birkaç on KiB.
  - Ölçümde okuma tepe RAM'i her `Prefix` / `Word` kolunda düştü. Nedeni
    daha az belge okunması.
- **Ölçülmedi:** tablonun büyük sözlüklerdeki boyutu. Boyut kelime
  dağarcığıyla büyür, belge sayısıyla doğrusal değil.

## Yöntem ve sınırlar

- **Kod:** `895c08e` üzerine commit'lenmemiş değişiklikler. Eski kol aynı
  ölçüm aracının `895c08e` derlemesi.
- **Veritabanı:** değişiklik yalnız okumayı etkilediği için 50k bir kez
  `895c08e` ile yazıldı ve bütün kollar onu okudu. En kötü durum aynı
  veritabanına eklendi. Klasör sonunda silindi.
- **Corpus:** aynı 50k payload. Büyük belgeler bellekte birleştirildi;
  diske corpus yazılmadı.
- **Süreçler ve önbellek:** her okuma biçimi ayrı bir süreçte koştu; OS
  önbelleği sıcak.
- **RAM:** RAM sayaçları örneklenmiş private commit; toplam proses belleği
  değil. Bu düzenekteki tepe değerleri önceki raporun düzeneğinden farklı;
  yalnız bu rapor içinde karşılaştırılmalı.
- **Ölçülmedi:**
  - tam sayım ve alana göre sıralı yolun hızı (yalnız testlerde
    doğrulandı);
  - soğuk önbellek;
  - churn ve eşzamanlı yük.

## Açık kalan

- **Yaygın terimlerde `Word`:** kayıt baytı 64 KiB'ı aşan bir önek
  aralığı belge doğrulamasında kalıyor. Bu, "ve" gibi bütün kelime olarak
  da yaygın terimlerde hızlı. Ama önek olarak yaygın, bütün kelime olarak
  nadir bir terimde, örneğin bu corpus'ta "ol", hâlâ yavaş olabilir.
  Ölçülmedi.
- **Tek harfli `Prefix` / `Word` terimleri** sözlüğe girmiyor; belge
  doğrulamasıyla çalışıyor.
- **Sözlük planının sabit maliyeti** yaklaşık 0,5 ms; kısa sorgularda öne
  çıkıyor ("ve", "isimli").
