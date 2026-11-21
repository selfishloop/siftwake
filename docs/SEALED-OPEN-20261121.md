# Mühürlü açılış — 50k

**Güncelleme, aynı gün — kullanıcı kararı:** mühürlü açılış varsayılan oldu.
`Database::open` ve `open_with_options` mühürlü açılıyor. Strict açılış
`Database::open_strict` / `open_strict_with_options` ve CLI `--strict` ile
duruyor. `experimental-sealed-open` varsayılan özelliklere eklendi.
`--no-default-features --features bounded-engine` derlemesinde `open` strict
kalır. Varsayılan açılış, kaynağı tam doğrulamadığı için eski nesilleri
geri kazanmaz. Bunu sonraki yayın veya strict açılış yapar.

Varsayılana geçerken güncellenen testler:

- Strict sözleşmesini test eden yerler `open_strict` kullanıyor: strict açılış
  testleri, bozuk kaynakla reclaim yasağı, reclaim yeniden deneme, kaynaktan
  indeks onarımı.
- Yeni test: mühürler varken bozuk kaynakla varsayılan açılış hiçbir dosya
  silmiyor.
- Test yardımcıları `.seal.idx`'i kaynak indeks sanmıyor.

Paketler, geçti / kaldı / ignored:

- varsayılan (mühürlü): **246 / 0 / 17**
- sıralama: **261 / 1 / 20**. Kalan tek test zamanlamaya duyarlı
  `local_worker_pause_…`; tek başına 3/3 geçti.
- strict-only (`--no-default-features --features bounded-engine`):
  **240 / 0 / 16**

Clippy beş profilde temiz. C ABI derleniyor.

21 Kasım. Yeni opt-in özellik `experimental-sealed-open`, yeni API
`Database::open_sealed`. Varsayılan `Database::open` (strict) değişmedi.
Kullanıcı kararı: tembel blok doğrulaması. Okunmayan bölgedeki bozulma,
oraya ulaşan okumada bildirilir.

## Sonuç

Sıcak OS cache. Her açılış ayrı süreçte. Sorgu `olduğu`,
`search_first_hybrid`, ilk 50. Sıra: 1 strict ısınma, 1 ilk mühürlü açılış,
sonra 6 çift strict/sealed (ABBA). Değerler medyan ve [min–maks].

| Slot | Mod | Açılış | İlk sayfa | Açılış + ilk sayfa |
| --- | --- | ---: | ---: | ---: |
| 3 run, 50k | strict | 190,2 [188,6–195,7] ms | 2,1 ms | 192,3 ms |
| 3 run, 50k | **mühürlü** | **40,2** [39,6–45,0] ms | 3,0 ms | **43,3 ms** (4,4×) |
| 39 run, 50k | strict | 442,7 [440,0–453,8] ms | 7,9 ms | 450,7 ms |
| 39 run, 50k | **mühürlü** | **176,3** [175,8–183,1] ms | 13,0 ms | **189,5 ms** (2,4×) |

- İlk 50 sonuç kimlikleri iki modda aynı (aynı özet).
- İlk sayfa 1–5 ms yavaşladı. Blok ve sayfa kontrolleri artık sorguda yapılıyor.
- **İlk mühürlü açılış**, yani mühür yoksa: 3 run 315,8 ms, 39 run 950,4 ms.
  Bu açılış strict yapılır, ardından VFY01 tablosu ve mühürler yazılır.
- Mühür diski: 3 run 0,53 MB, 39 run 3,42 MB. VFY01 tablosu 2–5 KB.
- Ölçümden sonra yeni dosyalar silindi. Slot envanteri başlangıçla bayt bayt
  aynı. Mevcut hiçbir dosya değişmedi.

[Ham sonuçlar 3 run](benchmarks/sealed-open-20261121/ranking-3run.jsonl) ·
[39 run](benchmarks/sealed-open-20261121/fdb-39run.jsonl) ·
[Envanter](benchmarks/sealed-open-20261121/inventory.jsonl) ·
[Script](benchmarks/sealed-open-20261121/run.ps1)

## Nasıl çalışıyor

Doğrulanmış bir strict açılıştan sonra her run için `run-….seal.idx`
(SWSEAL01, sürüm 1) yazılır. Mühür, strict açılışın SEG05 dizinini
ayrıştırıp MET04 ile kayıt kayıt karşılaştırarak ürettiği bellek içi durumu
tutar:

- terim sayfası sınırları ve sayfa checksum'ları;
- koleksiyonlar ve bloom;
- küçük posting tablosu;
- kapsama özeti;
- silinmiş slot bitmap'i ve son anahtar;
- canlı kayıt ve posting sayısı.

Mühür indeks boyutuna, tam footer CRC'sine, sequence'e ve kaynak (end, CRC)
bağlamasına bağlıdır. Dosyanın tamamı CRC'lidir ve geçici adla yazılıp
rename edilir.

Mühürlü açılışta yapılanlar:

