# Depolama biçimi sürümü: `sw_format_version` — 16 Aralık 2026

Durum: tamamlandı, commit edilmedi. C ABI 3.

## Sorun

`sw_abi_version` yalnız fonksiyon imzalarını kapsıyor. 0.3.2 bakımı run'ları
FDBLOG05'e çeviriyor ve 0.3.1 DLL'i bunları açamıyor, ama ABI sürümü 2'de
kaldığı için host bunu önceden göremiyordu (15 Aralık, Codex fark etti).

Daha kötüsü: 0.3.1 DLL'i FDBLOG05'i "unsupported file format" olarak
`Corrupt` sayıyor ve `SW_REBUILD_REQUIRED` dönüyor. Bu koda göre indeksi
silip yeniden kuran bir host, aslında sağlam olan veritabanını silebilir.

## Tasarım

- **Biçim numarası:** 1 = 0.3.1'e kadar (FDBLOG01/03/04 run kaynakları,
  manifest 3 ya da 4); 2 = 0.3.2'den beri (bakım FDBLOG05 yazar). Yalnız
  kaynak dosyalar sayılır; `.idx` önbellekleri eskiyse yeniden kurulur.
- **Manifest sürümü artırılmadı.** Artırılsaydı 0.3.2, 0.3.3'ün dokunduğu
  bir klasörü, biçim aynı olduğu hâlde reddederdi.
- **İleriye dönük kural:** yeni bir biçim manifest sürümünü (ya da run
  kaynağı magic'ini) de artırır. 0.3.3 ve sonrası bilinen ailenin daha büyük
  numarasını (FDBLOGnn > 05, FDBMANnn > 03) ve 4'ten büyük manifest
  sürümünü "daha yeni" sayar: açılış ve yoklama yeni `Error::FormatTooNew`
  hatasını döner, hiçbir dosya değişmez. Başka her bilinmeyen magic eskisi
  gibi bozuk kaynaktır.
- **Yoklama klasörü açmaz ve kilitlemez:** güncel manifesti ve her kaynağın
  ilk 8 baytını okur, başka bir oturum klasörü açık tutarken de çalışır.
  Bakım arada yeni manifest yayımlayıp eski run'ları silerse yeniden okur
  (en çok 3 kez).

## Değişiklik

Motor:

- `siftwake::FORMAT_VERSION` (2) ve `siftwake::storage_format(dir)`
  (`src/storage_format.rs`).
- `Error::FormatTooNew(String)`.
- `format::newer_magic`/`unsupported_magic`: run kaynağı okumalarında
  bilinmeyen magic artık ayrıştırılıyor; manifest magic'i ve JSON sürümü
  için aynı denetim (`src/manifest.rs`).

C ABI (`sw_abi_version` 2 → 3; sürüm 2 çağrıları aynı):

- `uint32_t sw_format_version(void)`.
- `int32_t sw_content_probe_format(const uint8_t *dir, uint32_t len,
  uint32_t *out_format)`: index yoksa 0; klasör yoksa `SW_NOT_FOUND`;
  daha yeni biçim `SW_FORMAT_TOO_NEW`; hata mesajı handle 0'da.
- Yeni durum `SW_FORMAT_TOO_NEW = -16`; `Error::FormatTooNew` buna eşlenir,
  oturumu zehirlemez.
- Başlık dosyası ve `capi/README.md` (biçim tablosu, açmadan önce yoklama,
  "`SW_FORMAT_TOO_NEW` için asla yeniden kurma" uyarısı).
- `tools/native_capi` artık ABI ≥ 2 kabul ediyor (önce tam 2 istiyordu).

`docs/ARCHITECTURE.md`: "Depolama biçimi sürümü" bölümü.

## Testler

Motor (`src/storage_format.rs`, `src/engine/dictionary_tests.rs`):

- Klasör yok → I/O NotFound; boş klasör → 0; açık veritabanı, commit ve
  flush sonrası → 1; kapattıktan sonra → 1.
- Bakımın FDBLOG05 yazdığı veritabanı → 2 (açıkken ve kapattıktan sonra).
- Manifest sürümü 5 (CRC'si yeniden mühürlenmiş), FDBMAN04 magic'i ve
  FDBLOG06 run kaynağı (manifest sağlaması yeni magic'e göre düzeltilmiş):
  yoklama ve `Database::open` `FormatTooNew`; klasördeki hiçbir dosya
  değişmedi.
- FDBLOGZZ → `Corrupt` (daha yeni sayılmaz).
- `newer_magic` sınırları: 05 ve altı değil, 06/99 evet; `+6`, ` 6` ve
  başka aile değil.

C ABI (`capi/src/tests.rs`):

- `sw_abi_version` 3, `sw_format_version` 2.
- Yoklama: boş işaretçi, geçersiz UTF-8, boş çıktı işaretçisi; klasör yok
  `SW_NOT_FOUND`; boş 0; yazıp flush sonrası 1 (oturum açıkken); kapattıktan
  sonra 1; `tick` bakımı FDBLOG05 yazınca oturum açıkken 2.
- FDBMAN04 manifest: yoklama ve açılış `SW_FORMAT_TOO_NEW`, handle 0, hata
  mesajında "newer", klasör aynı.

Takım: `cargo test --workspace --release --no-fail-fast` 374 geçti, 0 hata, 27 yok sayıldı (C ABI testleri dahil). `cargo fmt --check` ve `cargo clippy --workspace --all-targets -D warnings` temiz; `tools/native_capi` derleniyor.

## Performans

Arama, yazma ve bakım yolları değişmedi; değişen yalnız bilinmeyen magic
görüldüğünde dönen hata. Bu yüzden DLL ile yeniden ölçülmedi. Yoklamanın
kendisi ölçülmedi: manifest ve run başına 8 bayt okuma.

## C ABI durumu

ABI 3: iki yeni fonksiyon ve bir yeni durum kodu; mevcut fonksiyonların
imzası ve davranışı aynı, yalnız daha yeni bir klasör artık
`SW_REBUILD_REQUIRED` yerine `SW_FORMAT_TOO_NEW` döner. Host yolu: yoklama
`sw_tick`'e ve istatistiklere dokunmuyor; açık bir oturumun klasörü
yoklanabiliyor (testli).

## Açık kalanlar

- 0.3.1 ve 0.3.2 DLL'leri bunu bilmiyor: 0.3.1 DLL'i 0.3.2 klasörüne yine
  `SW_REBUILD_REQUIRED` döner. Host, yeniden kurmadan önce yeni bir DLL ile
  yoklamalı (README'de yazılı).
- Rust API'de yoklama var (`storage_format`); JSON Lines arayüzünde yok.
- Sürüm notu (0.3.3) henüz yazılmadı; sürüm kullanıcı kararıyla bekliyor.
