# Gövde sözlüğü (FDBLOG05 / OFZ2), 50k — 13 Aralık

> **Güncel durum (14 Aralık, akşam):** veritabanında tek ortak sözlük, kendi
> sıkıştırıcı ve kopyasız kendi çözücü. 50k: disk 169,6 → **141,3 MB**,
> arama önceyle aynı (sorgu medyanı +%0,8), bakım **+0,3 s**, CPU aynı.
> Ayrıntı en sondaki "Ortak sözlük" bölümünde. Aşağıdaki ilk sayılar
> `lz4_flex` ile alındı.

Soru: [Disk probunun](DISK-PROBE-50K-20261213.md) en büyük kalemi, gövdeleri
run başına paylaşılan bir sözlükle sıkıştırmak, motorda ne kazandırır, neye
mal olur?

## Değişiklik

Biçim [ARCHITECTURE.md](ARCHITECTURE.md) "Run sözlüğü" bölümünde. Kısaca:

- Bakımın yazdığı run'lar (merge, revizyon yeniden yazımı) `.fdb`'nin
  başında en çok 64 KiB'lık bir sözlük taşır (`FDBLOG05`, CRC'li).
- Payload'lar `OFZ2`: sözlükle sıkıştırılmış LZ4 ve sözlüğün CRC'si. Her
  belge yine tek başına açılır.
- İlk merge sözlüğü 64 belgenin ilk 1 KiB'ından kurar. Sonraki merge'ler aynı
  sözlüğü miras alır ve o payload'ları bayt bayt kopyalar.
- 4 MiB'tan küçük çıktılar sözlüksüz kalır.
- Commit'ler ve WAL değişmedi (OFZ1). 256 KiB üstü gövdeler OFF1 kalır.
- C ABI: yüzey değişmedi (`sw_abi_version` aynı). `tick` bakımı sözlüklü
  run'ları yazıyor; testle doğrulandı.

## Testler

- Yeni birim testleri (`src/engine/dictionary_tests.rs`):
  - OFZ2 yalnız kendi sözlüğüyle açılır;
  - bakım sözlük yazar; get, arama, snapshot, Sealed/Strict açılış ve indeks
    yeniden kurulumu doğru;
  - merge sözlüğü korur, payload'ları bayt bayt kopyalar;
  - küçük çıktı sözlüksüz kalır;
  - sözlük bozulması ve sözlüğün geçerli CRC'li başka bir sözlükle
    değiştirilmesi `Corrupt` verir, hiçbir belge yanlış dönmez;
  - sözlüklü kaynağın her kesiği reddedilir;
  - sözlüklü merge'ün ortasında süreç öldürülür, açılışta her commit tam.
- C ABI: `tick_writes_runs_with_a_payload_dictionary` (4000 belge, `tick`
  ile boşa kadar, FDBLOG05 run, get/arama/`doc_stat`, yeniden açılış).
- Eski OFZ1 testleri yeni sözleşmeye uyarlandı: ilk merge artık yeniden
  kodluyor; çözülmüş OFF1 içerik girdiyle aynı.
- Mutasyonlar yakalandı:
  - payload'da sözlük CRC denetimini kaldırmak;
  - merge'ün kaynak kaydının uzunluk/CRC'sini kullanması;
  - run'a bağlanırken sözlüğü yüklememek;
  - sözlüğü miras almamak.
