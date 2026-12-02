# Aramadaki oran gerilemesi: kaynağı LZ4 gövdeleri — 50k, 2 Aralık

Soru: [THREE-ENGINE-50K-20261201.md](THREE-ENGINE-50K-20261201.md)'de
Tantivy'ye arama oranı önekte 0,69 → 0,76, kelimede 0,69 → 0,86 olmuştu.
Bu ölçüm nedenini ayırıyor.

## Sonuç

- **Fark tek bir commit'ten geliyor:** belge gövdelerinin LZ4 ile
  sıkıştırılması (`151eef3`, 29 Kasım).
- LZ4'ten önceki ikili (`170484c`) 28 Kasım ikilisiyle (`ab59d4a`) aynı. LZ4'ten
  sonraki commit'lerin (`151eef3` → `c0863c9`) arama farkı gürültü içinde.
- Bu maliyet 29 Kasım'da ölçülmüş ve kabul edilmişti
  ([COMPRESSED-PAYLOAD-50K-20261129.md](COMPRESSED-PAYLOAD-50K-20261129.md):
  önek/kelime ilk sayfa +%17/+%21, unsafe çözücü %1–3).
- 1 Aralık raporu bunu açıklanmamış gerileme diye yazmıştı; yanlıştı.
  Oranın 0,86'ya çıkması ise kelime turunun ilk bloğundaki gürültüden.
- Hâlâ Tantivy'den hızlıyız: ilk sayfada oran ~0,74.

## Düzenek

- Betik: [`search-regression-20261202/ab-matrix.ps1`](benchmarks/search-regression-20261202/ab-matrix.ps1).
  Özet: `summarize.mjs`.
- Corpus: denetlenmiş cap200k Türkçe corpus'un ilk 50.000 belgesi, özgün
  gövdeler.
- Her blokta:
  - kendi seed'i (yükleme + bakım; türetilmiş dosyalar ikililer arasında farklı);
  - doğrulama;
  - dosyaların bir kez okunması (sıcak cache);
  - 41 sorguluk matris, 12 örnek.
- Her FDB matrisinden hemen sonra aynı Tantivy indeksinde Tantivy matrisi
  koşuldu. Oran o blokta ölçülen Tantivy'ye göre.
- Bloklar her turda ikililer sırasıyla, sonra ters sırayla.
- Her sayfa bağımsız modelle (oracle) karşılaştırıldı; fark çıkmadı.
- İkililer: `tools/native_tantivy` bench aracı, her commit'in kendi kaynağından.

## Ölçüm 1: dört ikili

İlk 50 sonuç, 41 sorgunun medyanlar toplamı (ms). Parantezde Tantivy'ye
oranın blok medyanı.

| İkili | Önek (6 blok) | Kelime (4 blok) |
| --- | ---: | ---: |
| 28 Kasım, `ab59d4a` | 26,9 (0,67) | 22,1 (0,65) |
| LZ4'ten önce, `170484c` | 27,0 (0,69) | 21,7 (0,64) |
| LZ4, `151eef3` | 29,7 (0,75) | 24,7 (0,73) |
| şimdiki, `c0863c9` | 30,6 (0,75) | 25,3 (0,74) |

- Şimdiki ikilinin önekteki ilk bloğu (37,9 ms) ve kelimedeki ilk bloğu
  (32,3 ms) betiğin ilk FDB bloğu. Tantivy de o bloklarda yavaş. Onlar
  olmadan şimdiki ikili önekte 29,1–31,3 ms, kelimede 24,7–26,0 ms; yani
  LZ4 ikilisiyle aynı.
- LZ4'ün farkı kendini en çok sonucu çok olan sorgularda gösteriyor. Sorgu
  başına 0,12–0,35 ms ekleniyor (`geldiği buldu`, `ormanların`, `olduğu`,
  `büyük`); 41 sorgudan 25'inde fark +0,05 ms'yi geçiyor.
- İlk sayfadaki 50 belgenin gövdesi açılıyor. Çok kelimeli sorgularda
  doğrulama için daha fazla aday belge açılıyor.
- Loglar: `prefix-r3/` ve `word/`. İlk deneme turu `prefix/` (1 tur) aynı
  sırayı gösteriyor.

## Ölçüm 2: şimdiki kod, iki değişken

Aynı düzenek, `c0863c9` üzerinde iki değişken (`var-prefix/`, `var-word/`):

- **unsafe:** `lz4_flex` `safe-decode` olmadan. Çözücü sınır kontrollü
  kalıyor, yalnız `unsafe` kod kullanıyor. Bench aracında da kapatıldı.
- **raw:** sıkıştırma yok (tavan ölçümü).

| Değişken | Önek | Kelime | Disk |
| --- | ---: | ---: | ---: |
| şimdiki | 29,6 (0,74) | 28,2 (0,78) * | 169,6 MB |
| unsafe çözücü | 29,4 (0,73) | 26,1 (0,74) | 169,6 MB |
| sıkıştırmasız | **26,0 (0,64)** | **22,4 (0,64)** | 229,6 MB |

\* Kelimede şimdikinin ilk bloğu 38,5 ms (betiğin ilk bloğu). Diğer üç blok
26,5–29,5 ms.

- Sıkıştırmasız değişken farkın tamamını geri alıyor. Maliyet gövde
  açmanın kendisi.
- unsafe çözücü önekte 0,2 ms kazandırıyor; gürültü içinde.

## Ölçüm 3: kaç belge açılıyor

Sayaçlı bir değişken (`count-prefix/`, `count-word/`; yalnız ölçüm için,
motora girmedi). Her LZ4 açma çağrısını ve sıkıştırılmış baytı sayar.

