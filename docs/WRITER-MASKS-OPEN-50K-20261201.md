# İlk snapshot'ta yazıcının görünürlük önbelleği — 50k, 1 Aralık

Önceki: [STAGE-READ-WINDOW-50K-20261130.md](STAGE-READ-WINDOW-50K-20261130.md) (`30d0da7`).

## Neden açılış

Yazmada kalan kalemlere bakıldı. Commit'lerin ikinci yarıda uzaması
(`stage-read-window-20261130/paired/`, 8 seed) şöyle:

- İlk 50 commit ortalama ~62 ms, son 50 commit ~73 ms.
- Fark seed başına 0,4–0,6 s; ön plan yazma ~6,8 s, yani ~%7.
- Artışın çoğu `stage_frame`'de (+4 ms/commit). Ayrıca `reclaim` +2,5 ms,
  `merge_poll` +1,5 ms.
- Bu farkın tamamı geri alınsa bile kazanç ≤ 0,5 s. Açılıştaki fark ise
  Tantivy'nin ~6 katıydı, o yüzden önce açılışa geçildi.

## Prob: sıcak açılış

`30d0da7`, 50k seed, iki run. Bütün dosyalar önce bir kez okundu.
Başlangıç ölçümü (`head/`, 6 açılış): FDB 21,5–22,7 ms, Tantivy 3,6–4,1 ms.

Açılış geçici yamalarla bölümlere ayrıldı (`probe/`, `probe2/`). Her
`eprintln` ~1 ms ekliyor, bu yüzden dış toplamlar şişik; aşağıdakiler
iç ölçümler:

| Adım | Süre |
| --- | --- |
| Kilit ve manifest | ~0,8 ms |
| Run başına: kaynak kirası | 0,7–0,8 ms |
| Run başına: mühürlü indeks açılışı | ~1,0 ms |
| Run başına: kelime sözlüğü ve sıra eki | ~0,3 ms |
| WAL, maskeler, geçici dosyalar | ~0,4 ms |
| **İlk snapshot yayımı (`refresh_snapshots`)** | **17–19 ms** |
| Eski dosya taraması (`collect_obsolete`) | ~2 ms |

Açılışın ~%75'i ilk snapshot yayımında gidiyordu:

- Önceki yayım olmadığı için görünürlük maskeleri sıfırdan kuruluyordu:
  bütün run'ların bütün anahtarları (50k) bir yığınla birleştirilerek
  geziliyordu.
- Oysa `Database::open` aynı maskeleri birkaç satır önce kurup yazıcının
  önbelleğine koyuyor (0,03 ms). Anahtar aralıkları ayrık run'lar okunmuyor.

## Ne değişti

İlk yayım, ya da önceki yayımın kullanılamadığı herhangi bir yayım, tam
kurulumdan önce yazıcının önbelleğini deniyor (`writer_snapshot_masks`):

- Her run'ın maskesi önbellekten alınıyor; gölge anahtarlar sonra
  gizleniyor. Yazıcının kendi araması da önbelleği aynı biçimde kullanıyor.
- Önbellek açılışta run'lardan kuruluyor. Run listesi her değiştiğinde
  (flush, merge, hafif flush, streamed commit) sıfırlanıyor. Bu yüzden
  önbellekteki bir kayıt mevcut run'ları kapsıyor.
- Herhangi bir run önbellekte yoksa eskisi gibi tam kurulum yapılıyor;
  `snapshot_mask_reference_for_diagnostics` de tam kurulumu zorluyor.
- Test ve debug derlemelerinde sonuç tam kurulumla bit bit karşılaştırılıyor
  (yerine koyma yolundaki kontrolün aynısı).
- Yeni sayaç: `SnapshotPublication::mask_writer_cache_publications`.
- Disk biçimi değişmedi.

## Testler

- Yeni `first_publication_after_open_uses_the_writer_visibility_cache`:
  - Kurulum: üst üste binen dört run (aynı anahtarların sürümleri ve
    silmeleri), WAL'de gölge anahtarlar (bir yazım, iki silme), yeniden
    açılış.
  - İlk yayım önbellekten geliyor (sayaç 1, tam kurulum 0).
  - Okunan 80 anahtar ve arama sayfası yazıcıyla aynı.
  - Önbellek boşaltılınca tam kuruluma düşülüyor ve sonuç aynı.
- Mutasyonla kırıldı:
  - gölge anahtarlar gizlenmeyince testin kendi karşılaştırması;
  - önbellek uygulanmayınca bit eşitliği kontrolü.
- Tam paket (314 test, `--no-fail-fast`), `cargo fmt --check` ve
  `cargo clippy --all-targets -- -D warnings` temiz.

## Ölçüm

Eşli ölçüm (`paired/`, `ab.ps1`):

- Corpus: `trwiki-100k-cap200k`'ün ilk 50.000 belgesi, özgün gövdeler.
- `30d0da7` ile bir FDB seed'i ve bir Tantivy seed'i (yükleme + bakım);
  bütün dosyalar bir kez okundu (sıcak cache).
- 10 tur. Her turda `30d0da7` ve yeni ikili aynı veritabanını ayrı
  süreçlerde açtı (sıra her turda ters), ardından Tantivy açıldı.
- Açılış: `Database::open` + `snapshot_reader().acquire()`.
- İlk sonuç: ilk önek sorgusu, oracle ile karşılaştırılarak.

| 10 tur | `30d0da7` | yazıcı önbelleği | Tantivy |
| --- | --- | --- | --- |
| Açılış, medyan (en iyi) | 22,32 (21,30) ms | **5,32 (4,99) ms** | 4,05 (3,67) ms |
| Açılış → ilk sonuç, medyan (en iyi) | 24,76 (23,84) ms | **7,83 (7,51) ms** | 6,57 (6,10) ms |
| Tepe private commit, medyan | 2,4 MiB | 2,1 MiB | 2,4 MiB |

- Açılış 4,2 kat kısaldı. Açılış → ilk sonuçta Tantivy'ye fark 18,2 ms'den
  1,3 ms'ye indi.
- Yazma yolu değişmedi: commit'lerde önceki yayım var, artımlı yol
  kullanılıyor.

Ölçülmeyenler:

- soğuk cache (ilk okuma diskten);
- çok run'lı veya çok silmeli (seyrek önbellek sınırını aşan) veritabanı:
  orada tam kuruluma düşülür ve süre eskisi gibidir;
- 50k üstü, eşzamanlı yük, Linux;
- arama matrisiyle tam koşu (arama yolu değişmedi).

## Kalan açılış

Kalan ~5,3 ms'nin kalemleri yukarıdaki tabloda:

- Run başına kaynak kirası 0,7–0,8 ms: Windows'ta yolun her üst dizini için
  bir `symlink_metadata` çağrısı, iki kez.
- Eski dosya taraması ~2 ms: dizin listeleme ve manifestin yeniden okunması.
- Run başına mühürlü indeks açılışı ~1 ms.