- **Kaynak:** yalnız uzunluk, native magic ve manifest kimliği (anahtar
  sayısı, sequence).
- **İndeks:** başlık, footer, bağlama ve dizinin ilk bloğu kontrol edilir.
  Diğer bloklar okundukça VFY01 tablosuyla doğrulanır (256 KiB blok).
- **MET04:** kendi dosya CRC'si ve bağlaması (`Validator::open`).
- **Terim sayfaları:** her sayfa okunurken mühürdeki checksum'la doğrulanır.
- **Belge:** her payload okunurken kayıt checksum'u ve kimliği doğrulanır.

Mühür eksik, bozuk, bayat, başka run'a ait veya bilinmeyen sürümdeyse ya da
VFY01 yoksa o run strict açılır ve mühürü yeniden yazılır. `open_sealed` eski
nesilleri geri kazanmaz (reclaim). Bunu strict açılış yapar. Geçici mühür
dosyalarını açılış yine toplar. `.fdb` ve `.ready` kaynak olarak kalır; mühür
türetilmiş cache'tir.

[Biçim](../src/segment/seal.rs) · [Motor](../src/engine.rs)

## Sözleşme farkı

| | strict | mühürlü |
| --- | --- | --- |
| Kaynak CRC / native kontrol | açılışta, tam | yok. Payload okundukça kayıt checksum'u |
| İndeks CRC | açılışta, tam | blok okundukça (VFY01) |
| Dizin ↔ MET04 karşılaştırması | her açılışta | mühürü yazan strict açılışta bir kez |
| Bozuk kaynakta açılış | `Corrupt` | başarılı; bozuk belgeyi okuyan çağrı `Corrupt` |

## Testler

Yeni testler `engine::sealed_tests` altında (6 test + 1 çocuk süreç):

- **Eşitlik.** Overwrite ve silme içeren üç run. Strict, ilk mühürlü
  (fallback) ve ikinci mühürlü açılış aynı `get` ve arama sonuçlarını veriyor.
  Strict açılış mühür yazmıyor. İkinci açılışta tüm run'lar mühürden açılıyor.
  Mühürlü açılıştan sonraki yazma ve yeniden açılış da eşit.
- **Kaynak bozulması.** Belge metninde bir bayt bozuldu. Mühürlü açılış
  başarılı. O belgenin `get` ve araması `Corrupt` veriyor, diğer belgeler
  doğru okunuyor. Strict açılış `Corrupt` veriyor.
- **İndeks bloğu bozulması.** Çok bloklu indekste bozulma açılışta
  görülmüyor. Bloğa ulaşan sorgular `Corrupt` veriyor, hiçbiri yanlış sonuç
  vermiyor. Strict açılış indeksi kaynaktan yeniden kuruyor. Yeniden kurulan
  indeks bayt bayt aynı, bu yüzden mühür hâlâ geçerli.
- **Fallback.** Bozuk gövde, kesik, boş, bilinmeyen sürüm (CRC geçerli),
  başka run'ın mühürü, eksik mühür, eksik VFY01: yalnız ilgili run strict
  açılıyor, sonuçlar aynı, mühür yeniden yazılıyor.
- **Süreç öldürme.** Mühür yazımında süreç öldürüldü. Mühür oluşmadı, geçici
  dosya kaldı. Strict açılış geçici dosyayı topluyor, sonraki mühürlü açılış
  çalışıyor.
- **Reclaim.** Compaction sonrası merge girdilerinin mühürleri siliniyor,
  sahipsiz mühür kalmıyor.

Paketler, geçti / kaldı / ignored:

- varsayılan: **240 / 0 / 16**
- mühürlü: **246 / 0 / 17**
- mühürlü + sıralama: **262 / 0 / 20**

`cargo fmt --check` geçti. Clippy `-D warnings`: varsayılan, sözlük,
sıralama, mühürlü, mühürlü + sıralama, `diagnostic-timing` ve
`diagnostic-timing` + mühürlü profillerinde geçti.
[Loglar](benchmarks/sealed-open-20261121/)

## Ölçüm sınırları ve açık işler

- Yalnız sıcak cache. Gerçek soğuk açılış ölçülmedi.
- Mühürlü açılışta 39 run için kalan 176 ms ayrıştırılmadı. Adaylar:
  - aktif WAL replay (strict profilde 66 ms);
  - run başına MET04 dosya CRC'si;
  - mühür JSON çözümü.
- Mühürler yalnız strict fallback'te yazılıyor. Ingest ve merge sonrası yeni
  run'lar ilk mühürlü açılışta strict maliyet ödüyor (39 run'da 950 ms).
  Mühürü bakımda (türetilmiş önbellekler gibi) üretmek açık.
- RAM ölçülmedi.
- 4R eşzamanlı okuma ölçülmedi.
- Bozuk kaynağın açılışta fark edilmemesi sözleşme gereği. Tam doğrulama
  isteyen çağıran strict açılışı kullanmalı.
