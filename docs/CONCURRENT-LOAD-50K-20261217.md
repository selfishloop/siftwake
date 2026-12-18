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

İki düzeltme commit edildi: `45b5405` (motor), `820f9b6` (bench araçları).

## Bulgu 3 — yazarken alt dize 5–12 ms: merge çıktısı gram listesizdi

Geçici sayaçla (`plan_for`, tempolu yazar, 1 okuyucu): kirli fazda gram
listesi olmayan koşuda alt dize planı çağrı başına 1,17–1,29 ms (ortalama
51 bin kelimelik tarama, `scan_containing`), sorgu başına ~7 çağrı ≈ 9 ms;
ölçülen alt dize p50 7,9–8,8 ms. Gram listeli 490 bin kelimelik koşuda aynı
plan ~30 µs. Merge ve revizyon sözlüğü girdilerden eşliyor ama gram listesini
bakıma bırakıyordu; sürekli yazmada küçük koşular bakım onları kurmadan
yeniden merge'e giriyordu, tick gelmezse hiç kurulmuyordu.

**İlk deneme (sözlükle aynı dosyada gram listesi, sırayla) yazarı yavaşlattı**
(`benchmarks/concurrent-50k-20261216/grams/compare.md`): alt dize 5–12 → 0,7–2,2
ms, ama stres yazarda belge/s −%31–33, commit p95 49–76 → 158–179 ms. Okuyucusuz
ölçüm (stres yazar, 20 s) nedeni gösterdi: koşu sayısı `PENDING_RUN_LIMIT`
(20) sınırında; merge başına +~60 ms (35 bin kelimede gram listesi 45 ms, iki
spill) commit'in merge beklemesini 12 → 148 kez, 1,9 → 7,1 s'ye çıkardı.

**Düzeltme:**

- Gram listeleri ayrı gram dosyasında (`grams.idx`, bakımın kurduğu biçim, yeni
  biçim yok); sözlük kayıtları yazılırken aynı geçişte toplanıyor
  (`GramCollector`), sözlük ikinci kez okunmuyor.
- 100 bin kelimeye kadar sözlükler gram listelerini bellekte kuruyor: gram
  numarası + tek düz oluşum dizisi (sayım/önek toplamı), gram başına tahsis ve
  kelime başına sıralama yok. Bayt bayt spill yolunun aynısı (testli). 35 bin
  kelimede toplama 25 → ~10 ms. İlk hash denemesi sıfır dolgulu kısa gramları
  aynı kovaya düşürüp yavaşlattı; son karıştırma adımı eklendi.
- Merge'de sözlük ve gram listeleri yalnız merge haritalarına bağlı: haritalar
  çıkınca ayrı thread'de, payload kopyası ve indeksle paralel yazılıyor; gram
  toplama da kelime yazıcısından paketlerle beslenen üçüncü bir thread'de.
  Başlıklar (koşu bağlaması) en sonda. 400 belgelik merge: ana yol ~19 ms,
  kelime thread'i 22 ms, bekleme 5–10 ms, başlıklar ~2,5 ms.
- Revizyon aynı fonksiyonu sırayla kullanıyor (arka planda, seyrek).
- Commit koşuları gram listesini hâlâ bakımdan alıyor (aşağıda açık).

Okuyucusuz stres yazar, 20 s, aynı makine: belge/s 2.107–2.180 → 2.135 (ilk
deneme 1.700), merge beklemesi 12 → 14 kez (ilk deneme 148), commit p95 57–74 →
64 ms.

### ABBA: `820f9b6` ↔ gram listeli merge

`benchmarks/concurrent-50k-20261216/grams2/compare.md`; DLL eski `FB2FDB61…`,
yeni `2C0E9114…`, bench `9AA08514…`; sıra eski-a, yeni-a, yeni-b, eski-b; her
blokta 1 ve 4 okuyucu × tempolu/stres, 20 s fazlar. Bu oturumda makine öncekinden
yüklüydü (boşta 1 okuyucu 2.400 sorgu/s, öncekinde 2.700); iki taraf aynı
koşulda.

| Durum | Eski a / b | Yeni a / b |
| --- | --- | --- |
| Tempolu yazarken alt dize/ID p50 (1 okuyucu) | 5,9 / 5,9 ms | 1,20 / 1,17 ms |
| Tempolu kirli fazda alt dize/ID p50 (1 okuyucu) | 12,4 / 12,1 ms | 0,80 / 0,81 ms |
| Stres yazarken alt dize/ID p50 (1 okuyucu) | 9,7 / 12,6 ms | 2,9 / 2,7 ms |
| Tempolu yazarken sorgu/s (1 / 4 okuyucu) | 295 / 932 | 528 / 1.444 |
| Tempolu kirli fazda sorgu/s (1 / 4 okuyucu) | 153 / 501 | 434 / 1.479–2.500 |
| Stres yazarken sorgu/s (1 / 4 okuyucu) | 188 / 742 | 279 / 1.067 |
| Stres yazarken tüm sorgu p95 (1 okuyucu) | 20,8 / 26,1 ms | 16,4 / 16,2 ms |
| Boşta ve bakım sonrası | — | değişmedi (gürültü içinde) |

Yazar tarafı:

| Durum | Eski a / b | Yeni a / b |
| --- | --- | --- |
| Stres, 1 okuyucu: belge/s | 2.063 / 2.097 | 2.011 / 2.002 (−%3,5) |
| Stres, 4 okuyucu: belge/s | 1.809 / 1.818 | 1.488 / 1.491 (−%18) |
| Stres, 4 okuyucu: commit p50 | 47 ms | 60–62 ms |
| Tempolu, 4 okuyucu: commit p50 | 36–38 ms | 47–48 ms |
| Tempolu, 4 okuyucu: tick p95 | 0,8–0,9 ms | 12,8 ms |
| Yazarken RAM tepesi | 51–74 MiB | 56–76 MiB (+1–7) |

