# 50k yükleme: aşamalar ve 21 Kasım kıyası — 28 Kasım

Loglar: [ingest-stages-20261128](benchmarks/ingest-stages-20261128/).

## Sonuç

- **Regresyon yok.** 21 Kasım motoru (`2df025e`, kendi düzeneğiyle) ve bugünkü
  motor (SWWRD003) aynı oturumda sırayla 4'er kez seed'lendi:

  | | Toplam | Yazma | Bakım | Türetilmiş | Süreç CPU | Disk |
  | --- | ---: | ---: | ---: | ---: | ---: | ---: |
  | 21 Kasım `2df025e` | 29,1 s | 17,6 s | 5,0 s | 5,9 s | 44,6 s | 300,9 MB |
  | Bugün | **26,6 s** | 17,6 s | 5,2 s | **4,3 s** | **39,7 s** | **270,5 MB** |

  Medyanlar; tek tek koşular 25,4–29,8 s arasında.
- **Neden "önce daha kısaydı":** 21 Kasım'da aynı `2df025e` 20,2 s ölçülmüştü,
  bugün 25,4–29,8 s. Kod aynı; fark makinenin durumu. Tantivy de bugün sabah
  10,8, öğleden sonra 15,3 s. Ayrıca Tantivy düzeneği 21 Kasım'da trigram
  alanıyla, 28 Kasım'da kelime alanıyla kuruluyor; bu yüzden oran 1,4 kattan
  2,1 kata çıktı.
- Makine: Ryzen 7 7840HS dizüstü, Windows "Dengeli" güç planı. Ölçüm sırasında
  Chrome, TortoiseGit önbelleği ve NitroSense çalışıyordu. Yavaşlığın kesin
  nedeni ölçülmedi.

## Yazma nereye gidiyor (bugünkü motor, 2 seed)

Geçici sayaçlarla (commit edilmedi; [betik](benchmarks/ingest-stages-20261128/instr-ingest.mjs)).
Ön plan yazma 19,5–21,9 s:

| Aşama | Süre | Not |
| --- | ---: | --- |
| Belgeyi indekse ekleme (`add_builder`) | 5,4–6,1 s | trigram ve alan posting'leri, belge başına |
| Run posting'lerini yazma (`finish_delta`) | 5,9–6,4 s | 100 commit × ~60 ms |
| Run builder'ı açma | 1,6–1,7 s | |
| Run kaynak dosyası | 1,1–1,2 s | |
| Corpus okuma (düzenek) | 1,2–1,3 s | motorun dışı |
| WAL, manifest, temizlik, kodlama | ~2 s | WAL fsync 0,3 s |

Arka planda (ayrı iş parçacığı): 34 merge, 15,7–16,5 s; bunun 11,8–12,4 s'i
indeks yeniden kurma. Bakımdaki son merge'ler 4,8 s, sözlük ve sıralama
kurulumu 3,0–4,5 s. Bekleme (bütçe/slot) ölçülebilir değil (~0 s).

**Yorum:** Yazmanın ~%60'ı her 500 belgelik commit için tam bir trigram
indeksi kurup diske yazmak. Sonra merge'ler bu indeksleri tekrar tekrar
yeniden kuruyor. Tantivy tek iş parçacığıyla 10,8 s'de bitiriyor ve trigram
indeksi kurmuyor. Fark mimari: kod regresyonu değil.

## Commit indeksinin içi (ikinci tur, makine hızlıyken)

Daha ince sayaçlar ([betik](benchmarks/ingest-stages-20261128/instr-fine.mjs)),
toplam 18,5 s, ön plan yazma 12,4 s:

| Aşama | Süre | Ne yapıyor |
| --- | ---: | --- |
| Gram tablosuna ekleme | 1,65 s | belge başına trigram → posting (hash tablosu) |
| Trigram çıkarma | 1,07 s | metinden sıralı, tekil gram listesi |
| Metni katlama | 0,38 s | |
| Terimleri gezme + posting kodlama | 1,18 s | commit başına ~12 ms |
| Dizin yazma | 0,97 s | |
| Yazılan indeksi yeniden açma | 1,34 s | dizini baştan ayrıştırıp sayfalarla karşılaştırıyor (0,73 s) |
| Yazılan kaynağı yeniden okuma | 1,23 s | builder kayıtlarını diskteki run'dan çıkarıyor |
| Kaynak dosyası yazma | 0,65 s | |
| Corpus okuma (düzenek) | 0,74 s | |