| | İlk sayfa sonuçları (41 sorgu) | LZ4 açma | Sıkıştırılmış |
| --- | ---: | ---: | ---: |
| Önek | 1.479 | 1.531 | 9,47 MB |
| Kelime | 1.406 | 1.406 | 8,82 MB |

- Boşa açılan belge yok denecek kadar az. Kelimede her açma bir sonuç.
  Önekte tek fark `ve`: 50 sonuç için 102 açma (doğrulama ve sayfa için iki
  kez).
- Yani maliyet gereksiz iş değil: ilk sayfa 50 belgenin tam gövdesini
  döndürüyor, onu açmak gerekiyor. Sorgu başına ortalama ~230 KB
  sıkıştırılmış gövde açılıyor.

## Ölçüm 4: az sonuçlu kelime sorgularında Tantivy neden önde

Bugünkü kelime verisinde (`word/`, şimdiki ikili) Tantivy 41 sorgunun
13'ünde önde. Hepsi az sonuçlu (0–22), fark 0,01–0,11 ms. 50 sonuçlu
sorgularda biz her seferinde 0,1–0,9 ms öndeyiz.

Aşama ölçerli bir değişkenle (`stage-word/`, `stage2-word/`; yalnız ölçüm
için, motora girmedi) `search_first_mode` aşamalara bölündü. Her konumlu
dosya okuması (`segment::read_at`, Windows `ReadFile`) sayılıp ölçüldü.
Script: `stages.mjs`.

| Sorgu | Sonuç | Toplam | Tantivy | Okuma | Okumada | Sözlük planı |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| qzxkvwnever | 0 | 64 µs | 23 µs | 8 | 44 µs | 53 µs |
| yanıklarda | 1 | 86 µs | 39 µs | 14 | 58 µs | 56 µs |
| İnternetten hazinem | 1 | 193 µs | 55 µs | 34 | 143 µs | 130 µs |
| kısım dişli | 2 | 191 µs | 90 µs | 37 | 127 µs | 112 µs |
| olduğu | 50 | 964 µs | 1.065 µs | 74 | 226 µs | 77 µs |

- **Sabit maliyet sözlük aramasında:** terim başına, run başına ~4 okuma
  (ikili arama penceresi, kelime metni, aralık sınırları). İki run ve iki
  terimle 30+ okuma.
- **Bir okuma ~3,6–5,5 µs.** Veri cache'te; maliyet sistem çağrısının
  kendisi. Tantivy dosyaları mmap ile okuyor, sistem çağrısı yapmıyor.
- **41 sorguluk kelime matrisinde** (ilk sayfa) 2.685 okuma, toplam 9,8 ms.
  Ölçerli ikilide arama süresinin %33'ü. Tam sayım + 50 sonuçta 2.358 okuma,
  9,2 ms.
- 50 sonuçlu sorgularda okumaların çoğu belge gövdesi ve anahtar: belge
  başına ayrı okuma.
- Diğer aşamalar küçük: maskeler ~1 µs, kapsam terimi ~1 µs, doğrulayıcı
  kurulumu 1–3 µs.
- Sonuç: sıcak okuyucular eşlenmiş görünüme geçti
  ([MMAP-READS-50K-20261202.md](MMAP-READS-50K-20261202.md)); kelime ilk
  sayfa 26,4 → 16,4 ms, Tantivy'nin önde olduğu sorgu 13 → 0.

## Yan bulgu: Tantivy bizim düzenekte güvenli çözücüyle koşuyordu

- Tantivy `lz4_flex`'i `safe-decode` olmadan kullanıyor. Motorumuz (ve bench
  aracı) bu özelliği açıyor.
- Cargo özellikleri birleştirdiği için aynı ikilideki Tantivy de güvenli
  çözücüyle derleniyor. Bu, 29 Kasım'dan beri böyle (`1b263c5`); 29 Kasım
  raporunda not edilmişti, Tantivy'ye etkisi ölçülmemişti.
- Aynı Tantivy indeksinde iki ikiliyle matris (`tantivy-decoder/`, 8'er
  koşu): güvenli 40,35 ms, kendi ayarı 39,15 ms (−%3).
- Etki: 1 Aralık üç motor ölçümünde Tantivy'nin arama süreleri ~%3 fazla. Orada
  öndeydik; bu, oranı ~0,02 değiştirir, sıralamayı değiştirmez.

## Seçenekler

**Karar (2 Aralık, kullanıcı):** 1 — olduğu gibi kalsın.


1. **Olduğu gibi kalsın.** 29 Kasım kararı: disk −60 MB (229,6 → 169,6 MB),
   ilk sayfa +2,8–3,6 ms / 41 sorgu (sorgu başına ~0,08 ms).
2. **unsafe çözücü:** `safe-decode` kaldırılır. Kazanç küçük (0,2–2 ms /
   41 sorgu, gürültü içinde). Ama Tantivy de kendi ayarına döner ve
   karşılaştırma adil olur. Girdi açılmadan önce CRC'si kontrol ediliyor.
3. **Açılmış belge önbelleği** (küçük, bayt sınırlı LRU). Tekrar eden
   sorgularda farkı kapatır, ama RAM harcar. Tantivy'nin belge deposunun da
   kendi blok önbelleği var.
4. **Sıkıştırma eşiğini yükseltmek** (ör. küçük belgeleri ham tutmak). Kazanç
   küçük, çünkü maliyet büyük gövdelerde.

## Ölçülmeyenler

- soğuk cache;
- substring eşleşmesi (29 Kasım'da +%55 ölçülmüştü);
- 50k üstü;
- Linux;
- eşzamanlı yük.
