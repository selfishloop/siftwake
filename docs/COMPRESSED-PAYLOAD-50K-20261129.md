# Sıkıştırılmış kaynak yükü (A aşaması) — 50k, 29 Kasım

Tasarım: [SOURCE-FORMAT-DESIGN-20261129.md](SOURCE-FORMAT-DESIGN-20261129.md), A aşaması.
Motor: `5380776` (base) ile çalışma ağacı (OFZ1). Commit edilmedi.

## Ne değişti

- Put girdisinin yükü 128 bayt – 256 KiB arasındaysa ve LZ4 (`lz4_flex` 0.14.2,
  güvenli kodlayıcı/çözücü) onu küçültüyorsa `OFZ1` + u32 ham uzunluk + LZ4 blok
  olarak yazılır; diğerleri `OFF1` kalır. Girdi etiketi, SEG06 kaydı, MET04
  sayfaları ve mühür aynı; kaydın uzunluk ve CRC'si saklanan baytlarındır.
- Okuma: CRC saklanan baytlarda kontrol edilir, sonra açılır (`payload::inflate_into`
  sorgu başına yeniden kullanılan tamponla; `payload::inflated`). Açılan uzunluk
  başlıktaki ham uzunluğa eşit ve `OFF1` ile başlamalı, yoksa `Corrupt`.
  `payload::checked` yalnız açılmış yükü kabul ediyor: atlanan bir okuma yeri
  testte "binary header" hatası verir.
- Açan yerler: `binary_batch::decode_entry` (WAL tekrar oynatma, aşama dosyası),
  `segment::decode_payload` (tekil okuma, seçili okuma, merge), sorgu doğrulama
  (tekil ve pencereli okuma; `CheckedPage`'e açılmış bayt gider),
  `Builder::from_native` ve repack doğrulaması (`compact.rs`), yerel kontrol
  (`native_check.rs`), `payload::decode` (önbellek, WAL deltası, paged okuma).
- Pencereli okumalar birden çok kaydı tek okumada getiriyor; her kayıt tam okunup
  ayrı açılıyor. 256 KiB üstü belgeler ham kaldığı için büyük belge yolları aynı.

## Testler

- Yeni `engine::compressed_tests`: her yazma yolu (commit, akışlı WAL katmanı +
  flush, merge, bakım, Strict açılış) belgeleri aynen döndürüyor; kelime/önek/alt
  dize sayfaları modelle aynı; merge sonrası sıkıştırılmış yükler sıkıştırılmış
  kalıyor; LZ4 bloğunda bir bayt değişince o belge `Corrupt`, diğerleri sağlam,
  arama `Corrupt`, Strict açılış `Corrupt`; başlık bozulmaları (kısa/uzun/aralık
  dışı ham uzunluk, kesik blok, yalnız başlık) `Corrupt`; kısa, sıkışmayan ve
  256 KiB üstü yük OFF1 ile bayt bayt aynı; sözlük yazımında öldürülen commit
  hep-ya-hiç (Strict açılış, bakım sonrası aynı).
- Yük boyuna dayanan 8 eski test ("payload " tekrarı LZ4 ile ~%95 küçülüyordu)
  sıkışmayan dolgu metniyle (`reclaim::tests::filler`) yeniden yazıldı.
- Tam paket (21 test ikilisi) geçti; `cargo fmt --check`, `cargo clippy
  --all-targets -- -D warnings` temiz. Bir kez tam lib koşusunda
  `default_write_schedules_revision_and_never_joins_a_paused_worker` yük altında
  10 s zaman aşımına düştü; tek başına 3/3 ve tam pakette geçti.

## Ölçüm

Corpus `trwiki-100k-cap200k` ilk 50.000 belge (`881756DA…CF12`), özgün gövdeler,
500 belgelik commit; seed + bakım, doğrulama (bütün belgeler bağımsız modele
karşı), 41 sorgu önek/kelime (6 örnek) ve alt dize (1 örnek) matrisi, sıcak
cache. İki tur, sıra her turda ters. Komut: `compressed-payload-20261129/run.ps1`,
özet: `summary.mjs`. Aynı oturum (2. koşu, 4 kol):

| | base | OFZ1 güvenli | OFZ1 unsafe çözücü | Tantivy |
| --- | --- | --- | --- | --- |
| Disk | 229,7 MB | **169,6 MB** | 169,6 MB | 128,4 MB |
| ↳ kaynak `.fdb` | 171,3 | 116,2 | 116,2 | store 99,9 |
| Yükleme + bakım | 12,33 / 12,41 s | 14,51 / 14,46 s | 14,38 / 14,33 s | 10,33 / 10,33 s |
| ↳ ön plan yazma | 8,41 / 8,51 s | 9,33 / 9,22 s | 9,21 / 9,22 s | 10,26 / 10,25 s |
| ↳ gram dosyaları | 0,89 s | 1,16–1,17 s | 1,14–1,17 s | — |
| Tepe private commit | 22,6–22,8 MiB | 22,8–23,6 MiB | 23,0–25,3 MiB | 42,3–44,7 MiB |
| Önek ilk sayfa (41 toplam) | 23,1–23,2 ms | 27,1–27,3 ms | 26,6 ms | 34,9–35,1 ms |
| Önek tam sayım | 26,0 ms | 29,8 ms | 29,3–29,4 ms | 38,4–38,6 ms |
| Kelime ilk sayfa | 19,4–19,5 ms | 23,5–24,2 ms | 22,8–23,0 ms | 29,1–29,2 ms |
| Kelime tam sayım | 19,8–20,3 ms | 24,2–24,6 ms | 23,8 ms | 32,1–32,3 ms |
| Alt dize ilk sayfa | 121–126 ms | 190–199 ms | 185–193 ms | — |
| Alt dize tam sayım | 1.142–1.146 ms | 1.013–1.034 ms | 992–996 ms | — |

1. koşu (3 kol, `run1-safe/`) aynı yönde: base 12,26–12,78 s, OFZ1 14,57–15,08 s,
Tantivy 10,56–10,69 s; önek ilk sayfa 22,9–23,0 / 27,3–28,4 / 35,3–35,9 ms.

- **Disk −%26** (229,7 → 169,6 MB); Tantivy farkı 101 → 41 MB. Gram ve sözlük
  dosyaları da küçüldü (14,1 → 11,9, 33,4 → 31,1 MB): bunlar sıkıştırılmıyor, fark
  muhtemelen merge zamanlamasının değişmesi (run sayısı aynı, 3); ölçülmedi.
- **Yazma yavaşladı:** yükleme + bakım +2,1 s (+%17), ön plan +0,8 s. Bugün bir
  belge commit'te iki kez sıkıştırılıyor (aşama dosyası, sonra `.fdb`, arada
  açılıyor) ve her merge'de açılıp yeniden sıkıştırılıyor. B (merge'de ham kopya)
  ve C (tek yazım) bu işi kaldırıyor; kaç saniyesinin geri geleceği ölçülmedi.
