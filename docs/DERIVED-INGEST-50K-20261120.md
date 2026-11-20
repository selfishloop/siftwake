# Türetilmiş önbelleklerin bakımda üretimi — 50k ingest

20 Kasım. Kelime sözlüğü (SWWRD002) ve mtime sütunu (SWORD001) artık bakım
tarafından yeni run'lar için kendiliğinden üretiliyor. Varsayılan derleme,
kaynak `.fdb`, `.idx` ve manifest değişmedi. Önceki adımlar:
[sözlük](WORD-DICTIONARY-50K-20261120.md) · [sıralama](MTIME-ORDER-ABI-50K-20261120.md).

## Güncel durum — bakım süresi kısaltıldı

Sabit `fdb` slotunda (39 run, 80.514 belge sürümü) aşama profili alındı.
Sözlük kurulumunun 26,84 s'sinin yalnız 0,53 s'si belge okumaydı. Kalan süre
kelime ve gram çiftlerinin sıralanıp birleştirilmesindeydi: 13,10 s kelime
birleştirme, 5,60 s gram birleştirme, 6,21 s katlama ve parça dosyası. Yapılanlar:

- **Bellek ayırmasız birleştirme.** Her parça okuyucusu tek bir anahtar
  tamponunu yeniden kullanır, heap indislerle çalışır, gruplar yeniden
  kullanılan tamponlara dolar.
- **Kelime içinde gram tekilleştirme.** Gram pencereleri ayırma yapmadan
  üretilir ve kelime içinde sıralanıp tekilleştirilir. Tekrarlı uzun bir kelime
  artık binlerce aynı çift üretmiyor; 64 B bütçeli testte 100 s'den 0,5 s'ye indi.
- **Kelime içi tekilleştirme** HashSet yerine yeniden sıralanan dizi ile.
- **Tamsayı ön ek.** Sıralama ve birleştirme önce anahtarın ilk 8 baytını
  karşılaştırır; eşitse tam baytlara düşer. Ölçülebilir kazanç görülmedi,
  sıra aynı kaldığı için tutuldu.
- **Tek okuma geçişi.** mtime sütunu sözlükle aynı belge okumasından üretilir.
- **Paralel run.** `maintain_idle` eksik run'ları en çok 4 işçiyle (çekirdek
  sayısının yarısı) paralel kurar. Sıralama bütçesi işçilere bölünür.
  Arka plan `poll_maintenance` commit CPU'sunu korumak için tek işçide kalır.
- **Küçük birleştirme okuyucuları.** Birleştirmede açık olan her parça
  okuyucusu 4 KiB tampon kullanır. 16 KiB ile paralel tepe 27,7–28,0 MiB'tı.

Profil: aynı slotta sözlük kurulumu 26,84 → 20,88 s (tek işçi, makine yükü
koşular arasında değişti). Sözlük dosyaları her koşuda bayt bayt aynı.
[Profil](benchmarks/derived-profile-20261120/) · [Profil aracı](benchmarks/derived-profile-20261120/profile-bench.rs)

Aynı 50k ingest ve ABBA düzeni:

| Ölçüm | Varsayılan | Sözlük + sütun |
| --- | ---: | ---: |
| Yazma, 100 commit | 41,92 / 39,39 s | 41,36 / 39,82 s |
| Commit p95 | 1.065–1.123 ms | 1.121–1.175 ms |
| Bakım (`maintain_idle`) | 6,46 / 6,56 s | **11,05 / 10,97 s** |
| Toplam | 48,37 / 45,95 s | 52,41 / 50,79 s |
| Süreç CPU | 48,00 / 46,02 s | 60,63 / 59,47 s |
| **Tepe private commit, bakım dahil** | 15,93 / 16,31 MiB | **19,59 / 20,59 MiB** |
| Disk | 307,74 MB | 386,30 MB |
| `kendisine çıkacağını` ilk 50 | 90,1 / 92,2 ms | 6,1 / 7,6 ms |

- **Bakımın ek süresi +16 s'den +4,5 s'ye indi.** Toplam ingest varsayılanın
  %5–9 üstünde. CPU zamanı paralellik nedeniyle +12–13 s.
- **Tepe RAM** varsayılanın 3,7–4,3 MiB üstünde. Sıralı sınırlı kurucuda
  fark 2 MiB civarındaydı; paralellik bunun bedeli.
- Bu koşuda makine öncekilerden yavaştı (varsayılan bakım 5,4 yerine 6,5 s);
  karşılaştırma aynı koşudaki varsayılan kola göredir.

[Ham sonuçlar](benchmarks/derived-ingest-fast2-50k-20261120/ingest.jsonl) ·
[16 KiB tamponlu paralel koşu](benchmarks/derived-ingest-fast-50k-20261120/ingest.jsonl) ·
[Test ve Clippy logları](benchmarks/derived-ingest-fast2-50k-20261120/)

Doğrulama: bayt eşitliği testi üç bütçede geçti. Test paketleri varsayılan
**239 / 0 / 16**, sözlük **246 / 0 / 17**, sıralama **255 / 0 / 19**
(geçti / kaldı / ignored). `cargo fmt --check` ve üç profilde Clippy geçti.