Arka planda 34 merge 9,3 s CPU; bakımdaki son merge'ler 2,7 s.

**Tek bir sıcak nokta yok:** her parça 0,4–1,7 s. Denenen: gram tablosunda
SipHash yerine anahtarlı çarpım hash'i ekleme süresini 1,6 → 1,2 s indirdi ama
toplam değişmedi (18,3'e karşı 18,3 s, 2 tur). Geri alındı
([log](benchmarks/ingest-stages-20261128/hash-try/)).

## Düzeltme: commit kaynağını yeniden okumamak

Commit, delta flush ve arka plan WAL flush'ı run kaynağını yazdıktan sonra
dosyayı baştan okuyup ayrıştırarak builder kayıtlarını çıkarıyordu
(`reused_builder`). Artık kayıtlar yazılırken toplanıyor
(`write_run_recorded`, `Builder::from_written`):

- **Doğrulama korunuyor:** her 8 MiB'lık çerçeve zaten diskten geri okunup
  CRC'si hesaplanıyordu; şimdi bu CRC yazılan baytlarınkiyle karşılaştırılıyor
  ve farklıysa commit `Corrupt` ile duruyor. Kaynak CRC'si yine dosyadan.
  Belgeler yazılmadan önce doğrulanmıştı; anahtar sırası ve sürüm aralığı
  builder'da tekrar kontrol ediliyor.
- **Merge ve revizyonlar eski yolda:** kayıtları bellekte tutmak büyük
  merge'lerde RAM'i artırırdı (50k'da ~7 MB). Commit yolu en fazla 10.000
  kayıt.
- **Format değişmedi:** yeni yol eski yolla byte byte aynı `.fdb`, `.idx` ve
  `.records04.idx` üretiyor (test). Disk 270.463.076 bayt, iki kolda aynı.

**50k seed, aynı oturumda 4 tur (eski, yeni sırası her turda ters):**

| | Toplam | Yazma | Bakım | Commit p50 | CPU | Tepe private commit |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Önce | 21,56 s | 14,65 s | 3,60 s | 146,4 ms | 33,2 s | 18,6–19,1 MiB |
| Sonra | **20,61 s** | **13,71 s** | 3,56 s | **137,8 ms** | 32,9 s | 18,2–19,9 MiB |

Yazma −%6,4, toplam −%4,4. Arama ölçülmedi: indeks dosyaları aynı.
[Log](benchmarks/ingest-stages-20261128/recorded-ab/).

**Testler** (`src/engine/recorded_tests.rs`):
- Birden fazla çerçeveye yayılan, silme ve büyük belge içeren bir run: yeni yol
  eski yolla aynı dosyaları ve belgeleri veriyor.
- Sırasız girişler reddediliyor, indeks dosyası kalmıyor.
- Diske yazılan bir bayt yazılandan farklıysa commit duruyor, tutamaç
  zehirleniyor; yeniden açılışta WAL commit'i geri getiriyor.
- Tam test paketi (mevcut kesilme ve süreç öldürme testleri dahil), fmt,
  clippy temiz.

**Kalan yeniden okuma:** yazılan indeks hâlâ yeniden açılıp ayrıştırılıyor
(1,34 s). Bu bilerek konmuş bağımsız bir kontrol; kaldırmak ayrı karar.

## Yöntem ve sınırlar

- 50k trwiki (SHA `881756DA…CF12`), özgün gövdeler, 100 commit × 500 belge,
  `maintain_idle` + türetilmiş önbellekler. Sıcak cache, tek süreç.
- A/B sırası her turda tersine döndü (eski, yeni, yeni, eski, …). Eski ikili
  geçici bir worktree'de `2df025e`'den derlendi; worktree silindi.
- Sayaçlar ön plan ve arka plan iş parçacığını ayrı topluyor; iç içe aşamalar
  toplanmamalı. Sayaç maliyeti ölçülmedi (50k belge için ~200k `Instant`).
- Ölçülmedi: soğuk cache, makinenin yavaşlama nedeni, merge'siz yükleme.