- **Arama yavaşladı ama Tantivy önünde:** önek ilk sayfa +%17, kelime +%21
  (beklenen +~3 ms'ye karşı +4 ms). Alt dize ilk sayfa +%55 (belge doğrulama
  ağırlıklı), alt dize tam sayım −%11 (daha az okuma).
- **unsafe çözücü** (`checked-decode`, güvenli yol kapalı) yalnız %1–3 hızlı;
  güvenli çözücüde kalındı. Not: bu düzenekte Tantivy de aynı `lz4_flex`'i
  kullanıyor; 1. koşuda özellik birleşimi yüzünden güvenli, 2. koşuda unsafe
  yolla (Tantivy'nin kendi varsayılanı) çalıştı.
- RAM: tepe aynı (sorgu başına tek açma tamponu, ≤256 KiB).

Ölçülmeyenler: soğuk cache (sıkıştırma disk okumasını azaltır, açma CPU ekler),
eşzamanlı yük, büyük belge matrisi (256 KiB üstü ham, yol değişmedi), açılış →
ilk sonuç, 41 sorgu dışı sorgu tipleri.

## Sırada

- B: merge'de saklanan baytları çözmeden kopyalamak ve kayıtları yazarken
  toplamak — merge'deki açma/sıkıştırmayı ve kaynağı geri okumayı kaldırır.
- Commit'te aşama dosyasındaki sıkıştırılmış baytları `.fdb`'ye doğrudan
  kopyalamak (C'den önce yapılabilir mi, ayrıca bakılacak).
- Sorgu doğrulamada sık terimlerde belge açmayı azaltmak (alt dize +%55).