## Önceki durum — sınırlı bellekli kurucu

Sözlük artık sabit bütçeli dış sıralama ile kuruluyor: (kelime, slot)
çiftleri 2 MiB'lık tamponda toplanır, sıralanıp parça dosyalarına dökülür ve
akışla birleştirilir. Gram listeleri ikinci bir 2 MiB sıralayıcıdan gelir.
Bölümler geçici dosyalardan tek dosyaya kopyalanır, blok CRC'leri kopyalama
sırasında hesaplanır. Biçim değişmedi: çıktı eski kurucuyla bayt bayt aynı.

Aynı ingest ve ABBA düzeni, yeni ikililer:

| Ölçüm | Varsayılan | Bellek içi kurucu | **Sınırlı kurucu** |
| --- | ---: | ---: | ---: |
| Yazma, 100 commit | 35,52 / 33,86 s | 34,49 / 34,17 s | 34,49 / 33,98 s |
| Commit p95 | 1.021–1.054 ms | 1.017–1.022 ms | 1.031–1.055 ms |
| Bakım (`maintain_idle`) | 5,47 / 5,38 s | 15,90 / 16,29 s | 22,16 / 21,27 s |
| Toplam | 40,99 / 39,23 s | 50,40 / 50,46 s | 56,65 / 55,25 s |
| Süreç CPU | 41,02 / 41,33 s | 51,52 / 51,16 s | 55,97 / 56,05 s |
| **Tepe private commit, bakım dahil** | 15,69 / 16,12 MiB | 165,25 / 166,28 MiB | **17,58 / 18,45 MiB** |
| Disk | 307,74 MB | 386,30 MB | 386,30 MB |
| `kendisine çıkacağını` ilk 50 | 82,4 / 84,2 ms | 5,6 / 6,8 ms | 5,7 / 6,5 ms |

- **RAM kapısı GEÇTİ.** Bakım dahil tepe, varsayılanın 1,9–2,3 MiB üstünde.
- **Bedeli bakım süresi:** Parça dosyalarına yazıp okumak, bellek içi kurucuya
  göre 5,0–6,3 s ekledi. Varsayılana göre toplam +15,3–16,0 s (%37–41).
- **Disk ve sonuç aynı:** Toplam boyut iki kurucuda bayt bayt aynı, sorgu
  sonuçları ve süreleri aynı aralıkta.

[Ham sonuçlar](benchmarks/derived-ingest-bounded-50k-20261120/ingest.jsonl) ·
[Koşu kimliği](benchmarks/derived-ingest-bounded-50k-20261120/status.json) ·
[Kurucu kaynağı](../src/segment/words_build.rs)

Doğrulama: rastgele 3 run'lı veride (Türkçe karakter, noktalama, 70 KB'lık
tek kelime, boş belge, silinmiş slot) 64 B, 4 KiB ve 2 MiB bütçelerde çıktı
bellek içi kurucuyla bayt bayt aynı; geride parça dosyası kalmadı. Süreç
sonlandırma testi parça dosyaları varken öldürülen kurulumu da kapsıyor;
strict open hepsini sildi. Test paketleri: varsayılan **239 / 0 / 16**, sözlük
**246 / 0 / 17**, sıralama **255 / 0 / 19** (geçti / kaldı / ignored). fmt ve üç
profilde Clippy geçti.

[Varsayılan](benchmarks/derived-ingest-bounded-50k-20261120/tests-default.log) ·
[Sözlük](benchmarks/derived-ingest-bounded-50k-20261120/tests-word.log) ·
[Sıralama](benchmarks/derived-ingest-bounded-50k-20261120/tests-order.log)

## İlk ölçüm — bellek içi kurucu

İlk 50.000 cap200k belgesi, 500 belge/commit akışlı ingest, sonunda
`maintain_idle`. Her belgeye belirlenimci sentetik mtime alanı eklendi; iki
kolda payload aynı. ABBA: varsayılan → sözlük+sütun → sözlük+sütun → varsayılan.
Her kol boş geçici klasöre yazdı, klasör koldan sonra silindi.

| Ölçüm | Varsayılan | Sözlük + sütun |
| --- | ---: | ---: |
| Yazma, 100 commit | 33,76 / 35,55 s | 34,49 / 34,17 s |
| Commit p50 / p95 / max | 221–227 / 1.026–1.040 / 1.140–1.304 ms | 223–228 / 1.017–1.022 / 1.170–1.271 ms |
| Bakım (`maintain_idle`) | 5,51 / 5,52 s | **15,90 / 16,29 s** |
| Toplam | 41,05 / 39,28 s | 50,40 / 50,46 s |
| Süreç CPU | 41,25 / 40,70 s | 51,52 / 51,16 s |
| Disk | 307,74 MB | 386,30 MB |
| Sözlük / sütun | — | 77,96 / 0,60 MB |
| Tepe private commit, yazma | 17,21 / 15,88 MiB | 16,18 / 16,53 MiB |
| **Tepe private commit, bakım dahil** | 17,21 / 16,07 MiB | **165,25 / 166,28 MiB** |
| Yeniden açılış | 259–262 ms | 262–265 ms |
| İlk `olduğu` ilk 50 | 2,1–2,2 ms | 2,9–3,2 ms |
| `kendisine çıkacağını` ilk 50 | 71,4 / 83,3 ms | 5,6 / 6,8 ms |

