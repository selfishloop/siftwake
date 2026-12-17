# 0.3.3 öncesi kontrol — 17 Aralık

0.3.2'den bu yana gelen 18 commit, sürümden önce veri güvenliği, uyumluluk
ve gerileme açısından kontrol edildi. Bu belge bulguları ve düzeltmeleri
topluyor.

## 1. Bozuk türetilmiş önbellek veritabanını "yeniden kur" durumuna düşürüyordu

**Bulgu.** Bir `.idx` önbelleğinin başlığı sağlam ama gövdesinde tek bir bozuk
bayt varsa sonuç şuydu:

- `words.idx` gövdesinde: aramalar `corrupt database` hatası verdi. Bakım
  (merge) da aynı hatayla düştü. Bozuk dosya yerinde kaldı ve yeniden açılıştan
  sonra da düzelmedi.
- `grams.idx` ya da `order.idx` gövdesinde: aramalar aynı hatayı verdi.
- C ABI bu hatayı (`Error::Corrupt`) `SW_REBUILD_REQUIRED` koduna çeviriyor.
  Yani host, `.fdb` kaynağı sapasağlamken bütün veritabanını yeniden kurmaya
  yöneliyordu.
- `sort-*.idx` etkilenmedi; yüklenirken tamamen doğrulanıyor.

Kural şu: `.idx` türetilmiş bir önbellektir, bozulması veritabanının bozulması
değildir. Eski davranışı bekleyen üç test vardı (`mtime_order`,
`word_dictionary`, `commit_words_tests`); hepsi yeni kurala göre değiştirildi.

**Düzeltme.**

- `DiskIndex` önbelleğin hasarını iki bitle tutuyor: sözlük ve sıra.
  - Sözlük ya da gram okuması `Corrupt` dönerse sözlük hasarlı işaretleniyor.
  - Sıra sütunları doğrulamayı geçemezse sıra önbelleği işaretleniyor ve o koşu
    önbelleksiz sıralanıyor.
- İşaretli önbellek o tutamaçta bir daha kullanılmıyor.
- Sorgu hata verdiyse ve bu sırada yeni bir önbellek işaretlendiyse sorgu
  baştan tekrar koşuyor (`search_routed`). Bu yüzden aday üretimi ile doğrulama
  arasında tutarsız bir seçim kalmıyor.
- Bakım hasarlı sözlüğü belgelerden yeniden kuruyor ve eski gram dosyasını
  siliyor. Hasarlı sıra önbelleği de yeniden kuruluyor.
- Merge, girdilerden birinin sözlüğü bozuksa yarım kalan çıktı dosyalarını
  siliyor ve sözlüksüz devam ediyor. Çıktının sözlüğünü sonra bakım kuruyor.
- Disk biçimi, ABI yüzeyi ve `sw_abi_version` (3) değişmedi.

**Testler.**

- `tests/derived_damage.rs`: her önbellek türü üç noktada bozuluyor (başlık,
  orta, son bayt). Her seferinde açılış ve 63 sorgu sağlam önbellekle aynı sonucu
  veriyor; bakımdan sonra da aynı. Bozuk dosya yerinde kalmıyor. Düzeltmeden
  önce bu test 14 hata veriyordu.
- C ABI testi `damaged_derived_cache_never_reports_rebuild_required`: bozuk
  `words`, `grams` ve `order` dosyalarıyla her arama `OK` dönüyor ve sonuç
  aynı. Tick'ler dosyayı değiştiriyor.

## 2. 0.3.2 ile çapraz açma

Betik ve loglar [benchmarks/cross-open-032-20261217/](benchmarks/cross-open-032-20261217/)
altında.

