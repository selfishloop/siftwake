# Yazılan indeksi kurucunun durumundan açmak — 50k, 30 Kasım

Önceki: [NO-REOPEN-50K-20261130.md](NO-REOPEN-50K-20261130.md) (`c48ebd8`).
Commit edildi.

## Ne değişti

Commit ve merge yeni run'ın indeksini (SEG05/06, kaynak referanslı) artık
dosyadan açmıyor. Kurucu yazarken şunları tutuyor:

- terim sayfası çitleri, koleksiyonlar, bloom ve posting sayısı
  (`term_pages::Written`); her sayfanın CRC'si yazılan baytlardan;
- MET04 kayıt sayfalarının kökleri, silinmiş bitmap'i ve son anahtar
  (`BuilderPages`);
- canlı kayıt sayısı.

`DiskIndex::from_written` indeksi bu durumdan ve **yazıcıların kendi dosya
tanıtıcılarından** kuruyor. Böylece dizin ayrıştırma, MET04'ün kayıt kayıt
karşılaştırılması, MET04'ün tam CRC'si ve terim sayfalarının yeniden okunması
kalktı.

Asıl kazanç tanıtıcılardan geliyor. İlk sürüm dosyayı `File::open` ile yeniden
açıyordu ve hızlanma vermedi. Prob, yeni yazılmış bir dosyanın ilk açılışının
bu makinede commit başına ~11 ms sürdüğünü gösterdi (`open-probe/`). Aynı
dosyanın sonraki açılışı ~1,5 ms. Bu maliyet süreç CPU'sunda görünmüyor;
büyük olasılıkla dosya tarayıcısından geliyor (doğrulanmadı). Tanıtıcıları
tutunca 133 açılışın toplamı 5 ms'ye indi; eski yol 1874 ms.

Sorgular okudukları terim ve kayıt sayfalarını eskisi gibi sayfa CRC'lerine
karşı kontrol ediyor. Kapatılmış veritabanını açmak ve Strict açılış
değişmedi. JSON dizinli indeksler ve MET04 yazımı başarısız olursa eski yol
(`open_written`) kullanılıyor.

## Testler

- Yeni `a_written_index_matches_the_one_parsed_from_its_files`:
  - 2200 + 100 belge ve 734 silme; birden çok MET04 yaprağı ve kökü, çok
    sayıda terim sayfası.
  - Kurucudan açılan indeksin türetilmiş durumu dosyadan ayrıştırılan
    açılışla birebir aynı: çitler ve CRC'leri, bloom, koleksiyonlar, silinmiş
    bitmap, son anahtar, sayılar, bayt boyutları.
  - Sayfa CRC'si 1 bit bozulunca test kırılıyor (denendi).
- `a_written_run_is_opened_without_reading_it_back`: commit başına tam dosya
  geçişi 4'ten 3'e indi; kalanlar yazıcıların kendi CRC'leri (kaynak, indeks,
  MET04).
- Tam paket (21 test ikilisi, `--no-fail-fast`), `cargo fmt --check` ve
  `cargo clippy --all-targets -- -D warnings` temiz. Son tanıtıcı değişikliğinden
  sonra `--lib` (198 test), fmt ve clippy yeniden çalıştırıldı.

## Ölçüm

Aynı düzenek: `trwiki-100k-cap200k` corpus'unun ilk 50.000 belgesi, özgün
gövdeler, 500 belgelik commit, sıcak cache, 4 tur, sıra her turda ters.
Makine gürültülü (Tantivy 14,2–14,5 s).

`run3/` sonuçları:

| 4 tur | `c48ebd8` | kurucudan açılış | Tantivy |
| --- | --- | --- | --- |
| Yükleme + bakım | 15,39 / 14,16 / 14,83 / 14,24 s | **13,73 / 13,35 / 13,17 / 13,35 s** | 14,36 / 14,47 / 14,24 / 14,24 s |
| ↳ ön plan yazma | 11,43 / 10,30 / 10,90 / 10,32 s | **9,79 / 9,54 / 9,36 / 9,55 s** | 14,27 / 14,41 / 14,19 / 14,18 s |
| CPU | 21,6 / 20,1 / 20,5 / 20,9 s | 21,2 / 20,4 / 20,4 / 20,2 s | 24,6 / 24,4 / 24,7 / 24,6 s |
| Tepe private commit | 20,4–22,3 MiB | 21,0–22,7 MiB | 42,5–44,5 MiB |
| Disk | 169,6 MB | 169,6 MB | 128,4 MB |
| Önek ilk sayfa (41 sorgu) | 29,8–30,3 ms | 30,2–31,8 ms | 38,2–40,1 ms |
| Kelime ilk sayfa | 25,5–26,5 ms | 25,9–26,6 ms | 32,1–33,5 ms |

- **Her turda daha kısa:**
  - Yükleme + bakım −0,8…−1,7 s; medyan 14,54 → 13,35 s (−%8).
  - Ön plan yazma −0,8…−1,6 s; medyan 10,61 → 9,55 s (−%10).
- **CPU aynı:** beklenen bir sonuç, çünkü kalkan bekleme süreç dışında.
- **Tantivy'ye oran (medyan):** yükleme + bakım 1,02 → 0,93, ön plan yazma
  0,67. Bu oturumda Siftwake toplamda Tantivy'den kısa sürdü.
- Arama, disk ve RAM aynı.

Diğer koşular:

- `run.log` ve `run2/` ilk sürümle (dosyayı yeniden açan) yapıldı.
- Turlar iki yöne de ±1 s oynadı; kazanç yoktu, prob bunun nedenini gösterdi.

Ölçülmeyenler:

- sessiz makine, soğuk cache, eşzamanlı yük, 50k üstü;
- dosya tarayıcısı olmayan makineler ve Linux: orada ilk açılış ucuzsa
  kazanç küçük olur;
- kazancın merge ve commit arasındaki dağılımı (prob: commit'lerde ~1,1 s,
  merge'lerde ~0,75 s açılış).

## Sırada

- Yeni yazılmış başka dosyaların taze açılışları: kelime sözlüğü, gram,
  sıra ve mühür dosyaları. Aynı tanıtıcı yaklaşımı uygulanabilir mi, prob
  gerekiyor.
- Kelime sözlüğü yazımı (dökümde %13).
- Kayıt ve posting spool'larının JSON gidiş-dönüşü (`finish_delta`).