- **Commit yolu değişmedi.** Önbellek işi commit'i beklemiyor, bakımda
  çalışıyor. Bu koşuda yazma sırasında `poll_maintenance` çağrılmadı, bütün
  önbellek işi `maintain_idle` içinde yapıldı.
- **Bakım 10,4–10,8 s uzadı.** Neredeyse tamamı sözlük kurulumu.
- **RAM KALDI.** Sözlük kurucusu bir run'ın bütün kelime ve slot listelerini
  bellekte topluyor. Bakım dahil tepe 16–17 MiB'tan 165–166 MiB'a çıktı.
  Varsayılan yapılmadan önce sınırlı bellekli kurucu gerekir.
- **Disk:** Temiz 3 run'lı yerleşimde sözlük 77,96 MB, %25,3 ek. Sütun 0,60 MB.

[Ham sonuçlar](benchmarks/derived-ingest-50k-20261120/ingest.jsonl) ·
[Koşu kimliği](benchmarks/derived-ingest-50k-20261120/status.json) ·
[Ölçüm aracı](benchmarks/derived-ingest-50k-20261120/ingest-bench.rs)

## Tasarım

- **Arka plan işi:** `poll_maintenance`, flush, merge ve revizyon işi yokken
  önbelleği eksik bir run için tek bir işçi başlatır. İşçi değişmeyen run'ı
  paylaşılan indeksinden okur, eksik dosyaları yazar ve aynı run'ı dosyalar
  bağlı olarak yeniden açar. Açılış, normal açılışla aynı strict kontrolü yapar.
- **Devralma:** Yazıcı, sonraki `poll_maintenance` çağrısında run hâlâ canlıysa
  yeni handle'ı yerine koyar ve snapshot'ları yeniler. Açık snapshot'lar eski
  handle'ı tutar; bir sorgunun aday ve doğrulama seçimi asla ortada değişmez.
  Run arada merge ile emekli olduysa sonuç atılır, dosyaları reclaim siler.
- **Hata:** Önbellek hatası veritabanını bozmaz; run mevcut handle ve normal
  arama yollarıyla kalır ve bu handle'da tekrar denenmez.
- **`maintain_idle`** eksik bütün önbellekleri senkron tamamlar.
  `set_derived_indexes(false)` üretimi kapatır.
- **Kapanış:** `Drop` süren işi bekler. Kesilen kurulumun geçici dosyalarını
  strict open temizler.

[Kaynak](../src/engine/derived.rs)

## Doğrulama

| Kontrol | Sonuç |
| --- | --- |
| Yazma döngüsü | 4 tur commit + flush + `poll_maintenance`. Önbellekler yeniden açılış olmadan bağlandı. Sıralı ve exact sonuçlar kaba kuvvetle aynı. Devralmadan önce alınan snapshot doğru sonuç verdi. Yeniden açılışta dosyalar bağlandı. |
| Kapalı | `set_derived_indexes(false)` ile hiçbir önbellek dosyası yazılmadı, sonuçlar aynı. |
| Merge yarışı | İşçi çalışırken run merge ile emekli oldu; sonuç atıldı, sıralama doğru, sonra yeni run için önbellek kuruldu. |
| Süreç sonlandırma | Dosyalar yazıldıktan sonra, handle devrinden önce süreç öldürüldü. Yeniden açılış dosyaları bağladı, sonuçlar doğru. |
| Önceki testler | Sözlük ve sıralama testleri otomatik üretim açıkken geçti. |
| Test paketleri | Varsayılan **239 / 0 / 16**, sözlük **245 / 0 / 17**, sıralama **254 / 0 / 19** (geçti / kaldı / ignored). fmt ve üç profilde Clippy geçti. |

[Test kaynağı](../tests/derived_indexes.rs)

## Ölçüm sınırları

- mtime değerleri sentetik. Yazma sırasında arka plan üretimiyle eşzamanlı
  commit gecikmesi ayrıca ölçülmedi; bu koşuda üretim bakıma kaldı.
- Churn sonrası disk, 4R, soğuk cache ve 500k ölçülmedi.
- RAM değerleri harness sürecinin Windows private commit sayacıdır; 10 ms
  örneklemeyle faz tepesi.

## Sonraki adım

- **Bakım süresi, kalan +4,5 s.** Parça dosyası G/Ç'si (39 run'da ~640 MB yazılıp
  okunuyor) en büyük kalem. Sıralı anahtarlarda ön ek sıkıştırması ve sözlüğü
  merge çıktısıyla birlikte kurmak (aynı belgeler zaten okunuyor) sıradaki adaylar.
- **Yazma sırasında üretim.** `poll_maintenance` ile yazma sürerken üretildiğinde
  commit gecikmesi ayrıca ölçülmeli.