- DLL'ler: 0.3.2 `951BC7DE…`, yeni `344105D2…`; bench `9AA08514…`.
- Veri: 50k trwiki.
- Her yön için adımlar:
  1. Bir DLL ile yükleme ve bakım (IDLE'a kadar).
  2. Öbür DLL ile `verify`: 50k belgenin mtime/boyut değerleri.
  3. Öbür DLL ile `matrix`: bütün oracle sorguları, üç eşleşme biçimi, id ve
     mtime sırası; her sayfa doğrulandı.
  4. Öbür DLL ile tick'siz yazma (20 parti).
  5. İki DLL ile tekrar `matrix`.

Sonuç: iki yönde 12 adımın 12'si temiz. 0.3.3'ün yazdığı klasörü 0.3.2 açıp
doğru cevaplıyor, tersi de öyle.

Ölçülmeyen: 0.3.1 DLL'i (0.3.2'den sonra yine `SW_REBUILD_REQUIRED` verir,
README'de yazılı); kesintili yazma sırasında sürüm değiştirme.

## 3. `sw_format_version` işinin kalanı

- JSON Lines CLI'ya `siftwake <klasör> --format` eklendi.
  - Klasörü açmadan ve kilitlemeden biçimi bildiriyor:
    `{"format":N,"supported":2,"too_new":false}`.
  - Daha yeni bir biçimde `too_new: true` ve `reason` dönüyor.
  - Klasör yoksa çıkış kodu 1.
- `docs/CLI.md` güncellendi; test `cli_format_probe_reads_without_opening`.
- 0.3.3 sürüm notu sürüm kararıyla birlikte yazılacak.

## 4. Gerileme: 0.3.2'ye karşı (C ABI, 50k)

Betik ve loglar [benchmarks/regression-032-20261217/](benchmarks/regression-032-20261217/)
altında. Sıra eski, yeni, yeni, eski. Her blok: yükleme ve bakım, açılış,
matrix (12 örnek), 2/8/32 MiB belge commit'i.

### Bulgu: yüklemeden sonraki ilk açılış 5–7 ms'den 225–390 ms'ye çıkmıştı

- Kaynak bugünkü `4d05460`. Merge artık sıra önbelleğini kendisi yazıyor.
  Böylece merge çıktısında eksik önbellek kalmıyor ve bakımın önbellek işi o
  koşu için hiç çalışmıyordu.
- Açılış mührü (`seal.idx` ve `.vfy`) yalnız o iş sırasında yazılıyordu. Mühür
  olmayınca ilk açılış koşuları baştan sona doğruluyordu. İkinci açılış hızlı,
  çünkü ilk açılış mührü yazıyor.
- Bisect, DLL'ler kendi klasörlerini kurup açarak: 0.3.2'den `every1`'e (`021f251`)
  kadar ilk açılış 7–8 ms; `mtime` (`4d05460`) 393 ms.
- **Düzeltme:** merge çıktısı `needs_seal` ile işaretleniyor ve bakım onu
  önbellekleri tam olsa bile bir kez mühürlü açıyor. Bu, eski akışın aynısı.
  Yeni DLL (`9C7F1365…`) ile ilk açılış 7,0 ms, ikincisi 5,8 ms; 0.3.2 4,2 ms.
- Test: `poll_maintenance_is_idle_only_after_derived_caches` artık her koşuda
  mühür dosyasını arıyor. Bu test, düzeltme olmadan koşturularak denenmedi;
  etki DLL ölçümüyle görüldü.

### Diğer sonuçlar (düzeltmeden önceki yeni DLL, `344105D2…`)

| | 0.3.2 a / b | Yeni a / b |
| --- | --- | --- |
| 50k yazma (`write_ms`) | 8.794 / 6.194 ms | 5.777 / 5.600 ms |
| Bakım (IDLE'a kadar) | 3.973 / 3.892 ms | 2.545 / 2.583 ms |
| Bakım öncesi alt dize turu | 3.228 ms (çapraz testteki seed) | 375 ms |
| Disk (bakımdan sonra) | 136.990.861 B | 136.741.149 B |
| Tepe private commit (seed) | 32,6 / 30,5 MiB | 37,4 / 35,6 MiB |
| Yazma bitince private | 26,0 / 23,6 MiB | 31,7 / 28,2 MiB |
| matrix, id sırası tur toplamı medyanı | 6,9 / 12,7 ms | 7,1 / 7,1 ms |
| matrix, mtime sırası | 11,4 / 19,1 ms | 12,2 / 12,0 ms |
| 32 MiB commit (motor payı) | 17,9 / 18,1 MiB, 632 / 1.049 ms | 18,1 / 17,3 MiB, 648 / 630 ms |

`old-b` bloğu `old-a`'dan yavaş çıktı (matrix 12,7 ve 19,1 ms): makine
dalgası. Sorgularda gerileme görülmedi.

### Açık: yükleme sırasında +4–7 MiB RAM

DLL bisect (yükleme ve bakım, iki tur; `bisect/rambisect.ps1`):

| DLL | yazma bitince MiB | tepe MiB |
| --- | --- | --- |
| 0.3.2 | 24,3 / 24,4 | 31,1 / 31,3 |
| `fmt3` (`12579d7`) | 24,8 / 23,7 | 31,7 / 30,8 |
| `grams-base` (`820f9b6`) | 24,7 / 24,1 / 24,4 | 31,4 / 30,7 / 31,2 |
| `grams2-fix` (`edf633c`) | 31,4 | 37,4 |
| `pagecache` / `pagecache2` | 29,4 / 29,4 / 29,5 | 35,5 / 36,2 / 37,3 |
| `seal` (bugün) | 30,5 / 31,3 | 36,2 / 37,4 |

- Artış `edf633c`'de: merge gram listelerini kendisi topluyor. Bu, bulgu 3'te
  "+1–7 MiB" olarak yazılmıştı.
- Muhtemel kaynak: 100 bin kelimeye kadar olan sözlüklerin gram listeleri
  bellekte toplanıyor (`MemoryGrams`). Bu toplama merge'ün kendi işiyle aynı
  anda yapılıyor; eskiden bakımda, merge bittikten sonra yapılıyordu. Ayrıca
  ölçülmedi.
- Karşılığı: bakım 3,9 → 2,5 s, yazarken alt dize 5–12 → 1–3 ms.
- Bu belgenin yazıldığı sırada karar bekliyor: kabul mü, yoksa merge'de
  diske taşan yol mu (2 MiB sıralama bütçesi, daha yavaş).

## C ABI durumu

- ABI yüzeyi, başlık ve `sw_abi_version` (3) değişmedi; disk biçimi
  değişmedi.
- Host yolunda (`sw_content_search`, `sw_content_tick`) bozuk önbellek
  testli. Çapraz açma ve gerileme DLL üzerinden ölçüldü.
- Tam paket 389 geçti, 0 hata; `cargo fmt --check` ve clippy (motor ve capi)
  temiz.

## Ölçülmeyenler

- Mühür düzeltmesinden sonraki DLL ile tam gerileme bloğu yeniden koşulmadı;
  yalnız ilk ve ikinci açılış ölçüldü.
- Bozuk önbellekle eşzamanlı okuyucu ve yazar.
- Ekleme ve silme karışık yazar (açık iş listesinde).
- Soğuk cache, Linux, 50k üstü.
