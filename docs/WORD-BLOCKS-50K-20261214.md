# Kelime sözlüğü blok düzeni (SWWRD005) — 50k, 14–15 Aralık 2026

Durum: kod, testler ve ölçüm tamam; `c7862bd` ile commit edildi, 0.3.2 ile yayımlandı.

## Ne değişti

`words.idx` türetilmiş önbellektir. SWWRD004 dosyaları yok sayılır ve bakımda
yeniden kurulur. Kelime numaraları ile `grams.idx` (SWGRM001) değişmedi.
Düzen için bkz. [ARCHITECTURE](ARCHITECTURE.md), "Kelime sözlüğü: SWWRD005
blok düzeni".

- **Kelime blokları:** 16 kelimelik bloklar. Her kelime önceki kelimeyle
  ortak önekini paylaşır (önek paylaşımı). Kelime başına 4 B ofset tablosu
  yerine blok başına 8 B'lık tablo var.
- **Belge listeleri ayrı bölümde.** Kelime metni taramaları (gram kurma,
  gram listesi olmayan alt dize araması) listelere hiç dokunmaz. Aday
  kelimelerde yalnız eşleşenlerin listeleri okunur.
- **Arama:**
  - İkili arama, blok ilk kelimeleri üzerinde yapılır.
  - Son pencere tek okumayla gelir; pencerede yine ilk kelimeler üzerinde
    aranır ve yalnız bir blok çözülür.
  - Kelime planı, bulduğu kelimenin liste aralığını taşır; blok bir daha
    çözülmez.
- **Gram listesi olmayan alt dize taraması:** kelimeler tek tamponda yeniden
  kurulur. Önceki kelimedeki eşleşme ortak önekte kalıyorsa aynen taşınır;
  kalmıyorsa yalnız yeni eklenen kısım (ve sınırı aşan son `n-1` bayt)
  aranır. Adaylar sonra tam çözülmüş blokta yeniden doğrulanır.
- **Yazma:**
  - commit/merge yazıcısı listeleri çıktıya akıtır; kelime bloklarını
    `.build-…` geçici dosyasına yazıp arkasına ekler. Blok tablosu bellekte
    kalır: 16 kelimede 8 B.
  - Bakım kurucusu bölümleri yine geçici dosyalarda toplar.
- **C ABI:** yüzey aynı, `sw_abi_version` değişmedi. `tick` aynı
  merge/bakım/türetilmiş önbellek yolunu kullanıyor; C ABI testleri tam takımda
  geçti ve DLL ile ölçüldü (aşağıda).

## Testler

`cargo fmt --check` ve `cargo clippy --workspace --all-targets -D warnings`
temiz. `cargo test --workspace`: 367 geçti, 0 hata, 27 yok sayıldı (öncekiler
+ 4 yeni test).

Yeni testler (`src/segment/words.rs`, `format_tests`):

- **Gidiş-dönüş:** iki yazıcıda (yalnız kelimeler / gram listeleriyle)
  `Records`, bütün önekler, tam kelime ve kelime/önek/alt dize slotları
  sıralı listeyle aynı.
- **Uzun önek aralıkları:**
  - 2.040–9.007 kelime, bir blokta her konumda biten aralıklar;
  - uzun kelimelerle 32 KiB pencereyi aşan aramalar;
  - 9.007 kelimede her kelimenin tam araması.
- **Bozuk veri:** CRC'leri yeniden hesaplanmış bozuk bloklar, tablo ve
  listeler. Hiçbiri panik ya da sonsuz döngü üretmiyor; çoğu `Corrupt` ile
  reddediliyor.
- **Eski sürüm:** SWWRD004 başlığı reddediliyor. `tests/word_dictionary.rs`
  eski/yeni sürüm etiketli dosyaların yok sayılıp yeniden kurulduğunu
  sınıyor (SWWRD004/006).

Mevcut testler de geçiyor:

- pencereli okumayı ikili aramayla karşılaştıran test;
- sınırlı kurucuyu bellek-içi kurucuyla bayt bayt karşılaştıran test;
- süreç sonlandırma (kurulum yarıda kesilince geçici dosya temizlenir).

Bilinçli bozma denemeleri:

| Bozma | Sonuç |
| --- | --- |
| Dörtnala adımında bloğu atlama | yakalandı |
| Pencere ikili aramasında yanlış kelime | yakalandı |
| Tek probda +1 kaydırma | yakalandı |
| Kısmi pencerede yanlış "bulundu" | yakalandı |
| Alt dize taramasında sınır kaybı | yakalandı |
| Liste uzunluğu 0 denetimini kaldırma | yakalanmadı |
| Taşınan eşleşme koşulunu gevşetme | yakalanmadı |

Yakalanmayan iki bozma gözlemlenebilir değil:

- Uzunluk 0 durumunu sonraki liste okuması zaten reddediyor.
- Fazladan aday yeniden doğrulanıyor; sonuç değişmiyor, yalnız iş artıyor.

## 50k ölçümü

### Koşullar

- **Corpus:** trwiki-cap200k, 50.000 belge, özgün gövdeler.
- **Script:** [run.ps1](benchmarks/word-blocks-20261214/run.ps1). Her adım
  ayrı süreçte çalıştı; slot her kolun başında ve sonunda boşaltıldı, kopya
  tutulmadı.
