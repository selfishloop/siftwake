# Commit kelime sözlüğünü run'la aynı anda yazmak — 50k, 30 Kasım

Önceki: [MEMORY-OPEN-50K-20261130.md](MEMORY-OPEN-50K-20261130.md) (`c80ccd6`).
Commit edildi.

## Prob: yeni dosyaların açılışı ve kelime sözlüğü

`c80ccd6` üzerinde, commit yolunu adım adım ölçen geçici bir yamayla 50k
seed koşuldu (yama commit edilmedi; ortalamalar commit başına):

| Adım | Süre |
| --- | --- |
| Kaynak kirası açılışı | 1,0 ms |
| İndeks başlık bağı (`index_binding`) | 0,8 ms |
| Kelime sözlüğünün açılışı (`attach_words`) | 2,4–2,8 ms |
| Sıra cache'i (yok) | 0,1 ms |
| Kelime grupları: sıralama | 3,0 ms |
| Kelime sözlüğü yazımı | 14,5–15,3 ms |
| ↳ grupları ilerletme | ~8–10 ms |
| ↳ kayıt kodlama, blok CRC, yazma | ~5 ms |
| ↳ fsync | 1,0–1,6 ms |
| ↳ dosyayı kapatma | 0,1 ms |

- Yeni yazılmış dosyaların açılışları artık küçük; önceki işteki ~11 ms'lik
  taze açılış başka dosyalarda tekrar etmiyor.
- Asıl kalem kelime sözlüğü: commit başına ~18 ms CPU, ön planda ve run'ın
  kaynak ve indeksi yazıldıktan sonra. Bir commit'te ~42 bin kelime, ~117 bin
  posting, ~580 KB kayıt.

## Ne değişti

Commit ve delta flush'ta kelime sözlüğünün kayıtları (kayıtlar, ofsetler,
blok tablosu) **ayrı bir thread'de**, run'ın kaynağı ve indeksi yazılırken
yazılıyor. Kelimelerin run kimlikleri yazımdan önce biliniyor (anahtar
sırası), bu yüzden kayıtlar kaynağı beklemiyor.

Sözlüğü run'a bağlayan başlık (run kimliği, kaynak sonu ve CRC'si, sıra,
slot sayısı) ise indeks kurulduktan sonra yazılıyor ve dosya fsync ediliyor.
Bu, run açılmadan ve manifest yayımlanmadan önce oluyor; yayımdaki sıra
değişmedi.

- Başlık yazılana kadar sıfır kalıyor. Kesilmede kalan dosya hiçbir zaman
  yüklenmiyor; yayımlanmamış run'ın diğer dosyalarıyla birlikte bakımda
  toplanıyor (önceden de yayımlanmamış run'ın sözlüğü böyle toplanıyordu).
- Slot sayısı başlıkta indeksle karşılaştırılıyor; uyuşmazsa commit
  başarısız oluyor ve dosya siliniyor.
- Thread hatası veya panik commit'i başarısız yapıyor; sözlük hatası eskisi
  gibi commit'i düşürüyor.
- Üç çağrı yeri (büyük commit, delta flush, arka plan ön ek flush'ı) tek bir
  `write_commit_run` fonksiyonunda.
- Merge sözlüğü (`write_merged_words`) değişmedi.

## Testler

- `source_read_back_mismatch_fails_the_commit_and_leaves_nothing_committed`
  güçlendirildi:
  - Kaynak geri okuması bozulup commit düştüğünde, ayrı thread'in yazdığı
    başlıksız sözlük diskte kalıyor ve yüklenmiyor.
  - Sonraki commit ve bakımdan sonra bu dosya toplanmış oluyor.
  - Eski kodla bu kontrol kırılır: orada sözlük indeksten sonra yazıldığı
    için dosya hiç oluşmuyordu.
- Süreç sonlandırma testi (`commit_words_tests`, sözlük fsync'inden sonra
  kill) aynen geçiyor; işaret artık başlık yazımında.
- Tam paket (21 test ikilisi, `--no-fail-fast`), `cargo fmt --check` ve
  `cargo clippy --all-targets -- -D warnings` temiz.

## Ölçüm

Aynı düzenek: `trwiki-100k-cap200k` corpus'unun ilk 50.000 belgesi, özgün
gövdeler, 500 belgelik commit, sıcak cache, 4 tur, sıra her turda ters.
Makine öncekinden sakin (Tantivy 12,3–12,5 s; önceki koşuda 14,2–14,5 s).

| 4 tur | `c80ccd6` | ayrı thread | Tantivy |
| --- | --- | --- | --- |
| Yükleme + bakım | 12,93 / 12,40 / 11,98 / 12,09 s | **11,25 / 11,30 / 10,95 / 11,12 s** | 12,45 / 12,41 / 12,43 / 12,26 s |
| ↳ ön plan yazma | 9,26 / 8,69 / 8,29 / 8,55 s | **7,34 / 7,17 / 6,89 / 7,03 s** | 12,37 / 12,33 / 12,34 / 12,17 s |
| CPU | 19,5 / 19,2 / 19,0 / 18,7 s | 19,0 / 19,2 / 19,0 / 18,8 s | 21,6 / 21,2 / 21,8 / 21,7 s |
| Tepe private commit | 21,7–23,1 MiB | 22,2–23,0 MiB | 42,6–44,2 MiB |
| Disk | 169,6 MB | 169,6 MB | 128,4 MB |
| Önek ilk sayfa (41 sorgu) | 28,0–28,4 ms | 27,3–27,8 ms | 35,2–36,3 ms |
| Kelime ilk sayfa | 24,4–24,7 ms | 23,6–24,1 ms | 30,1–30,5 ms |
| Alt dize ilk sayfa | 191–209 ms | 189–201 ms | — |

- **Her turda daha kısa:**
  - Yükleme + bakım −1,0…−1,7 s; medyan 12,25 → 11,19 s (−%9).
  - Ön plan yazma −1,3…−1,9 s; medyan 8,62 → 7,10 s (−%18).
  - Kazanç probun öngördüğü ~1,7 s ile uyumlu.
- **CPU aynı:** iş aynı, yalnız paralel yapılıyor.
- **Tepe RAM:** medyan ~+0,5 MiB (21,85 → 22,35 MiB), aralıklar örtüşüyor.
  Sözlük tablosu zaten bellekteydi; ek olan, eş zamanlı yazarken tutulan
  tampon ve sıralama dizisi.
- **Tantivy'ye oran (medyan):** yükleme + bakım 0,90, ön plan yazma 0,58.
- Arama aynı (sayfalar oracle'a karşı doğrulandı, süre farkı gürültü
  düzeyinde); disk aynı.

Ölçülmeyenler:

- tek çekirdekli veya yüklü makine: kazanç boşta bir çekirdeğe dayanıyor,
  çekirdek yoksa sıralı yola yakın olur;
- soğuk cache, eşzamanlı yük, 50k üstü, Linux;
- küçük commit'ler (WAL yolu) bu yoldan geçmiyor; delta flush geçiyor ama
  ayrı ölçülmedi.

## Sırada

- Kelime sözlüğü açılışı (commit başına ~2,5 ms): yazıcının durumundan açmak.
- Grupları ilerletmenin kendisi (~8–10 ms CPU, artık paralel): kelime başına
  ayırma ve rastgele erişim.
- Merge sözlüğünü de merge'in kendisiyle aynı anda yazmak.
- Kayıt ve posting spool'larının JSON gidiş-dönüşü (`finish_delta`).
