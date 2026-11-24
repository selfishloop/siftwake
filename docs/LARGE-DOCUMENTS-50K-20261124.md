# Büyük belge desteği (32 MiB) — testler ve ölçüm

24 Kasım. Tasarım ve kararlar: [plan](LARGE-DOCUMENTS-PLAN-20261124.md).

## Sonuç

Belge sınırı **256 KiB'tan 32 MiB'a** çıktı ve her yolda aynı:
- `commit`, sahipli yol ve okuma doğrulaması;
- indeks kayıt kontrolleri;
- C ABI (anahtar ve alanlar için 4 KB pay bırakılarak).

Sınır aşılınca `Invalid` dönüyor; mesaj belgenin anahtarını, boyutunu ve
sınırı söylüyor, commit'in hiçbir parçası yazılmıyor. Disk düzeni değişmedi.
2 MiB'tan büyük bir belge alan veritabanı manifest sürüm 4 ile yayınlanıyor.

**Normal belgelerde gerileme yok.** 50k, 8 kol, `14a8b5a` ile:

| 4 kol medyanı | Önce | Sonra | Oran |
| --- | ---: | ---: | ---: |
| Ingest toplamı | 22.310 ms | 22.072 ms | 0,989 |
| 100 commit | 14.067 ms | 14.263 ms | 1,014 |
| Commit p95 | 153,4 ms | 156,8 ms | 1,022 |
| Bakım + önbellekler | 7.831 ms | 7.772 ms | 0,992 |
| Ingest tepe private commit | 18,42 MiB | 18,39 MiB | 0,999 |
| Sealed / strict açılış | 6,57 / 166,2 ms | 6,34 / 165,6 ms | 0,97 / 1,00 |
| 41 ilk sayfa sorgusu, p95 toplamı | 156,0 ms | 156,5 ms | 1,004 |
| Okuma tepe private commit | 17,80 MiB | 17,76 MiB | 0,998 |

- **Kabul (%5):** bütün kalemler içinde.
- **Sonuçlar:** sayfalar ve indeks boyutu (129.583.598 bayt) sekiz kolda
  aynı.

**Tek büyük belge.** Ayrı bir süreçte, çağıranın belgesi dahil:

| Belge | Commit | Tepe RAM, commit | Tepe RAM, önbellek kurulumu | Önbellek kurulumu | Arama (eşleşen) | `get` | Merge (2 belge) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 2 MiB | 94 ms | 17,8 MiB | 17,8 MiB | 181 ms | 1 ms | 1 ms | 444 ms |
| 8 MiB | 224 ms | 22,8 MiB | 34,4 MiB | 638 ms | 5 ms | 4 ms | 1.447 ms |
| 32 MiB | 723 ms | 73,1 MiB | 95,2 MiB | 2.450 ms | 18 ms | 18 ms | 5.242 ms |

- **Commit:** 32 MiB'lık belgede tepe 73 MiB. Bunun 37 MiB'ı çağıranın kendi
  belgesi, yaklaşık 36 MiB'ı motorun. Plandaki "çağıran hariç ≤ 64 MiB"
  hedefinin içinde. Bu yüzden kodlanmış kopyayı kaldırma adımı gerekmedi ve
  yapılmadı.
- **İndeks kurucusu:** büyüme metinle doğrusal değil. 32 MiB'lık metinde
  6,7 MiB ([builder-cost.jsonl](benchmarks/large-documents-20261124/builder-cost.jsonl)).
  Bu, planın basit kabul kuralını (a) seçtirdi; diske döken kurucuya gerek
  kalmadı.
- **Türetilmiş önbellekler:** ilk ölçümde sözlük kurulumu 32 MiB'lık belgede
  tepe 167 MiB'a çıkıyordu. Nedeni belgenin bütün kelimelerini önce bir
  listeye toplamasıydı. Liste artık iki katına çıkan turlarla tekilleştiriliyor
  ve tepe 95 MiB.
  - Sözlük sonucu aynı.
  - 64 bin kelimeden kısa normal belgeler eskisi gibi tek sıralamayla
    işleniyor.
  - Kurulum süresi 32 MiB'lık belgede 1,8'den 2,45 s'ye çıktı.