- **Karşılaştırma:** önceki ortak sözlüklü motor (SWWRD004), aynı oturumda
  sırayla dönüşümlü.
- **Cache:** sıcak.
- **Doğruluk:** oracle doğrulaması her koşuda eşit (motor + C ABI).
- **Matris:** 12 örnek; oran, sorgu başına medyan oranı.

### Son sürüm

Koşular: `final5`, `shared13`, `final6`, `shared14` (bütün düzeltmelerle).

| | Önce (SWWRD004) | Sonra (SWWRD005) |
| --- | ---: | ---: |
| `words.idx` | 31,1 MB | **23,8 MB** |
| Motor disk toplamı | 141,3 MB | **134,0 MB** |
| C ABI disk toplamı | 144,3 MB | **137,0 MB** |
| Motor yazma | 7,32–7,39 s | 7,48–7,56 s |
| Motor bakım + türetilmiş | 3,27–3,40 s | 3,35–3,37 s |
| Motor CPU | 16,5–16,7 s | 17,0–17,4 s |
| Motor tepe private commit (seed) | 21,0–22,3 MiB | 22,1–23,6 MiB |
| Matris sonrası private | 51,8–52,2 MiB | 52,0–52,1 MiB |
| C ABI bakım | 3,98–4,16 s | 4,25–4,32 s |
| C ABI CPU | 19,2–20,1 s | 20,6–20,7 s |
| C ABI bakımdan önce 37 alt dize | 2,04–2,08 s | 2,37–2,38 s |

Arama, sorgu başına medyan oranı (sonra/önce, geometrik ortalama):

| Kol / grup | Çift 1 | Çift 2 | Önce/önce gürültüsü |
| --- | ---: | ---: | ---: |
| Motor ilk sayfa | 0,996 | 1,036 | 0,978 |
| Motor tam sayım | 1,004 | 1,040 | 0,973 |
| C ABI alt dize (ID) | 1,066 | 1,077 | 1,011 |
| C ABI önek (ID) | 1,035 | 0,970 | 1,030 |
| C ABI kelime (ID) | 0,965 | 0,939 | 1,007 |
| C ABI kelime (mtime) | 0,942 | 0,920 | 1,017 |

### Ölçümle bulunan ve düzeltilen yavaşlıklar

Her biri yeni bir koşuyla görüldü ve düzeltildi.

1. **Pencerede 1.024 kelimenin hepsi çözülüyordu.** C ABI önek/kelime
   2,5–3,5× yavaşlamıştı. Artık pencere ilk kelimeler üzerinde aranıyor ve
   tek blok çözülüyor.
2. **Alt dize adaylarında aradaki bütün bloklar çözülüyordu.** Motor
   +%2–9'du. Artık yalnız aday blokları çözülüyor.
3. **commit/merge kelime blokları bellekte tutuluyordu.** Seed tepesi
   +~2,5 MiB'ti. Artık geçici dosyaya yazılıyor.
4. **Kelime planı bloğu 2–3 kez çözüyordu.** C ABI kelime +%10'du. Artık
   plan çözülen bloğu ve liste aralığını taşıyor.
5. **Gram listesi olmayan alt dize taraması her kelimeyi tam çözüp sıra
   denetliyordu.** C ABI bakımdan önce 2,06 → 4,79 s'ye çıkmıştı. Artık
   tek tamponla taranıyor: 2,37 s.

Ara koşular ve oranları aynı klasörde:

| Koşu | Etiketler |
| --- | --- |
| İlk sürüm | `words1/2`, `shared3/4` |
| 1. düzeltme | `wb1/2`, `shared5/6` |
| 2. düzeltme (yalnız motor) | `ws1/2`, `shared7/8` |
| 3. düzeltme | `final1/2`, `shared9/10` |
| 4. düzeltme | `final3/4`, `shared11/12` |

Oran dosyaları: `ratios*.txt`.

## Kalan bedel ve açıklar

- **C ABI alt dize araması bakımdan sonra +%5–8.** 37 sorguda medyan toplamı
  20,3–20,5 → 20,5–20,9 ms. Dört çiftin dördünde de görüldü; önce/önce
  gürültüsü %1–3. 15 Aralık'ta kapandı: SWWRD004'e göre 0,981
  ([rapor](SUBSTRING-DECODE-50K-20261215.md)).
  - Muhtemel kaynak: aday kelimelerin bloklarını çözmek (16 kelime, sıra ve
    toplam denetimi). Bloğu adaya kadar çözmek bir seçenek; denenmedi.
- **Gram listesi olmayan alt dize araması +%15.** Bakımdan önce 2,06 →
  2,37 s. Geçici bir durum: ilk bakımdan sonra gram listeleri devreye
  giriyor.
- **CPU:** motor seed +0,5 s, C ABI seed +0,5–1 s. Duvar saati süresi
  gürültü içinde.
- **Disk:** kazanç tahminden az. Tahmin −8,5 MB'tı, gerçekleşen −7,3 MB.
  Belge listelerinin bit düzeyinde paketlenmesi (~−2 MB) yapılmadı.
- **Bilinen sorun (çok farklı kelimeli metinde bakım RAM'i +17 MiB):**
  merge'deki kelime başına 4 B ofset tablosu artık yok, kelime blokları
  geçici dosyada. O prob yeniden ölçülmedi.
- **Ölçülmeyenler:** eşzamanlı yük, soğuk cache, Linux, 50k üstü.