4 okuyucuda kalan yazar kaybı gram işinin CPU'su gibi görünmüyor: süreç 16
mantıksal çekirdekte ~5 çekirdek kullanıyor, okuyucusuz yazar eski hızında, ve
4 okuyucunun CPU süresi yeni tarafta daha düşük (stres 74,5 → 65 s / 80 s):
okuyucular bir şey bekliyor. Okuyucular daha sık sorgu bitirip daha sık
snapshot/kilit aldığı için yazarla kilit çekişmesi en olası açıklama;
**ölçülmedi, tahmin**. Tempolu 4 okuyucudaki tick p95 12,8 ms de aynı soruda.

Gram listeli merge commit edildi: `edf633c`.

## Bulgu 4 — 4 okuyucuda yazar kaybı: ortak sayfa önbelleği kilidi

Geçici yığın örnekleyiciyle (bench'te 1 ms'de bir, bir okuyucu ve yazar
thread'i; 4 okuyucu, stres yazar, yazma fazı): yazarın %27'si ve okuyucunun
%28'i `paged::Cache` kilidinde bekliyordu. Bu süreç genelinde tek, 256 KiB'lık
sayfa önbelleği (`records04.idx` sayfaları). Kilit, aramayla birlikte
önbellekte olmayan sayfanın disk okumasını, checksum'ını ve çözülmesini de
kapsıyordu. Yazar onu snapshot maskelerinde (`refresh_snapshots` →
`DiskIndex::find`), okuyucular belge okurken (`PagedRecords::record`)
alıyor. Alt dize hızlanınca okuyucular kilide daha sık girdi; kayıp bu yüzden
gram işinden sonra göründü.

**Düzeltme:** kilit altında yalnız arama, sıra güncellemesi ve ekleme kaldı.
Sayfalar `Arc` ile paylaşılıyor; okuma, checksum ve çözme kilitsiz. Önbellek
yine 256 KiB'ı aşmıyor; çıkarılmış ama hâlâ okunan sayfalar thread başına en
fazla bir sayfa. Aynı sayfayı iki thread aynı anda okursa biri önbelleğe
giriyor (testli). Düzeltmeden sonra örnekleyicide kilit yazarda görünmüyor,
okuyucuda %3,3.

### ABBA: `edf633c` ↔ sayfa önbelleği

`benchmarks/concurrent-50k-20261216/pagecache2/compare.md` (ilk hâl:
`pagecache/`); DLL eski `2C0E9114…`, yeni `CC6E9CE2…`, bench `9AA08514…`.

| Durum (4 okuyucu) | Eski a / b | Yeni a / b |
| --- | --- | --- |
| Stres yazar belge/s | 1.453 / 1.470 | 2.032 / 1.972 |
| Stres commit p50 / p95 | 62 / 87–92 ms | 41 / 63–68 ms |
| Tempolu tick p95 | 4,2 / 17,0 ms | 1,2 / 1,7 ms |
| Tempolu yazarken sorgu/s | 1.442 / 1.424 | 1.902 / 1.868 |
| Boşta sorgu/s | 5.753 / 5.694 | 7.117 / 7.023 |
| Bakım sonrası sorgu/s | 5.433 / 5.455 | 6.535 / 6.545 |

Stres yazar `820f9b6`'daki 1.813 belge/s'in de üstünde. 1 okuyucuda stres yazar
belge/s 1.980–2.046 → 2.104–2.160; boşta ve bakım sonrası sorgu/s %0–3 düşük
(yeni-b tempolu blokta boşta dahil −%20, veritabanı durumu aynıyken: makine
gürültüsü, öteki üç blokta yok).

**Kirli faz (4 okuyucu, tick yok) düşük görünüyor, okuma yolundan değil:**
sorgu/s 1.208–1.483 → 1.295–1.319, mtime sıralı p95 13,5 → 16,5 ms. Okuyucu
CPU'su iki tarafta da tam (78–79 s / 80 s). Kirli faz başında klasör listesi:
eskide yazma bittiğinde 3,4 MB'lık koşunun `order.idx`'i (18.924 B) kurulmuştu,
yenide aynı büyüklükteki koşu daha yeni bir merge'den çıkmış ve sırası yok; disk
farkı her iki blokta bu 17,7 KB. Örneklemede lz4 payı %7 → %13. Yazma ilerleyişi
değişince, yazar durduğunda hangi önbelleğin hazır olduğu değişiyor.

## Bulgu 5 — commit'te dosya açma: Defender her açılışta tarıyor

Sayfa önbelleği düzeltmesinden sonra örneklemede (4 okuyucu, stres yazar)
yazarın %31,9'u `File::open` içindeydi. Bu makinede Windows Defender gerçek
zamanlı koruması açık; ölçüm (node, D: ve C:): boş olmayan bir dosyayı açmak
boyuttan bağımsız ~0,55 ms, yeni yazılmışsa ~0,9–1 ms (16 bayt dahil); boş
dosya ~0,1 ms, olmayan dosya ~0,15 ms, `stat` ~0,04 ms, `ReOpenFile` yeni
yazılmış dosyada ~7 ms. Commit az önce yazdığı dosyaları yoldan yeniden
açıyordu.

| Açılış (örnekleme payı) | Değişiklik |
| --- | --- |
| Yeni koşunun `.idx` başlığı (~%9'un bir kısmı) | Builder'ın kendi tutamacından okunuyor (`header_binding`) |
| `words.idx` (%2,4) | Yazıcı tutamacıyla yükleniyor (`finish_loaded`, `WordIndex::from_file`) |
| Olmayan gram ve sıra dosyası (%0,4) | Yeni yazılan koşu için aranmıyor (sözlük takılıysa gram dosyası da) |
| Snapshot'ın yeni WAL'ı açması (%6,6) | Okuma tutamacı WAL oluşturulurken, dosya boşken açılıyor |
| `.fdb` kilidi (%3,9) | Yine yoldan açılıyor (yazma haklı tutamaç kilit olamaz: FILE_SHARE_READ kilidi başka açılışları paylaşım ihlaline düşürdü), ama indeks kurulurken ayrı thread'de |
| Geri kazanım: manifest okuma, dizin listeleri | Commit içindeki iki `flush` artık tur yapmıyor; commit kendi yayınından sonra bir tur yapıyor. Dosya silmede `symlink_metadata` yerine dizin girdisinin bilgisi |

Örnekleme sonrası açılış payı %14,5 (geri kazanımın 8 commit'te bir yapıldığı
ara sürümde). Diskteki kökü yeniden okuyan güvenlik denetimi değişmedi.

### ABBA: `ad31b7d` ↔ ertelenmiş geri kazanım ↔ her commit'te bir tur

Bench `capi-bench6.exe` (sha `9AA08514`); taban `pagecache2.dll`
(`CC6E9CE2`), ertelemeli `openfix.dll` (`DE1F2CDF`, ABBA), her commit'te tur
`every1.dll` (`AEDEBEA8`, iki blok, ~40 dk sonra). Son kod `every1` ile aynı
davranışta (erteleme alanı kaldırıldı). Loglar
`docs/benchmarks/concurrent-50k-20261216/fileopen/`, tablo `compare-three.md`.

| Ölçü | Taban | Ertelemeli (8'de bir) | Her commit (son hâl) |
| --- | --- | --- | --- |
| r1 stres belge/s | 2003 / 2010 | 2451 / 2466 | 2422 / 2448 |
| r4 stres belge/s | 1847 / 1967 | 2335 / 2324 | 2253 / 2228 |
| r1 tempolu commit p50 / p95 ms | 36–37 / 54–55 | 23 / 35–37 | 28–29 / 46 |
| r4 stres commit p50 / p95 ms | 42 / 67–90 | 29 / 101–108 | 33 / 87–104 |
| Tempolu tick p95 ms (r1 / r4) | 0,9–1,6 / 1,8–9,4 | 10,7 / 11,4–12 | 1,3–1,5 / 1,8 |
| Stres tick p95 ms (r1 / r4) | 12,5 / 11–13 | 12,5–13,8 / 13,6–14,2 | 2,2–2,9 / 2,1 |
| r1 stres yazarken q/s | 297 / 309 | 318 / 281 | 402 / 399 |
| r4 stres yazarken q/s | 1233 / 1201 | 1096 / 1086 | 1694 / 1621 |
| r1 tempolu kirli q/s | 426 / 410 | 390 / 379 | 428 / 428 |

Erteleme commit p50'yi en çok düşürdü ama silmeleri belirli commit ve
tick'lerde topladı (dosya başına silme ~açılış maliyetinde): tick p95 ~11 ms,
stres commit p95 yükseldi, okuyucular yazarken kaybetti. Kaldırıldı. Son
hâlde boşta/bakım sonrası q/s aynı (±%2), kirli faz aynı; stres commit p99
258–323 ms (taban 264–282) gürültü içinde.

## Bulgu 6 — mtime sıralı sorguda kuyruk: yeni koşularda sıra önbelleği yoktu

Yazarken mtime sıralı kelime/önek sorgusu p50'de 0,3–0,6 ms iken p95'i 7–21 ms
idi. Neden: sıralı sorgu, mtime önbelleği (SWORD001) olmayan bir koşuda o
koşunun eşleşen her belgesini açıp mtime alanını okuyor. Commit koşuları ve
merge çıktıları bu önbelleği ancak bakım yolunda alıyordu; yazar sürekli
yazarken hemen her an böyle bir koşu vardı.

Düzeltme (disk biçimi aynı, önbellek türetilmiş):

- Yazar belgeleri zaten elinde tutuyor. Stream commit koşusu, shadow flush
  ve light flush, her slotun mtime değerini toplayıp koşuya bellekte hazır
  sıra sütunları veriyor. Dosya yazılmıyor; bakım dosyayı bu sütunlardan,
  belge okumadan yazıyor.
- Merge, girdilerinin sıra sütunlarını slot haritasıyla birleştirip
  çıktının `order.idx` dosyasını belge okumadan yazıyor. Girdilerden biri
  sütunsuzsa (yeniden açılıştan sonra) eski yol: bakım belgeleri okur.
- Yalnız `mtime` `Options::sorted_fields` içindeyse ve türetilmiş
  önbellekler açıksa.

### ABBA: `021f251` ↔ yazar sıra sütunları

`benchmarks/concurrent-50k-20261216/mtime/compare.md`; DLL eski `AEDEBEA8…`
(`every1`), yeni `C23D47C1…`, bench `9AA08514…`; sıra eski-a, yeni-a,
yeni-b, eski-b, 16:21–16:48 UTC; her blokta 1 ve 4 okuyucu × tempolu/stres,
20 s fazlar. Makine bu oturumda dalgalıydı: aynı DLL'in boşta 1 okuyucu
sorgu/s'si 1.523–2.610 arasında oynadı. Aşağıdakiler iki taraftaki aralıklar.

| Durum (yazarken / kirli faz), p95 ms | Eski a / b | Yeni a / b |
| --- | --- | --- |
| önek/mtime, 1 okuyucu tempolu | 16,1 / 10,7 ; 19,0 / 12,4 | 1,9 / 1,8 ; 1,8 / 1,7 |
| kelime/mtime, 1 okuyucu tempolu | 14,2 / 9,7 ; 17,1 / 11,3 | 1,2 / 1,1 ; 1,0 / 0,9 |
| alt dize/mtime, 1 okuyucu tempolu | 17,7 / 11,8 ; 46,1 / 31,9 | 8,9 / 8,3 ; 7,5 / 6,9 |
| önek/mtime, 4 okuyucu stres | 21,7 / 10,7 ; 16,2 / 8,1 | 2,7 / 2,1 ; 2,4 / 1,4 |
| kelime/mtime, 4 okuyucu stres | 18,9 / 9,0 ; 13,9 / 6,7 | 1,6 / 1,3 ; 1,3 / 0,8 |
| alt dize/mtime, 4 okuyucu stres | 25,4 / 15,5 ; 19,2 / 11,6 | 10,8 / 7,9 ; 7,9 / 6,7 |

| Durum, sorgu/s (tüm sorgu p95 ms) | Eski a / b | Yeni a / b |
| --- | --- | --- |
| 1 okuyucu tempolu, yazarken | 424 / 622 (10,9 / 7,7) | 841 / 893 (3,3 / 3,2) |
| 1 okuyucu tempolu, kirli | 316 / 472 (16,9 / 11,2) | 1.030 / 1.115 (2,4 / 2,2) |
| 4 okuyucu tempolu, yazarken | 1.553 / 2.136 (12,0 / 8,8) | 3.135 / 3.355 (3,4 / 3,2) |
| 4 okuyucu tempolu, kirli | 1.994 / 717 (8,9 / 23,8) | 3.989 / 3.793 (2,4 / 2,5) |
| 4 okuyucu stres, yazarken | 988 / 1.537 (17,3 / 9,4) | 2.197 / 2.896 (5,5 / 4,2) |
| 4 okuyucu stres, kirli | 1.185 / 2.050 (14,5 / 7,5) | 3.161 / 3.242 (3,3 / 3,8) |
| 1 okuyucu stres, yazarken | 452 / 328 (8,2 / 11,8) | 496 / 827 (6,2 / 3,7) |

- Boşta ve "sonra" fazları: iki taraf aynı aralıkta (makine dalgası
  içinde).
- id sıralı gruplar değişmedi (gürültü içinde).
- Yazar: belge/s, commit p50/p95 ve tick p95 iki tarafta aynı aralıkta.
  4 okuyucu stres belge/s 1.752 / 1.918 → 1.902 / 2.248, commit p50
  43,6 / 41,1 → 37,9 / 32,5 ms. 1 okuyucu tempolu commit p50 32,4 / 29,3 →
  38,1 / 33,4 ms: aynı DLL'in iki bloğu arasındaki fark kadar, ayrı
  ölçülmedi.
- Bakım (yazma sonrası) 4 okuyucu stres 2.372 / 1.556 → 1.456 / 1.076 ms;
  diğerleri aynı aralıkta.
- Yazarken RAM tepesi aynı ya da daha düşük (ör. 4 okuyucu tempolu
  80,1 / 75,6 → 71,2 / 68,9 MiB). Sütunlar koşu başına slot × 12 bayt
  (50k koşuda ~0,6 MiB), bakım yazana ya da merge'e kadar bellekte.

Alt dize/mtime p95'i 7–11 ms'de kalıyor: kalan maliyet alt dize planının
kendisi (alt dize/id p95'i de 6–10 ms), sıra değil.

## Karışık yazar (18 Aralık): ekleme, silme, yeniden yazma

Bench'e iki yazar eklendi (`concurrent <okuyucu> <sn> mixed|mixed-paced`).
Her adımda yazar:

1. 100 belgeyi `sw_content_remove_batch` ile siliyor.
2. Bir önceki adımda sildiği 100 belgeyi geri ekliyor ve aynı
   `sw_content_upsert_batch` içinde 100 başka belgeyi aynen yeniden yazıyor.
3. Tick çağırıyor.

- Silinip eklenen belgeler `id % 20 == 7` olan 2.500 belge.
- `mixed` adımları arka arkaya koşuyor; `mixed-paced` 200 ms'de bir adım
  atıyor (saniyede 500 silme ve 500 ekleme). Yazar durunca son silinen
  parti geri ekleniyor.

**Okuyucu kontrolü.** Her belge için bir değişim sayacı var: yazar çağrıdan
önce ve sonra artırıyor. Okuyucu sayaçları aramadan önce ve sonra okuyor.

- Arama sürerken değişmeyen belgenin var olup olmadığı biliniyor. Değişen
  belge "olabilir de olmayabilir de" sayılıyor.
- Sayfa, orijinal belgelerin eşleşme listesi üzerinden yürünerek kontrol
  ediliyor:
  - Var olduğu bilinen belge eksikse hata.
  - Silindiği bilinen belge dönerse hata.
  - Sıra dışı ya da eşleşmeyen belge dönerse hata.
  - Kısa sayfada var olduğu bilinen bir belge kalırsa hata.
  - Kesin toplam, bilinen alt ve üst sınırın dışındaysa hata.
- Yazarsız fazlar (`dirty`, `after`) eskisi gibi tam oracle kontrolü.
  Koşudan sonra ayrıca `verify`: 50k belgenin listesi, mtime ve boyut.

Betik [benchmarks/mixed-writer-50k-20261218/run.ps1](benchmarks/mixed-writer-50k-20261218/run.ps1),
özet `summary.mjs`.

- DLL `EAE182E6…` (HEAD `3c07311`); 50k trwiki; 20 s faz.
- Okuyucu 1 ve 4; birer koşu. `base1`: aynı DLL ile yalnız yeniden yazan
  yazarlar.

**Doğruluk:** sekiz koşunun hepsi temiz.

- Karışık yazarla 23.900–30.600 silme ve ekleme yapıldı. Hiçbir sayfa,
  toplam, `dirty`/`after` tam kontrolü ya da sondaki `verify` hata
  vermedi.
- Bakım silmeleri içeren koşuları birleştirdi (152–182 tick, 0,5–1,0 s).

**Performans** (yazarken / kirli faz, sorgu/s; p50/p95 ms):

| Koşu | Yazarken q/s | Kirli q/s | Kirli alt dize p50 | Belge/s | Commit p50/p95 | Silme p50/p95 | Tick p95 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| r1 tempolu | 1.537 | 1.804 | 0,67 | 500 | 24,4/38,7 | — | 0,56 |
| r1 karışık tempolu | 1.327 | 1.271 | 1,25 | 999 | 27,2/31,0 | 31,7/45,2 | 0,73 |
| r1 stres | 929 | 1.207 | 1,25 | 2.731 | 25,2/102,8 | — | 7,59 |
| r1 karışık stres | 843 | 893 | 1,98 | 3.050 | 28,4/84,0 | 19,2/84,3 | 10,74 |
| r4 tempolu | 5.584 | 6.668 | — | 500 | 26,7/40,9 | — | 1,05 |
| r4 karışık tempolu | 4.796 | 4.794 | — | 999 | 27,2/34,8 | 21,6/41,9 | 1,27 |
| r4 stres | 3.424 | 4.010 | — | 2.552 | 27,6/103,0 | — | 7,39 |
| r4 karışık stres | 3.567 | 3.790 | — | 2.362 | 42,7/67,9 | 31,7/68,7 | 10,87 |

- Bakımdan sonra (`after`) sorgu/s iki yazarda da aynı (2.490–2.569;
  8.636–8.963).
- 100 belgelik silme, 100 belgelik yeniden yazma kadar sürüyor (p50 19–32
  ms). İkisi de kalıcı bir commit.
- Kirli fazda karışık yazar okumayı %26–30 yavaşlatıyor; fark alt dizede.
  Aynı sayıda koşuda (r1 stres, 18 koşu) alt dize p50 1,25 → 1,98 ms.
  - Karışık yazarın ekleme commit'leri 200 belge (yeniden yazmada 100);
    ayrıca yalnız silme içeren koşular var.
  - **Ayrıştırma** (`diag/`, r1 tempolu, del/nodel/del/nodel).
    `BENCH_MIXED_NO_DELETE=1` aynı çağrıları ve parti boyutlarını koruyor,
    yalnız silme yerine aynı belgeleri yeniden yazıyor. Böylece mezar taşı
    olmuyor.

    | | Yazılan belge | Kirli koşu | Kirli q/s | Alt dize id / mtime p50 |
    | --- | --- | --- | --- | --- |
    | Yalnız yeniden yazma (`base1`) | 10.100 | 7 | 1.804 | 0,67 / 0,74 |
    | Karışık, silmeli | 20.200 | 10 | 1.272 / 1.276 | 1,25 / 1,34 |
    | Karışık, silmesiz | 30.200 | 9 | 1.027 / 1.044 | 1,23 / 1,64 |

  - **Sonuç: kaynak silme değil.** Silmesiz sürüm daha yavaş. Kirli fazda
    okuma maliyeti, tick'siz biriken commit koşularındaki belge sayısıyla
    büyüyor; karışık yazar aynı sürede 2–3 kat belge yazıyor.
  - Bu, açık listedeki "commit koşularının gram listesi" kalemi. 17 Aralık
    kararıyla bekletiliyor: bakım (tick) gelince kapanıyor. Yazarken (tick'li)
    karışık tempolu yazar %14 yavaş (1.537 → 1.315), iki kat belgeyle.
- Karışık stres yazarda tick p95 7,4–7,6 → 10,7–10,9 ms.
- RAM sütunu yok. Karışık yazarın hazır paketleri (10.000 belge gövdesi)
  harness'in private belleğini ~44 MiB artırıyor; motor payı bu ölçümden
  ayrılamıyor.

## Bozuk önbellekle eşzamanlı yük (18 Aralık)

Bench'e `BENCH_DAMAGE_MS` eklendi. Bir bozucu iş parçacığı, `idle`,
`writing` ve `dirty` fazlarında her 200 ms'de bir rastgele bir
`words.idx`, `grams.idx` ya da `order.idx` dosyasında rastgele bir baytı
ters çeviriyor. Dosyalar motor açıkken bozuluyor. `.fdb`, `.ready` ve
koşunun ana `.idx` dosyasına dokunulmuyor.

- Okuyucular karışık yazarla aynı kontrolü yapıyor; yazarsız fazlarda tam
  oracle kontrolü.
- Bakım ve `after` fazından sonra tutamaç kapatılıp yeniden açılıyor. Bütün
  sorgular kontrol ediliyor, IDLE'a kadar bakım yapılıyor, sorgular tekrar
  kontrol ediliyor. Ardından ayrı süreçte `verify`.
- Betik [benchmarks/damaged-concurrent-50k-20261218/run.ps1](benchmarks/damaged-concurrent-50k-20261218/run.ps1),
  özet `summary.mjs`. DLL `EAE182E6…` (HEAD `055006b`), 50k, 20 s faz,
  1/4 okuyucu × `mixed-paced`/`mixed`, birer koşu.

**Doğruluk: temiz.** Koşu başına 280–300 bayt bozuldu (atlanan 0–1). Hiçbir
sayfa, toplam, tam oracle kontrolü, yeniden açılış kontrolü ya da sondaki
`verify` hata vermedi. Hiçbir çağrı `SW_REBUILD_REQUIRED` dönmedi.

**Hız: bozuk önbellekte sert düşüş.** Ana indekste gram listesi yok (gramlar
yalnız `words`/`grams` önbelleğinde). Sözlüğü hasarlı koşuda metin araması
koşunun bütün belgelerini tarayıp metni doğruluyor. Hasar işareti tutamaçta
bakım onu yeniden kurana kadar kalıyor.

| Koşu | idle q/s | yazarken q/s | kirli q/s | bakım | after q/s | yeniden açılış ilk tur |
| --- | --- | --- | --- | --- | --- | --- |
| r1 karışık tempolu | 2.154 | 89 | 8 | 4,3 s | 102 | 41,9 s |
| r1 karışık stres | 1.521 | 195 | 31 | 2,8 s | 1.678 | 92,1 s |
| r4 karışık tempolu | 3.146 | 13 | 10 | 10,8 s | 112 | 7,5 s |
| r4 karışık stres | 3.209 | 24 | 151 | 1,4 s | 21 | 44,6 s |

(Bozmasız karışık yazar: kirli 893–4.794, after 2.491–8.889 q/s.)

- `idle` hızlı kalıyor: bozulan baytların çoğu okunmamış bloklarda ya da
  belleğe çoktan alınmış bloklarda.
- Bakımdan sonra bile yavaşlık kalabiliyor (r4 stres `after` 21 q/s).
  Bakım yalnız *tespit edilmiş* hasarı onarıyor. Tespit edilmemiş hasar ilk
  okumada ortaya çıkıyor ve sonraki bakıma kadar o koşu yavaş kalıyor.
- Yeniden açılış hasarı bilmiyor (mühür önbellek gövdelerini doğrulamıyor).
  Yeni tutamaç hasarı sorgularda yeniden buluyor: ilk tur 7,5–92 s.
  Bakımdan sonra (0,5–10,8 s) tekrar kontrol temiz ve hızlı.

**Türe göre ayrıştırma** (`probe1/`, `damage-probe` modu). Kapalı
veritabanında 20 dosyaya birer bayt bozuldu. Ölçülen: açılış, iki sorgu turu,
IDLE'a kadar bakım, bir tur daha. Bütün cevaplar oracle ile aynı.

| Bozulan | Sorgu başı, bakımdan önce (iki tur da) | Bakım | Bakımdan sonra |
| --- | --- | --- | --- |
| `words.idx` | tüm gruplar, en kötü 0,33–0,71 s; grup toplamı 5–11 s | 6,7 s / 1.228 tick | normal (en kötü ≤6 ms) |
| `grams.idx` | aynı | 6,3 s / 1.155 tick | normal |
| `order.idx` | yalnız mtime sıralı geniş sorgular 0,2–0,7 s | 0,3 s / 64 tick | normal |

### Düzeltme: arka plan taraması, öncelikli onarım, host uyarısı

**Motor.**

- Açılışta var olan koşuların `words`/`grams`/`order` önbellekleri tick
  sırasında arka planda kontrol ediliyor (`DiskIndex::scrub`).
  - Her adımda en çok 64 blok (4 MiB) okunuyor; aramanın yaptığı blok CRC
    kontrolünün aynısı. `order` için akış halinde CRC, sütunlar bellekte
    tutulmuyor.
  - Bulunan hasar, aramanın işaretlediği gibi işaretleniyor.
  - Tarama bitene kadar tick `PENDING`. Önceliği en düşük: yeni önbellekler,
    flush ve merge önce geliyor.
  - Bu tutamacın sonradan yazdığı koşular taranmıyor (yeni dosyalar).
- Hasarlı önbelleğin yeniden kurulumu yeni merge ve flush'lardan önce
  başlıyor; birden çok eksik varsa hasarlı koşu önce seçiliyor.
- `Database::damaged_index_runs()` (ve `Snapshot` üzerinde) ile
  `ContentStats.damaged_index_runs`.

**C ABI (sürüm 4).**

- `sw_content_next_warning`: `SW_WARNING_INDEX_DAMAGED` hasar
  bulununca (arama ya da tick) bir kez, `SW_WARNING_INDEX_REPAIRED` tick
  hepsini onarınca bir kez, İngilizce mesajla.
- Stats: `reserved1` → `damaged_index_runs` (`SW_STAT_DAMAGED_INDEX_RUNS`).
- Header ve README güncel. Testler: `damaged_derived_cache_never_reports_rebuild_required`
  (her bozuk dosyada uyarılar tam olarak DAMAGED, REPAIRED) ve
  `next_warning_keeps_a_message_that_does_not_fit`.
- Motor testi `host_ticks_find_and_rebuild_damage_before_any_search`:
  aramasız yalnız tick, hasar bulunuyor ve IDLE'dan önce onarılıyor.
- Tüm testler: 376 geçti, 0 hata; C ABI 17 test geçti (1 alt süreç
  yardımcısı atlandı); fmt ve clippy temiz.

**Ölçüm** (DLL `scrub1` `00C5FFB6…`, eski `EAE182E6…`). Gerçekçi
senaryo: kapalı veritabanında 20 dosyaya birer bayt bozuluyor. Host açılıştan
sonra arama yapmadan IDLE'a kadar tick atıyor (`probe.ps1 -TickFirst`),
sonra bütün sorgular.

| Bozulan | DLL | IDLE'a kadar tick | İlk sorgu turu (toplam) | En kötü sorgu | Uyarılar |
| --- | --- | --- | --- | --- | --- |
| `words` | eski | 71 ms / 15 tick | 51,3 s | 811 ms | — |
| `words` | yeni | 8,7 s / 1.618 tick | 0,12 s | 9,8 ms | DAMAGED, REPAIRED |
| `grams` | eski | 76 ms / 16 tick | 54,0 s | 765 ms | — |
| `grams` | yeni | 7,9 s / 1.443 tick | 0,12 s | 9,5 ms | DAMAGED, REPAIRED |
| `order` | eski | 70 ms / 15 tick | 6,1 s | 669 ms | — |
| `order` | yeni | 435 ms / 89 tick | 0,11 s | 8,6 ms | DAMAGED, REPAIRED |

- Sağlam 50k veritabanında taramanın bedeli: açılıştan IDLE'a 71 → 73 ms,
  15 → 22 tick; ilk tur aynı (0,10–0,12 s). Sıcak OS önbelleği; soğuk disk
  ölçülmedi.
- Açılıştan hemen sonra, tick'ten önce arama yapılırsa (`probe2/`) davranış
  eskisi gibi: hasarı arama buluyor, onarıma kadar yavaş (iki tur 53–63 s).
  Tick bunu 6,3–6,5 s'de onarıyor.
- Sürekli bozma testi yeni DLL ile (`run2/`): doğruluk yine temiz, hız tablosu
  benzer. Bozucu her 200 ms'de yeni hasar ekliyor; bu tutamacın yazdığı yeni
  koşular taranmıyor, onlardaki hasarı yine arama buluyor (`after` 51–1.881 q/s).

Ölçülmeyen: soğuk disk tarama süresi, ana `.idx` ve `sort-*.idx` bozulması,
tekrar. Kontrolden sonra bozulan blok için
bir sonraki bölüme bakın.

### Açıkken yerinde yazma: yanlış sonuç üretildi, Windows'ta kapatıldı

**Bulgu.** `words`/`grams` blokları tutamaç başına bir kez kontrol ediliyor
ve sözlüğün cevabı belgeyle yeniden doğrulanmıyor. Kontrol edilmiş bloğa motor
açıkken başka bir süreç yazarsa arama hatasız ve uyarısız yanlış sonuç
dönebiliyor.

- Test `caches_written_in_place_while_open_never_change_an_answer`: taze
  tutamaç, 63 sorgu, tek bit çevirme, aynı sorgular.
- Düzeltmeden önce dosyalara yayılmış 173 noktanın en az 10'unda yanlış cevap
  çıktı (`words.idx`; sayaç dosya döngüsünü erken kestiği için alt sınır).
- Ana `.idx` de yazılabiliyordu (96 deneme, yanlış cevap yok). `.fdb` zaten
  kilitliydi.

**Düzeltme.** Ana `.idx`, `words.idx` ve `grams.idx` Windows'ta
başkasının yazmasına izin vermeden açılıyor (okuma, silme, yeniden adlandırma
serbest).

- Commit'in sakladığı yazıcı tutamacı da aynı paylaşımla açılıyor. Onun
  yanında açılan yeni indeks kendi kilidini alamıyor; yazıcı tutamacının
  kopyasını saklıyor (`keep_write_guards`). Ek dosya açılışı yok.
- `order` ve `sort-*` kilitli değil: belleğe alınan baytların kendisi
  kontrol ediliyor, sonra dosya okunmuyor.
- `index_and_cache_files_refuse_writers_while_in_use`: flush, önbellek
  kurulumu, merge ve yeniden açılıştan sonra yazma reddediliyor.
- Motor açıkken dosya bozan 10 eski test kırıldı. Yazıcıyı motordan önce
  açacak ya da motoru önce kapatacak şekilde uyarlandı; beklentileri aynı.
- Son kodla motor 378, C ABI 17 test geçti, 0 hata; fmt ve clippy temiz.
- C ABI: arayüz değişmedi, sürüm 4.

**Ölçüm** ([benchmarks/write-guard-50k-20261218/](benchmarks/write-guard-50k-20261218/)):
50k, 1 okuyucu, 20 s faz, ABBA, sıcak; DLL eski `00C5FFB6…`, yeni
`FB2C5B30…`. Her hücre iki koşu.

| | Eski | Yeni |
| --- | --- | --- |
| Stres: yazarken q/s | 741 / 711 | 949 / 740 |
| Stres: commit p50 ms | 35,8 / 29,1 | 33,3 / 27,7 |
| Stres: bakımdan sonra q/s | 2.328 / 2.494 | 2.552 / 1.909 |
| Karışık: yazarken q/s | 778 / 542 | 940 / 535 |
| Karışık: commit p50 ms | 35,1 / 35,6 | 34,3 / 37,4 |
| Karışık: bakımdan sonra q/s | 2.527 / 1.947 | 2.519 / 1.679 |

Aynı DLL'in iki koşusu arasındaki fark DLL'ler arasındakinden büyük;
gerileme görünmüyor, ama %10–20'lik bir fark bu ölçümle dışlanamaz.

Bozucuyla (4 okuyucu, karışık, 200 ms, bir koşu): `idle`, `writing` ve
`dirty` fazlarında 203 yazma reddedildi. Kabul edilen 97'nin 96'sı
`order`, 1'i `words`; o dosyanın o anda kullanımda olup olmadığı
kaydedilmedi. Doğruluk temiz; `after` 5.561 q/s.

**Kapsam dışı.**

- Windows dışında kilit yok; açık sürüyor.
- Motor dosyayı açarken yazma erişimli başka bir tutamaç zaten açıksa kilit
  alınamıyor.
- Diskin kendisinin, kontrol edilmiş bloğu sonradan bozması. Bunun için her
  okumada sağlama gerekir; bedeli ölçülmedi.

## C ABI durumu

- ABI yüzeyi, başlık ve `sw_abi_version` (3) değişmedi; disk biçimi değişmedi
  (sözlük ve gram dosyası türetilmiş cache, biçimleri aynı).
- Host yolu: `sw_content_tick` → `poll_maintenance` → `maintenance_tick`
  değişikliği (önbellekler merge yanında), arka plan revizyonu ve merge
  gram listeleri bu yolda; testli.
- Rust API'de `WordIndexReport.with_grams` alanı eklendi (gram listeli sözlük
  sayısı); C ABI testi revizyon çıktısının tick'siz gram listeli olduğunu ve
  ABI alt dize aramasını kontrol ediyor.
- Bulgu 4: sayfa önbelleği C ABI aramalarında ve tick yolunda ortak; ABI
  yüzeyi değişmedi. Testler 380 geçti, 0 hata (yeni: eşzamanlı okuyucular
  sayfaları bütçe içinde ve tek kopya paylaşıyor).
- Testler (bulgu 3): tam paket geçti, 0 hata (lib 248, C ABI 13); yeni: merge gram
  dosyası = sözlükten kurulanla bayt bayt aynı, bellek ve spill yolu aynı
  bayt, merge sözlüğü yazılırken süreç öldürme (girdiler ve sonuç korunuyor,
  scratch temizleniyor, artık dosya kalmıyor). Ölçümler DLL üzerinden.

- Bulgu 5: ABI yüzeyi, `sw_abi_version` (3) ve disk biçimi değişmedi. Host
  yolu (`sw_content_upsert_batch`, `sw_content_tick`) ölçüldü. Yeni C ABI
  testi: 40 parti, eşzamanlı okuyucu, her partiden sonra tick; her parti
  alt dize/kelime/önek ile hemen bulunuyor, WAL dosyası 3'ü geçmiyor. Motor:
  WAL okuma tutamacı testi, commit sonrası tek WAL testi. Tam paket 383 geçti,
  0 hata.

- Bulgu 6: ABI yüzeyi, `sw_abi_version` (3) ve disk biçimi değişmedi. Host
  yolu (`sw_content_upsert_batch`, `sw_content_tick`, `sw_content_search`
  ve `ORDER_MTIME_*` bayrakları) DLL üzerinden ölçüldü. Yeni C ABI testi:
  mtime değerleri sırasız 30 parti, her partiden sonra tick; her partiden
  sonra kelime/önek/alt dize + `ORDER_MTIME_DESC` ilk 5 modele eşit, flush
  sonrası `ORDER_MTIME_ASC` de. Motor testleri: üç yazar yolunun koşuları
  sütunlu ve dosyasız, bakım dosyayı yazıyor, yeniden açılışta aynı sonuç;
  merge çıktısının dosyası girdilerden yazılıyor; sütunsuz girdili merge eski
  yola düşüyor; yayımlanmamış koşunun order dosyası temizleniyor. Mevcut
  kaba kuvvet testi merge'ün yazdığı önbellekle de koşuyor. Tam paket 386
  geçti, 0 hata.

## Ölçülmeyenler

- Commit'te kalan dosya işleri: geri kazanımın manifest okuması ve dosya
  silmeleri, `.fdb` kilidinin ilk açılışı (paralel), manifest yayını. Silme
  başına maliyet ölçülmedi. Defender'ı kapatmak/istisna eklemek ölçülmedi ve
  önerilmiyor; sonuçlar bu makinenin korumasıyla.
- Bulgu 5'in son DLL'i (`every1`) taban ve ertelemeli sürümle aynı saatte
  ABBA'lanmadı (iki blok, ~40 dk sonra).
- Bulgu 6: merge çıktısının order dosyası yazılırken süreç öldürme ayrıca
  denenmedi; dosya geçici adla yazılıp yeniden adlandırılıyor (mevcut kill
  testleri bu yolu kapsıyor) ve yayımlanmamış koşunun dosyası temizleniyor
  (testli). Yeniden açılıştan sonraki ilk merge sütunsuz girdiyle eski yolda.
  Sıralı başka alanlar (SWSRT001) için aynı iş yapılmadı.
- Bulgu 6 sırasında fark edildi (değişmedi): başlığı sağlam ama sütunları
  bozuk bir mtime önbelleği sorguda `Corrupt` hatası veriyor, sırayı
  yeniden kurmuyor (mevcut test bu davranışı bekliyor).
- Commit koşularının gram listesi: stres altında kirli fazda alt dize hâlâ
  ~2 ms (commit koşularını tarama, çağrı başına ~0,3 ms).
- Okuyucu sayısı 1 ve 4; 8+ okuyucu, tek çekirdek, yüklü makine ölçülmedi.
- Soğuk cache, Linux, 50k üstü, büyük belgeli yazar ölçülmedi.
- Karışık yazar (ekleme/silme) 18 Aralık'ta ölçüldü (yukarıda). Ölçülmeyen:
  tekrar (her koşu bir kez), kalıcı büyüyen ya da küçülen belge sayısı
  (yazar hep aynı 2.500 belgeyi döndürüyor), kirli fazdaki alt dize farkının
  kaynağı, silme sırasında süreç sonlandırma.
- Rust API'de hiç tick çağırmayan kullanıcılar `maintain_idle`'a kadar
  türetilmiş önbellek almıyor (değişmedi).
