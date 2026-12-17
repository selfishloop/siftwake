# Eşzamanlı yük, C ABI, 50k — 17 Aralık 2026

Okuyucular bir yazar ve onun `sw_content_tick` çağrıları sürerken ne kadar
yavaşlıyor; yavaşlama kilitten mi, bakım durumundan mı geliyor. İki motor
düzeltmesi ve ölçümleri.

## Koşullar

- Corpus: `trwiki-100k-cap200k` ilk 50.000 belge, orijinal gövdeler
  (`FDB_BENCH_ORIGINAL_BODIES=1`), katalog `trwiki-cap200k-20261029-v3`.
- Yol: yalnız C ABI DLL (`tools/native_capi`, `concurrent <okuyucu> 20 <yazar>`),
  Windows, sıcak cache. Her koşu `data/benchmark-work/fdb/large-comparison`
  slotunu sıfırlayıp DLL ile yüklüyor (`sw_tick` IDLE olana kadar), oracle ile
  doğruluyor. Veritabanı kopyası tutulmadı.
- Sorgular: 6 grup (önek/alt dize/kelime × ID/mtime azalan), her cevap oracle
  ile kontrol edildi (hatalı cevap koşuyu durdurur; hiç durmadı).
- Yazar: var olan belgeleri aynı metin ve mtime ile yeniden yazıyor (cevaplar
  sabit kalır), 100 belgelik paketler, her paketten sonra `tick(50)`.
  - tempolu: 200 ms'de bir paket (~500 belge/s);
  - stres: durmadan (~1.800–2.400 belge/s).
- Fazlar (her biri 20 s): boşta → yazarken → **kirli** (yazar durdu, tick yok)
  → bakım (tick IDLE olana kadar) → sonra.
- RAM: örneklenen faz tepesi private commit (harness dahil süreç), toplam
  süreç belleği değil.

## Bulgu 1 — yazarken alt dize ve mtime yavaşlığı: koşular önbelleksiz kalıyordu

Kilit değil: kirli fazda (yazar yok, kilit yok) yavaşlık sürüyor. Süreç içi
probe (13 koşu): alt dize/ID tur başına 454 ms (temiz 32 ms), bunun 426 ms'si
gram listesi olmayan koşularda kelime metni taraması (`scan_containing`).
11 yeni koşunun hiçbirinde gram listesi ve mtime sıra önbelleği yoktu.

Sebep: `maintenance_tick` türetilmiş önbellekleri (gram listesi, mtime sırası)
yalnız hiçbir merge/revizyon işi yokken başlatıyordu. Sürekli yazmada commit
koşu sayısı 4'ü geçince merge başlattığı için neredeyse her zaman bir iş
vardı; önbellekler hiç kurulmuyordu.

Düzeltme (`src/engine.rs`, `src/engine/derived.rs`): merge ya da revizyon
kendi thread'inde sürerken, işin girdisi olmayan koşuların önbellekleri yanında
kuruluyor (girdiler zaten değiştirilecek). Test:
`tick_builds_caches_beside_a_running_merge` (merge duraklatılmışken yeni koşu
önbellek alıyor, girdilere dokunulmuyor; düzeltmesiz düşüyor).

## Bulgu 2 — kirli fazda her sorgu ~23 ms: revizyon çıktısı sözlüksüzdü

20 s'lik tempolu koşularda kirli fazda kelime/ID dahil her sorgu 23–27 ms
(boşta 0,08 ms). Eski DLL'de 3/3, ilk düzeltmeyle 2/3 tekrarlandı; 10 s'lik
fazlarda çıkmadı.

Ölçüm adımları:

- snapshot alma (toplam ~0,4 ms), maske cache'i (0 ıska), light/shadow
  katmanı (0 satır) — elendi;
- okuyucu thread'inin CPU'su duvar süresine eşit → bekleme değil hesap;
- okuyucu thread'inden yığın örnekleri (DLL map dosyasıyla): kirli fazda
  zamanın %82'si `Verifier::one` → `binary_exact_matches` → `fold_into`
  (boşta %30): adaylar gövdeleri açılarak doğrulanıyor;