**Büyük belgeler aramayı yavaşlatıyor.** Bu, en kötü durum düzeneği. 50k'nın
üstüne 2, 8 ve 32 MiB'lık belgeler aynı koleksiyona ve anahtar sırasında en
öne eklendi; böylece ilk sayfalar onları ilk doğruluyor. 2 kolun medyanı:

| | 50k | 50k + büyük belgeler |
| --- | ---: | ---: |
| 41 ilk sayfa, p95 toplamı | 156,5 ms | **1.330 ms** (8,5×) |
| En yavaş sorgu, p95 | 84,0 ms | 156,1 ms |
| Okuma tepe private commit | 17,8 MiB | **116,0 MiB** |
| Sealed açılış | 6,3 ms | 8,4 ms |

- **Nedeni:** aday bir belgede metnin gerçekten geçtiğini doğrulamak için
  belgenin tamamı okunuyor. Sonuç sayfası da belgelerin tam metnini
  döndürüyor.
- **Planın kararıyla bu işte değiştirilmedi,** yalnız ölçülüp
  [Limits](ENGINE.md#limits) tablosuna yazıldı. Açık işlere iki madde
  eklendi: büyük belgede doğrulamanın tüm belgeyi okumaması, ve metni dönmeyen
  ya da kısaltılmış sonuç seçeneği.

[Özet](benchmarks/large-documents-20261124/summary.txt) ·
[Tek belge ölçümü](benchmarks/large-documents-20261124/commit-probe.txt) ·
[Ham veriler](benchmarks/large-documents-20261124/) ·
[Koşu](benchmarks/large-documents-20261124/run.ps1)

## Bulunan ek sınırlar

Plan dört sınır sayıyordu. Uygulama sırasında okuma tarafında beş sabit daha
çıktı. Hepsi aynı sabite bağlandı: `MAX_DOCUMENT_BYTES` ve
`MAX_RECORD_BYTES` = belge + 128.

| Yer | Eski | Belirtisi |
| --- | ---: | --- |
| WAL girdisi doğrulama (`format/native_check.rs`) | 4 MiB | 8 MiB'lık belgede "binary checkpoint entry bounds" |
| Payload okuma, başlık + metin (`payload.rs`) | 2 MiB | 8 MiB'lık belgede "document exceeds text/field/link limits" |
| İndeks kayıt uzunlukları (`segment.rs`, `segment/compact.rs`, `segment/paged.rs`, `segment/streaming.rs`) | 4 MiB + 128 | Strict açılış ve indeks okuma |
| C ABI (`capi/src/batch.rs`) | 256 KiB | Başlık + metin |

**Uyumluluk işaretinin eşiği:** eski sürümler okuma sırasında başlık + metni
2 MiB ile sınırlıyor. Bu yüzden işaret, kodlanmış boyutu 2 MiB'ı aşan ilk
belgede konuyor. Bu temkinli bir eşik: 2–4 MiB arası belgeleri de kapsıyor.

## Testler

| Profil (`-p … --no-fail-fast`) | Geçti / kaldı / ignored |
| --- | --- |
| Varsayılan | **301 / 0 / 24** |
| `bounded-engine` + `sealed-open` | **265 / 0 / 19** |
| Aynısı + SEG06 + sözlük | **282 / 0 / 20** |
| `--no-default-features` | **121 / 0 / 5** |
| C ABI | **8 / 0 / 1** |

**Statik kontroller:**

- `cargo fmt --check`.
- Clippy `-D warnings`: dört profil, workspace ve `tools/native_tantivy`.
- `tools/native_sqlite`: `cargo check --bins`.

**Yeni testler:** [tests/large_documents.rs](../tests/large_documents.rs)

- **Sınırlar:**
  - 1 KB, 255 KiB, 256 KiB + 1, 2 MiB, 8 MiB ve 32 MiB − 4 KB kabul
    ediliyor;
  - 32 MiB + 1 reddediliyor. Mesajda anahtar ve sınır var; aynı commit'teki
    küçük belge de yazılmıyor;
  - 64 MiB'lık çerçeveyi aşan commit reddediliyor;
  - `commit_chunked`'ta önceki parçalar korunuyor.
- **Model eşitliği:** 3, 6 ve 4 MiB'lık belgeler; üzerine yazma, silme,
  merge, anlık görüntü, sealed / strict / deferred açılış.
- **Manifest:**
  - küçük belgelerle sürüm 3;
  - 2 MiB'tan büyük ilk belgede sürüm 4;
  - silme ve yeniden açılış sonrası sürüm 4 kalıyor;
  - sahipli yol da işaretliyor.
- **Kesilme:** 5 MiB'lık WAL çerçevesinin 66 noktasında. Her kesimde önceki
  commit'e dönülüyor; yarım belge görünmüyor.
- **Bozulma:**
  - 6 MiB'lık run'da üç bayt bozuluyor: strict açılış `Corrupt` dönüyor,
    sealed okuma `Corrupt` dönüyor; hiçbir zaman bozuk metin dönmüyor;
  - kesilmiş run açılışta reddediliyor.
- **Süreç sonlandırma:** CLI, 12 MiB'lık commit sırasında 9 farklı anda
  (0–320 ms) öldürülüyor. Her seferinde commit ya tamamen görünüyor ya hiç
  görünmüyor; önceki veri korunuyor.
- **Değişen testler:** yazma ve okuma doğrulamalarının uyumunu sınayan iki
  birim testi yeni sınırın çevresine taşındı. `binary_size_limit…` testi
  32 MiB + 1 ile çalışıyor.

**Eski sürümle uyumluluk:** iki CLI ile yapıldı:
[compat.mjs](benchmarks/large-documents-20261124/compat.mjs),
[sonuç](benchmarks/large-documents-20261124/compat.jsonl).

- **Yeni sürüm 3 MiB'lık belge yazınca:** eski sürüm (`14a8b5a`) açılışta
  reddediyor. Mesajı "corrupt database: invalid manifest active source";
  eski sürüm değiştirilemediği için yanıltıcı mesaj kalıyor.
- **Yalnız küçük belgeler varsa:** iki yönde de okunuyor.
- **Eski sürümün oluşturduğu veritabanı:** yeni sürüm okuyor; büyük belge
  ekleyince eski sürüm o veritabanını da reddediyor.
- **Yeni sürüm bilinmeyen bir manifest sürümünde** artık açık bir mesaj
  veriyor: "manifest version N is not supported by this release (3 or 4)".

## Yöntem ve sınırlar

- **Kod:** `14a8b5a` üzerine commit'lenmemiş değişiklikler. Eski sürüm
  `git archive 14a8b5a`; ölçüm programının kaynağı iki sürümde ortak.
- **Corpus:** aynı 50k Türkçe payload (SHA ölçüm öncesi ve sonrası aynı).
  Büyük belgeler ardışık corpus gövdelerinin bellekte birleştirilmesiyle
  üretildi; diske corpus yazılmadı (plan kararı 2).
- **Çalışma alanı:** yalnız geçici `data/benchmark-work/fdb-ingest-tmp`; her
  koldan sonra silindi.
- **Önbellek durumu:** OS önbelleği sıcak, boşaltma yok.
- **RAM:** Windows süreç sayacı (private commit). Toplam süreç belleği
  olarak sunulmuyor.
- **Ölçülmedi:**
  - 32 MiB'a yakın belgelerle churn ve eşzamanlı yazma;
  - büyük belgelerle soğuk açılış;
  - C ABI üzerinden büyük belge yazımının süresi; yalnız sınır testi var.
