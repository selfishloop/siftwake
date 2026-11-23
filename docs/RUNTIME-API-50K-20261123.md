# Açılış, yazma, bakım ve ayar API'si — testler ve 50k ölçümü

23 Kasım. Tasarım ve kararlar: [plan](RUNTIME-API-PLAN-20261123.md).

## Sonuç

Açılış, arama ve okuma hızı değişmedi. Asıl fark tek `commit`'te: `Vec`
ile yazan çağrılar sahipli yoldan akış yoluna geçti.

| 50k, 4 kol medyanı | Önce (`9897f4a`) | Sonra | Oran |
| --- | ---: | ---: | ---: |
| **Ingest tepe private commit** | 79,3 MiB | **19,3 MiB** | **0,24** |
| **Commit p95** (500 belgelik batch) | 446 ms | **197 ms** | **0,44** |
| 100 commit toplamı | 16.382 ms | 17.232 ms | **1,052** |
| Ingest toplamı (commit + bakım + önbellek) | 26.152 ms | 27.229 ms | 1,041 |
| Bakım + türetilmiş önbellekler | 9.769 ms | 10.050 ms | 1,029 |
| Sealed açılış | 6,59 ms | 6,77 ms | 1,026 |
| Strict açılış | 168,1 ms | 168,5 ms | 1,002 |
| 41 sorguluk ilk sayfa, p95 toplamı | 165,7 ms | 163,8 ms | 0,989 |
| Okuma tepe private commit | 17,78 MiB | 17,79 MiB | 1,001 |

- **Sonuçlar:** 41 sorgunun sayfaları ve toplamları sekiz kolda aynı.
  Diskte 3 run; indeks boyutları 129,58 MB, akış yolunda 616 bayt fazla.
- **Kabul (%5) sonucu:**
  - açılış, arama, okuma RAM'i, bakım ve ingest toplamı içinde;
  - **100 commit toplamı %5,2 ile sınırı 0,2 puan aşıyor.**
- **Bu sonucun anlamı:**
  - Değişen kod değil, yol. `commit(Vec)` artık C ABI'nin baştan beri
    kullandığı akış yolundan gidiyor.
  - Akış yolu batch'i bellekte tutmadığı için ingest RAM'i 79'dan 19 MiB'a,
    en yavaş commit'ler 446'dan 197 ms'ye iniyor.
  - Toplam yazma süresi yaklaşık %5 uzuyor.
  - Eski yolun en hızlı kolu (13,7 s) diğer üç kolundan (16,2–16,9 s)
    belirgin hızlı. Bu dağılım farkın bir kısmının gürültü olabileceğini
    gösteriyor, ama kanıtlamıyor.
- **Bilinçli ödünleşim:** düşük RAM projenin ana hedefi; bu değişiklik
  ingest'te bunu 4 kat iyileştirirken toplam yazma süresine yaklaşık %5
  ekliyor. Akış yolunun toplam hızı ayrı bir iş olarak iyileştirilebilir.

[Özet](benchmarks/runtime-api-20261123/summary.txt) ·
[Ingest](benchmarks/runtime-api-20261123/ingest.jsonl) ·
[Okuma örnekleri](benchmarks/runtime-api-20261123/samples.jsonl) ·
[Analiz](benchmarks/runtime-api-20261123/analyze.mjs) ·
[Koşu](benchmarks/runtime-api-20261123/run.ps1)

## Testler

| Profil (`-p siftwake --no-fail-fast`) | Geçti / kaldı / ignored |
| --- | --- |
| Varsayılan | **294 / 0 / 24** |
| `bounded-engine` + `sealed-open` | **258 / 0 / 19** |
| Aynısı + SEG06 + sözlük | **275 / 0 / 20** |
| `--no-default-features` | **121 / 0 / 5** |
| C ABI (`siftwake-capi`) | **8 / 0 / 1** |

**Statik kontroller:**

- `cargo fmt --check`.
- Clippy `-D warnings`: dört profil, workspace ve `tools/native_tantivy`.
- `tools/native_sqlite`: `cargo check --bins`.

