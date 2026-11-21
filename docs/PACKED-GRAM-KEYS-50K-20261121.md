# Kurucu gramları paketli anahtarla — 50k akışlı ingest

21 Kasım. Varsayılan derleme değişti. Kaynak, indeks ve manifest biçimleri
aynı. Önceki adım: [kurucu gram ekleme](POSTING-INSERT-50K-20261121.md).

## Sonuç

İlk 50.000 cap200k belgesi, 500 belge/commit, sonunda `maintain_idle`.
8 kol: ABBA + BAAB (A = `b820137`, B = yeni). Her kol boş geçici klasöre
yazdı, klasör koldan sonra silindi. Değerler 4 kolun medyanı.

| Ölçüm | Önceki | Yeni |
| --- | ---: | ---: |
| **Toplam** | 32,42 s | **28,81 s** (−%11) |
| Yazma, 100 commit | 23,57 s | **19,52 s** |
| Bakım (`maintain_idle`) | 8,85 s | 9,29 s |
| **Süreç CPU** | 44,18 s | **36,45 s** (−%17) |
| **Commit p50** | 242,4 ms | **179,0 ms** |
| Commit p95 | 280,3 ms | 251,1 ms |
| **Commit max** | **399,3 ms** | 922,6 ms (625–1.113) |
| Tepe private commit, örneklenmiş | 16,21–18,64 MiB | 15,70–16,89 MiB |
| Tepe private commit, süreç ömrü | 17,77–18,86 MiB | 17,76–17,83 MiB |
| Disk, son run sayısı, sorgu sonuçları | 307,74 MB, 3, 50/17 | aynı |

- **Toplam dört yan yana çiftin dördünde kısaldı:** −3,37, −5,28, −2,47,
  −7,06 s.
- **RAM:** tepe biraz düştü.
- **Commit max dört çiftin dördünde yükseldi:** +547, +699, +531, +178 ms.
  - Neden: gram aşaması hızlanınca (`stream.stage_frame` ~130 → ~60 ms)
    run'lar 20 sınırına yeniden daha çabuk ulaşıyor.
  - İzde max'ı tek bir merge beklemesi belirliyor (`merge.join` 489 ms).
- **Makine:** koşu boyunca hızı değişti. Aynı yeni sürüm bu koşuda 28,8 s,
  sonraki koşuda 21,5 s yazdı. Karşılaştırma aynı koşudaki kollar arasındadır.

[Ham sonuçlar](benchmarks/packed-gram-keys-50k-20261121/ingest-vs-base.jsonl) ·
[İz](benchmarks/packed-gram-keys-50k-20261121/trace-packed-keys.jsonl)

## Neden

Kurucu yolu gram başına üç iş yapıyordu:

1. Paketli u64 anahtarları çıkarmak.
2. Her gramı `String`'e çevirip `BTreeSet<String>`'e koymak. 50k belgede
   ~23 milyon tahsis.
3. Kurucu sözlüğünde string'i hash'leyip karşılaştırmak.

Kurucu indeksi gramları yalnız run yazılırken, sırayla ve tekil olarak
okuyor; o noktada gram sayısı commit başına on binler düzeyinde.

## Değişiklik

- **Paketli anahtar baştan sona.**
  - Kurucu modunda (`add_builder`) başlık ve gövde gramları paketli u64
    anahtar olarak çıkarılıyor ve sıralı birleştiriliyor.
  - Kurucu sözlüğüne de u64 olarak giriyor.
  - `String`'e yalnız run yazılırken, tekil gram başına bir kez çevriliyor.
- **Sıra korunuyor.**
  - Anahtar üç 21 bitlik kod noktasından oluşuyor, sayısal sırası UTF-8 string
    sırasıyla aynı. UTF-8 kod noktası sırasını koruyor ve öneksiz.
  - Bayt hesabı gramın UTF-8 uzunluğuyla yapılıyor.
- **Gövde cache'i atlanıyor.** Kurucu yolu katlanmış metne ihtiyaç duymuyor.
- **Diğer yollar aynı.** Sorgu ve delta indeksleri `String` yolunu
  kullanmaya devam ediyor.

[İndeks](../src/index.rs) · [Paketli gramlar](../src/index/packed_grams.rs) ·
[Kurucu sözlüğü](../src/index/builder_grams.rs)

## Run sınırı 24 denendi, bırakıldı

8 kol, ikisi de yeni sürüm; makine bu koşuda hızlıydı.

| | Sınır 20 | Sınır 24 |
| --- | ---: | ---: |
| Toplam | 21,51 s | 21,78 s |
| Bakım | 7,35 s | 8,23 s |
| Commit p50 / p95 | 125,6 / 166,9 ms | 126,0 / 160,6 ms |
| Commit max | 653,5 ms | 613,0 ms |

24 max'ı ancak 40 ms düşürdü, bakımı 0,9 s uzattı. Sınır 20 kaldı. Max'ın
kalan kaynağı merge'lerin yazma hızına yetişememesi; sınırı büyütmek bunu
çözmüyor.

[Sınır karşılaştırması](benchmarks/packed-gram-keys-50k-20261121/ingest.jsonl)

## Doğrulama

- **Yeni testler:**
  - İndeks eşitliği: 400 belge, iki kapsam, 1.024 bayt eşiğinin altında ve
    üstünde gövdeler, Türkçe/Unicode/null/en yüksek kod noktası. Kurucu yolu
    ile sıralı harita yolu `visit_terms`'te aynı terimleri ve posting id'lerini
    veriyor.
  - Kurucu sözlüğü: 1–4 baytlık UTF-8 kod noktalarıyla sayısal anahtar sırası
    string sırasıyla aynı. Posting'ler ve bayt hesabı aynı.
- **Paketler,** geçti / kaldı / ignored:
  - sıralama: **264 / 0 / 20**
  - varsayılan: **246 / 2 / 17**. Kalan ikisi bilinen, paylaşılan bütçe havuzu
    yüzünden zamanlamaya duyarlı testler.
- `cargo fmt --check` ve beş profilde Clippy `-D warnings` geçti.

[Loglar](benchmarks/packed-gram-keys-50k-20261121/)

## Açık işler

- **Commit max (~0,6–0,9 s):** merge beklemesinden geliyor. Merge iş hacmi
  veya beklemeyi bölme açık.
- **Bakım:** 9,3 s.
- **Ingest sırasında sorgu:** run sayısı 20'ye kadar çıkıyor; o sıradaki sorgu
  süresi ölçülmedi.
- **Bu turda ölçülmeyenler:** küçük commit'ler, WAL katmanı, churn, 4R ve
  soğuk cache.
- **RAM sayacı:** değerler harness sürecinin Windows private commit
  sayacıdır.