- sayaçlar: kirli fazda arama başına 2.087 aday doğrulanıyor (boşta 47),
  isabet %12 (boşta %78); %97'si 1–20 bin kayıtlık koşulardan; bu koşuların
  doğrulayıcılarının %73'ünde kelime sözlüğü yok.

Sebep: arka plan revizyonu (ölü kayıtları atıp koşuyu yeniden yazan iş)
çıktısını kelime sözlüğü olmadan yayınlıyordu (`revisions::rewrite`); merge de
"bir girdi sözlüksüzse çıktı da sözlüksüz" kuralıyla bunu sonraki koşulara
taşıyordu. Sözlüğü sonradan bakım belgelerden kuruyor; tick gelmeyen her an
(ve düzeltme 1'den önce yazma süresince) sözlüksüz koşu her sorguda trigram
adaylarını gövdeden doğruluyor.

Düzeltme (`src/engine/revisions.rs`, `src/engine/background_revision.rs`):
revizyon çıktısının sözlüğü, merge'ün yaptığı gibi girdinin sözlüğünden slot
eşlemesiyle yazılıyor (`write_merged_words`; belge okunmaz). Üç yol: tempolu
ve tempo-sız iş, `poll_maintenance`'ın (C ABI tick) zamanladığı arka plan
revizyonu. Gram listelerini yine bakım ekliyor. Türetilmiş önbellekler
kapalıyken (`derived.disabled`) yazılmıyor.

Testler:

- `rewrite_output_keeps_a_word_dictionary` (motor): üç yolda çıktı sözlüklü,
  slot sayısı doğru, kelime sayıları kesin, yeniden açılışta bağlı;
  düzeltmesiz düşüyor.
- `revision_output_keeps_a_word_dictionary` (C ABI): ABI handle'ında yazma +
  revizyon; `prepare_word_indexes` raporunda her koşu bağlı, belgeden sözlük
  kurulmuyor, ABI kelime araması kesin. Düzeltme kapatılınca düşüyor
  (`runs: 2, attached: 1`, 1.000 belge yeniden kuruluyor).

Ölçüm, 20 s tempolu, 1 okuyucu, kirli faz (iki koşu, yeni DLL):

| | önce | sonra |
| --- | ---: | ---: |
| kelime/ID p50 | 23,5–26,6 ms | 0,14–0,15 ms |
| sorgu/s | ~44 | 164–198 |
| alt dize/ID p50 | 27–28 ms | 9,4–11,5 ms |

Kirli fazda kalan alt dize süresi bilinen gram'sız alt dize açığı: merge ve
revizyon sözlüğü gram listesi olmadan yazıyor, bakım tick'le ekliyor.

## ABBA: eski (HEAD `1af636f`) ↔ iki düzeltme

Sıra eski, yeni, yeni, eski; her blokta 4 yapılandırma (1/4 okuyucu ×
tempolu/stres), 20 s fazlar. Değerler "eski a / b → yeni a / b". Tam tablolar
(grup bazında p50/p95 dahil): [compare.md](benchmarks/concurrent-50k-20261216/final/compare.md),
loglar `benchmarks/concurrent-50k-20261216/final/`. DLL SHA-256: eski
`940BB047…` (HEAD), yeni `AF2747E1…`; bench `9AA08514…`; 16 mantıksal çekirdek.

Okuma, sorgu/s ve tüm sorguların p50 / p95'i:

| Yapılandırma, faz | sorgu/s | p50 ms | p95 ms |
| --- | --- | --- | --- |
| 1 okuyucu, tempolu, yazarken | 328 / 327 → 354 / 351 | 0,42 → 0,39 | 12,9 → 12,4–12,5 |
| 1 okuyucu, tempolu, kirli | 44 / 44 → 171 / 168 | 24,7 → 0,53 | 36,5 → 22 |
| 4 okuyucu, tempolu, kirli | 177 / 175 → 649 / 648 | 25,3 → 0,60 | 38 → 23 |
| 1 okuyucu, stres, yazarken | 107 / 111 → 206 / 187 | 0,85–0,87 → 0,91–0,92 | 42–43 → 19–21 |
| 4 okuyucu, stres, yazarken | 424 / 433 → 724 / 743 | 1,07 → 1,17–1,20 | 41–43 → 21 |
| 1 okuyucu, stres, kirli | 81 / 74 → 200 / 144 | 0,69–0,70 → 0,68–0,72 | 53–59 → 16–27 |
| 4 okuyucu, stres, kirli | 315 / 320 → 637 / 686 | 0,72 → 0,73–0,74 | 54–55 → 22 |

Boşta ve "sonra" fazları her yapılandırmada aynı (±%2).

Gruplar:

- Stres yazarken alt dize/ID p50 20–22 → 9–10 ms, p95 56–60 → 21–23 ms.
- Tempolu kirli fazda kelime/ID 23,7 → 0,15 ms, önek/ID 23,3 → 0,25 ms,
  alt dize/ID 27,6 → 11,5 ms.
- Stres kirli fazda kelime ve önek zaten hızlıydı (revizyon çıktısı bu
  koşularda sözlüklü bir merge'e girmişti), alt dize 29–32 → 8–15 ms.

Yazar ve bakım:

| Yapılandırma | belge/s | commit p50 ms | commit p95 ms | tick p95 ms | bakım (yazmadan sonra) ms |
| --- | --- | --- | --- | --- | --- |
| 1 okuyucu, tempolu | 500 → 500 | 31–33 → 32 | 47–48 → 47–48 | 0,6 → 0,6–1,1 | 1.517 / 1.518 → 1.049 / 1.045 |
| 4 okuyucu, tempolu | 500 → 500 | 35–36 → 34–36 | 52–59 → 51–55 | 0,6–0,7 → 0,7–0,8 | 1.526 / 1.524 → 1.239 / 1.242 |
| 1 okuyucu, stres | 2.267 / 2.474 → 2.416 / 2.345 | 33–35 → 34–35 | 58–78 → 57–70 | 8,5–9,3 → 8,8–8,9 | 838 / 893 → 691 / 1.278 |
| 4 okuyucu, stres | 2.190 / 2.246 → 1.954 / 2.032 | 38–39 → 43 | 56–62 → 61–76 | 10,1–10,6 → 9,4–10,0 | 911 / 1.979 → 1.211 / 1.399 |

Bedeller:

- Yazarken private commit tepesi +3–10 MiB: 1 okuyucu stres 53,6–56,2 →
  63,0–63,9; 4 okuyucu stres 70,2–71,8 → 73,6–74,0; tempolu 47,8–48,3 →
  50,9–52,9. Kaynak: merge yanında kurulan önbellek işi. Sonra fazında
  +0–6 MiB.
- 4 okuyucu + stres yazarken commit p50 +%12, belge/s −%10. Okuma iki kat
  arttığı için CPU paylaşımı; 1 okuyucuda görülmedi.

## C ABI durumu

- ABI yüzeyi, başlık ve `sw_abi_version` (3) değişmedi; disk biçimi değişmedi
  (sözlük dosyası türetilmiş cache, biçimi aynı).
- Host yolu: `sw_content_tick` → `poll_maintenance` → `maintenance_tick`
  değişikliği (önbellekler merge yanında) ve arka plan revizyonu bu yolda;
  ikisi de testli.
- C ABI testi eklendi; tüm testler 377 geçti, 0 hata. Ölçümler DLL üzerinden.

## Ölçülmeyenler

- Kirli fazdaki gram'sız alt dize (9–12 ms) bu işte kapatılmadı.
- Okuyucu sayısı 1 ve 4; 8+ okuyucu, tek çekirdek, yüklü makine ölçülmedi.
- Soğuk cache, Linux, 50k üstü, büyük belgeli yazar ölçülmedi.
- Yazar yalnız var olan belgeleri yeniden yazıyor; ekleme/silme karışımı yok.
- Rust API'de hiç tick çağırmayan kullanıcılar `maintain_idle`'a kadar
  türetilmiş önbellek almıyor (değişmedi).