- Yakalanmayan tek mutasyon: sözlük bloğunun kendi CRC'sini kaldırmak. Hasar
  yine yakalanıyor: her OFZ2 sözlüğün CRC'sini taşıyor (mühürlü açılışta
  bile ilk okumada `Corrupt`) ve tam kaynak CRC'si de kapsıyor. Blok CRC'si
  ek güvence.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`
  temiz. `cargo test --workspace --no-fail-fast`: 354 geçti, 0 düştü, 27
  yok sayıldı.

## Ölçüm

- Betik: [`body-dictionary-20261213/run.ps1`](benchmarks/body-dictionary-20261213/run.ps1),
  özet: `summary.mjs` → `summary.txt`, sorgu başına: `per-query.txt`.
- Corpus: cap200k Türkçe'nin ilk 50.000 belgesi, özgün gövdeler; sıcak cache.
- Her etikette:
  - motor kolu: seed = commit + `maintain_idle` + türetilmiş indeksler;
    oracle doğrulaması; 41 sorgu × 2 sayım modlu matris, 12 örnek;
  - C ABI kolu: DLL, seed `tick` ile `IDLE`'a kadar; doğrulama; matris.
- Sıra: önce, sonra, önce, sonra.
- İkililer:
  - önce: motor `48ec5f5` (bench `1E776387…`, DLL `F9AFFA84…`);
  - sonra: bu değişiklik (bench `0F811DC7…`, DLL `540CEB38…`);
  - C ABI aracı aynı (`00685EB5…`).
- Her iki kolda doğrulama ve matris oracle'a eşit.

### Disk (bakımdan sonra)

| | Önce | Sonra | Fark |
| --- | ---: | ---: | ---: |
| Motor toplam | 169,6 MB | **149,3 MB** | −20,3 (−%12) |
| Motor `.fdb` | 116,2 | 95,9 | −20,3 |
| C ABI toplam | 166,1 MB | **152,1 MB** | −14,0 (−%8) |
| C ABI `.fdb` | 109,1 | 95,1 | −14,0 |

Diğer dosyalar bayt bayt aynı. Tantivy 50k: kelime şeması 127,6 MB, alt dize
şeması 137,8 MB.

### Yazma ve bakım (iki koşu aralığı)

| | Önce | Sonra |
| --- | ---: | ---: |
| Motor yazma | 7,42–7,46 s | 8,29–8,71 s |
| Motor bakım + türetilmiş | 3,88–3,95 s | 5,97–6,11 s |
| Motor CPU | 20,0 s | 22,7–23,1 s |
| C ABI yazma | 6,74–7,05 s | 7,76–7,85 s |
| C ABI bakım (`tick`) | 4,84–4,95 s | 6,82–6,84 s |
| C ABI CPU | 23,0–23,1 s | 26,0–26,2 s |

- Commit'ler sözlük kullanmıyor. Yazma süresinin artışı, yazma sırasında
  arka planda çalışan merge'lerden geliyor: bunlar her belgeyi bir kez
  yeniden sıkıştırıyor.
- `lz4_flex` her belgede 64 KiB sözlüğü yeniden hash'liyor (~30 µs/belge).
- Sözlük miras alındıktan sonraki merge'ler bayt bayt kopyalıyor; bu ölçüm
  sözlüğün ilk kurulduğu durumu gösteriyor.

### Arama

- **C ABI matrisi (yalnız ID döndürüyor), medyan toplamı, ms:**

  | Mod | ID sırası, önce | ID sırası, sonra | mtime, önce | mtime, sonra |
  | --- | ---: | ---: | ---: | ---: |
  | Alt dize | 25,2–25,6 | 26,8–27,3 | 34,1–35,2 | 36,1–36,7 |
  | Önek | 8,0–8,3 | 8,3–8,4 | 13,4–14,0 | 14,0–14,1 |
  | Kelime | 3,8–4,0 | 3,9–4,0 | 9,9–10,1 | 9,6–9,8 |

  Önek ve kelime aynı. Alt dize +%5: bakımdan sonra da doğrulama için gövde
  açılıyor.
- **Motor matrisi (tam belge döndürüyor), medyan toplamı:**
  - ilk sayfa 171,7–173,3 → 212,4–212,7 ms (+%23);
  - tam sayım 1253–1265 → 1481–1483 ms (+%18).
  - Sorgu başına ilk sayfa oranının medyanı 1,10.
  - Farkın çoğu, aday çok olan iki harfli ve sık alt dize sorgularından
    (`zx` 126 → 161 ms; tam sayımda `id`, `ve`, `if`, `zx`): bunlar her
    adayın gövdesini açıp doğruluyor.
  - Sözlüklü LZ4 açması düz açmadan ~%45 pahalı (prob da bunu göstermişti:
    50 belge 0,112 → 0,163 ms).

### RAM (private commit, toplam proses belleği değil)

- Seed tepesi: motor 22,4 → 22,9–23,6 MiB; C ABI 29,5–30,2 → 32,4–32,6 MiB.
- Matristen sonra motor 51,4–51,9 → 51,6–52,0 MiB.
- Run başına sözlük bellekte 64 KiB (50k'da 2 run).

## Değerlendirme (ilk ölçüm, `lz4_flex` çözücüsü)

- **Kazanç:** disk −20 MB (motor), −14 MB (C ABI). Disk farkı Tantivy'ye
  göre +42 → +22 MB.
- **Bedel:**
  - gövde açan aramalar yavaşladı (motor matrisi +%18–23, ilk sayfa
    medyanı +%10, C ABI alt dize +%5);
  - sözlüğün kurulduğu bakım CPU'su +~3 s.
- Kendi çözücüyle bu bedel küçüldü; güncel değerlendirme en sonda.

## Ölçülmeyenler

- Miras alınmış sözlükle sonraki merge'lerin süresi (bayt kopyası olmalı).
- Sözlük boyutunun hıza etkisi (16/32 KiB).
- Soğuk cache, büyük belgeler, 50k üstü, eşzamanlı yük, Linux.

## Ek: yavaşlık sözlükten değil, `lz4_flex`'in sözlük yolundan

`native_tantivy decode-probe` (log: `benchmarks/disk-probe-20261213/decode.jsonl`).
Aynı 50k belge, 64×1 KiB sözlük, en iyi 5 koşu, belge başına µs:

| Açma yolu | 200 sayfa × 50 | Tüm 50k |
| --- | ---: | ---: |
| `lz4_flex`, sözlüksüz (bugünkü OFZ1) | 1,83 | 1,70 |
| `lz4_flex`, sözlüklü (bugünkü OFZ2) | 2,91 | 2,77 |
| Kendi çözücü, sözlük çıktının önünde | **1,91** | **1,81** |
| Kendi çözücü, sözlüksüz | 2,07 | 1,94 |

- `lz4_flex` sözlükten gelen her eşleşmede yavaş bir yola sapıyor. Sözlüğü
  çıktı tamponunun önüne koyunca sözlük eşleşmeleri sıradan geri referans
  oluyor; çözücü tek döngüde kalıyor.
- Probe önce her belgenin üç yoldan da birebir aynı açıldığını doğruluyor.
- Kendi çözücü güvenli Rust (sınır denetimli). Biçim değişmez: aynı OFZ2
  baytları.
- Beklenti: sözlüklü okuma sözlüksüzden ~%7 yavaş (`lz4_flex` ile %63).

## Kendi çözücüyle ikinci ölçüm

- **Kod:** `src/payload/prefix_lz4.rs`. OFZ2 artık bu çözücüyle açılıyor;
  OFZ1 yine `lz4_flex`. Biçim değişmedi.
  - Sözlük iş parçacığı başına bir tamponun başında tutuluyor; yalnız sözlük
    değişince yeniden kopyalanıyor. Belge hemen arkasına açılıp sonuca
    kopyalanıyor.
  - 1 MiB'ı aşan tampon geri küçültülüyor.
  - Güvenli Rust; her hatalı blok `None` → `Corrupt`, panik yok.
- **Testler** (4 yeni):
  - 3000 rastgele belge, 0–64 KiB sözlük: `lz4_flex` ile sıkıştırılanı
    birebir açıyor (tek başına ve iş parçacığı tamponuyla);
  - 20.000 kesilmiş/bozulmuş/rastgele blok: panik yok, dönen uzunluk doğru;
  - tampondan önceye referans ve kısa tampon reddediliyor;
  - sözlük değişince tampon yenileniyor.
  - Mutasyonlar yakalandı: hızlı yolda örtüşen 18 baytlık kopyaya izin
    vermek, `off > o` denetimini kaldırmak.
  - `cargo test --workspace --no-fail-fast`: 358 geçti, 0 düştü, 27 yok
    sayıldı. fmt ve clippy temiz.
- **50k ölçümü:**
  - Aynı betik, sıra: önce, sonra, önce, sonra (`before3`, `prefix1`,
    `before4`, `prefix2`).
  - Sonra = bench `0C97EA32…`, DLL `6B29F769…`.
  - Özet `summary-prefix.txt`, sorgu başına `per-query-prefix.txt`.
  - Doğrulama ve matris iki kolda da oracle'a eşit.

| | Önce | `lz4_flex` sözlüklü | Kendi çözücü |
| --- | ---: | ---: | ---: |
| Motor disk | 169,6 MB | 149,3 | **149,3** |
| Motor matrisi ilk sayfa, ms | 171–175 | 212–213 (+%23) | **188–196 (+%8–13)** |
| Motor matrisi tam sayım, ms | 1253–1265 | 1481–1483 (+%18) | **1315–1366 (+%4–8)** |
| Sorgu başına oran medyanı (sayfa / sayım) | — | 1,10 / 1,11 | **1,07 / 1,06** |
| C ABI alt dize, ID sırası, ms | 25,2–31,9 | 26,8–27,3 | 25,7–28,3 |
| C ABI önek / kelime | — | aynı | aynı |

- C ABI alt dize farkı gürültünün içinde: bu turda "önce" 26,9–31,9 ms.
- Kalan motor farkı yine çok adaylı sorgularda: `zx` sayfası 125 → 143 ms,
  `if`/`id` sayımı +%5–6. Sözlüklü açma hâlâ biraz pahalı, üstüne bir
  kopya var.
- Yazma ve bakım değişmedi: sıkıştırma yine `lz4_flex`. Motor bakımı
  3,9 → 6,1–6,4 s, CPU 19,4 → 23,0 s. C ABI bakımı 5,0–5,3 → 7,3–7,4 s.
- RAM (private commit):
  - seed tepesi motor 20,9–22,6 → 23,5–25,7 MiB;
  - matristen sonra 51,5–52,1 → 53,0–53,6 MiB. Bunun ~1,5 MiB'ı
    belirsiz: iş parçacığı tamponu 64 KiB + belge.

## Kopyasız okuma ve aynı koşullarda karşılaştırma

- **Kod:** `payload::Inflater`. Eşleşme doğrulayan iki sıcak yol
  (`segment.rs`) belgeyi sözlüğün hemen arkasına açıp oradan ödünç
  veriyor; sonuç tamponuna kopya yok.
  - OFZ1 de aynı tampona, sözlüğün arkasına açılıyor; sözlük korunuyor.
  - Tam belge döndüren yol (`decode_with`) yine bir kopya yapıyor; zaten
    alanları ayrı ayrı kopyalıyor.
- **Test:** `the_reused_inflater_lends_every_form_and_follows_the_dictionary`.
  - İki sözlüğün OFZ2'si, OFZ1 ve OFF1 aynı tamponla karışık sırayla açılıyor.
  - Yanlış/eksik sözlük ve kesilmiş blok `Corrupt` dönüyor.
  - `cargo test --workspace --no-fail-fast`: 359 geçti, 0 düştü, 27 yok
    sayıldı. fmt ve clippy temiz.
- **Ölçüm notu:** bu turda makine belirgin şekilde hızlı koştu (önce ilk
  sayfa 171 → 119 ms). Bu yüzden dört varyant aynı koşullarda arka arkaya
  yeniden koşuldu ve karşılaştırma yalnız bu turdan yapıldı:
  - `before5`, `nocopy1`, `before6`, `nocopy2`, `prefix3`, `after3`,
    `nocopy3`, `before7`;
  - kopyasız: bench `1084ECE9…`, DLL `B492A4B6…`;
  - özet `summary-nocopy.txt`, `summary-same-regime.txt`, sorgu başına
    `per-query-nocopy.txt`.
  - Doğrulama ve matris tüm koşularda oracle'a eşit.

| Motor matrisi | Önce (3 koşu) | `lz4_flex` sözlüklü | Kendi çözücü + kopya | **Kopyasız** (3 koşu) |
| --- | ---: | ---: | ---: | ---: |
| İlk sayfa toplamı, ms | 118,8–119,3 | 144,1 (+%21) | 123,5 (+%4) | **120,9–122,3 (+%2–3)** |
| Tam sayım toplamı, ms | 953,8–955,2 | 1127,8 (+%18) | 979,6 (+%3) | **963,7–966,8 (+%1)** |
| Sorgu oranı medyanı (sayfa / sayım) | — | 1,105 / 1,097 | 1,037 / 1,033 | **1,019 / 1,024** |
| En kötü sorgu (>1 ms) | — | 1,315 (`ve` sayımı) | 1,049 | **1,050** (`arasında` sayımı, 1,17 → 1,23 ms) |

- Önceki turda kendi çözücü için ölçülen +%8–13 gürültülü koşullardandı;
  aynı koşullarda +%3–4.
- Büyük sorgular artık neredeyse aynı: `ve` sayımı 133,5 → 136,3 ms,
  `zx` farkı %2'nin altında.
- **C ABI matrisi:** alt dize ID sırası 19,7–20,0 → 20,4–20,5 ms
  (+%2–3); önek ve kelime aynı.
- **Disk:** motor 169,6 → 149,3 MB, C ABI 166,1 → 152,1 MB (değişmedi).
- **Yazma ve bakım** (değişmedi; sıkıştırma `lz4_flex`):
  - motor bakım + türetilmiş 2,6–2,8 → 4,3–4,4 s, CPU 13,5 → 15,6–16,0 s;
  - C ABI bakım 3,1 → 5,1 s;
  - yazma süresi +0,5–1 s (arka plan merge'leri).
- **RAM (private commit):**
  - seed tepesi motor 21,3–21,6 → 23,9–24,6 MiB;
  - matristen sonra 51,8–52,0 → 51,9–52,3 MiB.

## Değerlendirme (13 Aralık, kopyasız okuma)

- Disk −20 MB (motor). Tantivy'ye göre fark +42 → +22 MB.
- Okuma bedeli medyan +%2, en kötü +%5. Önerilen eşik (~%5) içinde.
- Kalan bedel bakımda: ilk sözlük kurulurken +~1,7 s ve +~2,3 s CPU
  (50k). Sonraki merge'ler payload'ları bayt bayt kopyalıyor; bu ölçülmedi.
- Bakım bedelini düşürebilecek (ölçülmedi): sözlüğün hash tablosunu her
  belgede yeniden kurmayan bir sıkıştırıcı.

## Kendi sıkıştırıcı (14 Aralık)

**Sorun:** `lz4_flex::compress_with_dict` her belgede 64 KiB sözlüğü
4096 girişli bir tabloya baştan hash'liyor (~21 bin hash). Hem yavaş, hem
tablo küçük olduğundan sözlüğün çoğu üstüne yazılıp kayboluyor.

**Değişiklik:** `src/payload/dict_lz4.rs`.
- Standart LZ4 blok biçimi; `lz4_flex` ve kendi çözücümüz açıyor. Disk
  biçimi aynı (OFZ2).
- Sözlüğün her konumu run başına bir kez 2^15 girişli tabloya giriyor; her
  belge tablonun kopyasıyla başlıyor. İş parçacığı başına son sözlük
  saklanıyor (~320 KB: iki tablo + sözlük).
- Anahtar 6 bayt: konumlar ilk 6 baytları üzerinden hash'leniyor, 6 bayttan
  kısa eşleşme yazılmıyor. Daha az ve daha uzun eşleşme hem daha küçük
  çıktı hem daha hızlı açma veriyor.
- Çıktı OFF1'den küçük değilse yazım yarıda kesiliyor, belge OFF1 kalıyor.
- Commit'ler (OFZ1) yine `lz4_flex`.

**Ayar probu** (`native_tantivy encode-probe`; 50k belge, 64×1 KiB sözlük,
en iyi koşu, belge başına; log `benchmarks/disk-probe-20261213/encode-configs-hashlen.jsonl`):

| Kodlayıcı | Saklanan | Sıkıştırma µs | Açma µs |
| --- | ---: | ---: | ---: |
| `lz4_flex` sözlüklü | 92,82 MB | 22,81 | 1,431 |
| tablo 2^14, en kısa 4 B | 88,97 | 13,64 | 1,716 |
| tablo 2^14, en kısa 6 B | 87,74 | 12,26 | 1,338 |
| **tablo 2^15, en kısa 6 B (seçilen)** | **84,92** | **15,51** | **1,333** |
| tablo 2^15, en kısa 5 B | 83,34 | 15,73 | 1,464 |

- İlk denemede (4 baytlık hash, 2^14) disk 145,2 MB'a indi ama arama
  +%10–15 yavaşladı (`enc1`, `enc2`): çok sayıda kısa eşleşme açmayı
  yavaşlatıyordu. Prob bunu gösterdi; seçilen ayar açmayı `lz4_flex`
  çıktısından da hızlı yapıyor.

**Testler:**
- `lz4_flex_decodes_the_input_back`: 400 sözlük × 8 belge; tablo 10–15 bit,
  en kısa 4–12 B karışık.
- `a_limit_stops_without_touching_the_output`.
- `decodes_what_the_prepared_dictionary_encoder_writes`: 300 × 6 belge,
  kendi çözücüyle.
- Mutasyonlar yakalandı: 65.535 bayt uzaklık sınırını kaldırmak, geriye
  uzatmayı önceki eşleşmenin içine taşırmak.
- `cargo test --workspace --no-fail-fast`: 362 geçti, 0 düştü, 27 yok
  sayıldı. fmt ve clippy temiz.

**50k ölçümü:** sıra `before10`, `nocopy6`, `encb1`, `before11`,
`nocopy7`, `encb2`.
- Yeni ikililer: bench `56C28BD8…`, DLL `AE7DB981…`.
- Özet `summary-encoder-final.txt`, sorgu başına `per-query-encoder.txt`.
- Doğrulama ve matris oracle'a eşit.

| Motor | Önce | Kopyasız (`lz4_flex` sıkıştırma) | **Kendi sıkıştırıcı** |
| --- | ---: | ---: | ---: |
| Disk toplam | 169,6 MB | 149,3 | **140,8 (−28,8)** |
| `.fdb` | 116,2 | 95,9 | **87,4** |
| Bakım + türetilmiş | 3,95–4,00 s | 6,32–6,62 | **5,58–5,62** |
| İlk sayfa toplamı | 180,8–182,9 ms | 188,1–190,9 | **177,2–179,1** |
| Tam sayım toplamı | 1316–1348 ms | 1346–1392 | **1318–1346** |
| Sorgu medyanı oranı (sayfa / sayım) | — | 1,044 / 1,035 | **1,005 / 1,009** |

- C ABI disk 166,1 → **143,8 MB**; bakım 4,8–5,2 → 6,7–6,8 s (kopyasız
  7,3–7,5).
- C ABI matrisi bu turda gürültülü: aynı "önce" koşusu alt dize 26,1 ile
  31,5 ms arasında. Sorgu medyanı oranları 0,86–1,00; yavaşlama
  görülmedi ama bu tur kesin bir hız karşılaştırması değil.
- Motorda en kötü oranlar ~1 ms'lik küçük sorgularda (+0,1–0,3 ms, örneğin
  `ikinci` sayımı 1,19 → 1,45 ms). "Önce"nin kendi iki koşusu da 1,15–1,35
  ms arasında oynuyor. Olası gerçek pay: her sorgu tamponuna 64 KiB
  sözlüğü bir kez kopyalıyor.
- RAM (private commit): seed tepesi motor 21,5–22,1 → 23,2–23,3 MiB;
  matristen sonra aynı (51,6–52,0 → 51,7–52,0 MiB).
- Yazma: motor 6,5–8,6 → 7,9–8,6 s; bu turda gürültülü.

## Son değerlendirme

- **Kazanç:** disk −28,8 MB (motor, %17), C ABI −22,3 MB. Tantivy'ye göre
  fark +42 → **+13 MB** (kelime şeması 127,6 MB).
- **Arama:** ölçülebilir yavaşlama yok (sorgu medyanı +%0,5–0,9).
- **Bakım:** ilk sözlüğü kuran bakım 50k'da +~1,6 s (önce +2,4 s). Kalan
  pay: girdilerin açılıp yeniden kodlanması, örnekleme ve ara merge'ler.
  Sözlüğü miras alan sonraki merge'ler bayt kopyası (ölçülmedi).
- **Açık:**
  - sorgu başına 64 KiB sözlük kopyası (küçük sorgularda +~0,1 ms
    olabilir);
  - bakımın kalan +1,6 s'si;
  - soğuk cache, eşzamanlı yük, Linux, 50k üstü ölçülmedi.

## Ortak sözlük: tekrar kodlamaların kaldırılması (14 Aralık, akşam)

**Sayım:** `diag::payload_recodes()` (yeni; süreç boyunca, ölçüm ve testler
için) merge'ün her küçük payload için ne yaptığını sayıyor. 50k seed
(`benchmarks/recode-count-20261214/`):

| | Bayt kopyası | Sözlükle ilk kodlama | Başka sözlükten yeniden kodlama | Bakım (tek koşu) |
| --- | ---: | ---: | ---: | ---: |
| Run başına sözlük | 27.999 | 50.012 | **69.989** | 5,25 s |
| Ortak sözlük | 97.990 | 50.010 | **0** | 4,16 s |

- Sebep: ara merge'ler her biri kendi sözlüğünü kuruyordu. Bu run'lar
  birleşince birinin belgeleri açılıp öbür sözlükle yeniden sıkıştırılıyordu
  (belge başına ~1,4 gereksiz tur).
- Değişiklik (`payload_dict::shared`): sözlük alan her çıktı (merge,
  revizyon yeniden yazımı, arka plan revizyonu), veritabanındaki sözlüklü en
  büyük run'ın sözlüğünü kullanıyor. Sözlük yalnız hiç yokken örnekleniyor.
- Bedel: sözlük ilk büyük merge'ün belgelerinden geliyor. 50k'da disk
  +0,5 MB. Uzun ömürlü ve içeriği değişen veritabanlarında sözlüğün
  eskimesi ölçülmedi.
- Test: `later_merges_use_the_database_dictionary`. Sözlük run'ını
  içermeyen merge'ler de aynı sözlüğü alıyor. Ortak sözlüğü yok sayan bozma
  yakalandı.
- `cargo test --workspace --no-fail-fast`: 363 geçti, 0 düştü, 27 yok
  sayıldı. fmt ve clippy temiz.
- C ABI: `tick` aynı merge yolunu kullanıyor; arayüz değişmedi. Sayaçlar
  C ABI'de yok.

**50k ölçümü:**
- Sıra: `before12`, `encb3`, `shared1`, `before13`, `encb4`,
  `shared2`.
- Ortak sözlük: bench `CC33AF14…`, DLL `0CF345C3…`.
- Özet `summary-shared.txt`, sorgu başına `per-query-shared.txt`.
- Doğrulama ve matris oracle'a eşit.

| Motor | Önce | Run başına sözlük | **Ortak sözlük** |
| --- | ---: | ---: | ---: |
| Disk | 169,6 MB | 140,8 | **141,3** |
| Bakım + türetilmiş | 3,82–3,92 s | 5,41–5,49 | **4,18–4,22** |
| CPU (seed toplamı) | 20,2–20,3 s | 21,7–21,8 | **19,6–20,0** |
| Yazma | 7,58–7,69 s | 7,85–7,91 | 7,54–7,61 |
| İlk sayfa toplamı | 177,6–178,6 ms | 180,5–180,9 | 176,8–180,9 |
| Sorgu medyanı oranı (sayfa / sayım) | — | — | 1,008 / 1,008 |

- **C ABI:** disk 166,1 → 144,3 MB; bakım 4,73–4,98 → 5,17–5,42 s (run
  başına sözlükte 6,26–6,32).
- C ABI sorgu medyanı +%1–3. Aynı "önce"nin iki koşusu arasında bile
  ±%2–9 oynama var; fark gürültü içinde.
- **RAM (private commit):** seed tepesi motor 22,5–22,6 → 23,4–23,6 MiB;
  matristen sonra 51,5–52,1 → 52,0–52,5 MiB.

## Son durum

- **Kazanç:**
  - disk −28,3 MB (motor, %17), C ABI −21,8 MB;
  - Tantivy farkı +42 → +14 MB.
- **Bedel:**
  - arama ölçülebilir değil (medyan +%0,8, gürültü düzeyinde);
  - bakım +0,3 s (50k), CPU aynı;
  - RAM +~1 MiB.
- **Açık:**
  - sözlüğün uzun ömürde eskimesi;
  - sorgu başına 64 KiB sözlük kopyası;
  - soğuk cache, eşzamanlı yük, Linux, 50k üstü.