**Yeni testler:**

- [tests/options.rs](../tests/options.rs):
  - her doğrulama biçimi (`Sealed`, `Strict`, `Deferred`, `Deferred` +
    `record_reads`) aynı veriyi açıyor;
  - geçersiz birleşimler `Invalid` dönüyor (`record_reads` `Deferred`
    dışında, sıfır delta sınırı);
  - `derived_indexes: false` iken bakım önbellek yazmıyor;
  - `commit` `Vec`, `Mutation` iterator'ı ve `Result` iterator'ı alıyor; bir
    `Err` öğesi commit'in tamamını iptal ediyor;
  - akış ve sahipli yol aynı belgeleri saklıyor.
- `src/engine/options_tests.rs`: `Options` ile verilen ayarlar açılan
  nesneye eski setter'larla aynı biçimde ulaşıyor.

**Değişen testler:**

- **Sahipli yolu bilerek test edenler** `diag::DiagnosticWrite::commit_owned`
  kullanıyor; kapsadıkları yol değişmedi. Bunlar:
  - kütüphane içi testlerdeki eski `commit(Vec)` çağrıları;
  - 16 entegrasyon testi: delta sınırları, büyük batch'ler, WAL kesme,
    repack, log boyutu, sözlük sayımı.
- **Süreç sonlandırma testi** (`killing_compaction_before_publication…`)
  akış yoluna uyarlandı:
  - iki büyük commit iki run olarak yayınlanıyor;
  - birleştirme çıktısı belirince süreç öldürülüyor;
  - yayınlanmış dosyalar bayt bayt aynı kalıyor, 16 belge ve sıra numarası
    2 korunuyor.

  Sahipli yolu kullanan bayraksız derleme için eski sürümü ayrıca duruyor.
- **`open_for_search`'ün testleri** fonksiyonla birlikte kaldırıldı.

**İlk test koşusunda bulunanlar:**

- `cargo test` ilk başarısız test dosyasında durduğu için sonraki
  dosyaların sonuçları görünmüyordu. Koşular `--no-fail-fast` ile
  yinelendi.
- **Yeni sınır:** akış yolu belge başına en çok **256 KiB** kabul ediyor;
  eski sahipli yol 2 MiB kabul ediyordu. Kullanıcı kararıyla bu geçici
  olarak kabul edildi ve büyük belge desteği
  [açık işlere](OPEN-WORK.md) zorunlu madde olarak yazıldı. API ve CLI
  belgeleri sınırı söylüyor.

## Yöntem ve sınırlar

- **Kod:** yeni sürüm `9897f4a` üzerine commit'lenmemiş değişiklikler.
  Eski sürüm `git archive 9897f4a`; ölçüm programının kaynağı iki sürümde
  ortak.
- **Corpus:** aynı 50k Türkçe payload (SHA ölçüm öncesi ve sonrası aynı),
  500'lük 100 `commit(Vec)` batch'i.
- **Akış:** 8 kol, ABBA + BAAB. Her kol:
  - yeni bir `data/benchmark-work/fdb-ingest-tmp` klasörüne ingest,
    `maintain_idle` ve türetilmiş önbellekler;
  - ayrı bir süreçte sealed açılış, strict açılış ve 8 tur × 41 ilk sayfa
    sorgusu;
  - klasörün silinmesi.
- **Önbellek durumu:** OS önbelleği sıcak, boşaltma yok.
- **RAM:** Windows süreç sayacı (private commit). Toplam süreç belleği
  olarak sunulmuyor.
- **Ölçülmedi:** churn, eşzamanlı yük, soğuk açılış, 256 KiB'a yakın
  belgelerle yazma.

## Değişmeyenler

- **Disk biçimi:** `.fdb`, `.ready`, `.idx` ve türetilmiş önbellekler
  aynı; 0.1 fixture'ları değişmedi.
- **C ABI:** C imzaları ve davranışı değişmedi. Önceden de akış yolunu
  kullanıyordu; artık `commit` ve `poll_maintenance` adlarıyla çağırıyor.
