# Sıkıştırılmış posting (SEG06) — blok başına toplu yazım, 8 kol, 50k

21 Kasım. Bayrak `experimental-compressed-postings` açık; iki kol da SEG06
yazıyor.

| Kol | Kodlayıcı |
| --- | --- |
| **Önce** | `56c81cb`: her id için ayrı `write_all` |
| **Sonra** | 128 id'lik bloğu yığında biriktirip tek çağrıyla yazıyor; kısa listede tablo için hiç heap ayırmıyor |

- **Biçim aynı.** Sekiz kolun hepsinde üç `.idx` dosyası, 54.509.733 bayt ve
  aynı SHA-256.
- **Okuma kodu değişmedi,** bu yüzden yalnız ingest ölçüldü.

Önceki ölçüm: [SEG05 ve SEG06, 8 kol](COMPRESSED-POSTINGS-ABBA-50K-20261121.md).

## Sonuç

Kollar ABBA + BAAB; değerler 4 kolun medyanı. Her kol boş geçici klasöre 50k
akışlı ingest yaptı (500 belge/commit, `maintain_idle`); klasör her koldan
sonra silindi.

| Ölçüm | Önce | Sonra |
| --- | ---: | ---: |
| Toplam ingest | 17,12 s | **16,68 s** (−%2,6) |
| Yazma, 100 commit | 13,22 s | 12,97 s (−%1,9) |
| Bakım | 3,90 s | 3,78 s (−%3,1) |
| **Süreç CPU** | 21,15 s | **20,48 s** (−%3,2) |
| Commit p50 / p95 / max | 129 / 149 / 261 ms | 127 / 145 / 247 ms |
| Tepe private commit (OS, süreç ömrü) | 17,78 MiB | 17,79 MiB |
| Açılış | 10,1 ms | 10,1 ms |
| Nadir AND / `olduğu` ilk 50 | 76,7 / 3,0 ms | 76,1 / 3,0 ms |
| Disk | 229,50 MB | aynı |

- **Toplam süre:** dört yan yana çiftin dördünde azaldı: −1,24, −0,28, −0,36,
  −0,24 s.
- **CPU:** "sonra" kolunun en yüksek CPU'su (20,70 s), "önce" kolunun en
  düşüğünden (20,97 s) az.
- **RAM:** OS'nin süreç ömrü tepesi iki kolda aynı (17,77–17,81 MiB). 10 ms
  örneklemeli yazma fazı tepesi "sonra" kolunda +0,75 MiB görünüyor. Ömür
  tepesi değişmediği için bunu örnekleme anına bağlıyorum; kodlayıcının ek
  belleği posting başına yığında 640 bayt.

[Ham ingest](benchmarks/compressed-postings-blockwrite-50k-20261121/ingest.jsonl) ·
[İndeks özetleri](benchmarks/compressed-postings-blockwrite-50k-20261121/idx-digests.jsonl) ·
[Koşu kimliği](benchmarks/compressed-postings-blockwrite-50k-20261121/status.json) ·
[Script](benchmarks/compressed-postings-blockwrite-50k-20261121/run.ps1)

## Değerlendirme

- **SEG05'e kalan fark.** Önceki ölçümde SEG06'nın ek CPU'su +2,9 s
  (+%10) idi. Bu değişiklik ~0,7 s geri aldı; kabaca dörtte biri.
- **Makine hızı.** Bu koşuda makine önceki ölçümden belirgin hızlıydı
  (SEG06 toplam 23,4 s → 17,1 s). Mutlak süreler önceki raporla
  karşılaştırılmamalı; yalnız aynı koşudaki kollar karşılaştırılmalı.
- **Kalan maliyet:** id başına varint kodlama ve merge girdisinde varint
  çözme. Sonraki adım SEG05 ile aynı koşuda 8 kol: kalan farkı ölçmek ve
  varsayılan kararı için tabloyu tamamlamak.

## Testler

- **Yeni test:** blok tamponlu kodlayıcının çıktısı, id id yazan bağımsız bir
  referans kodlayıcıyla bayt bayt aynı. 1–5.000 id, dört boşluk ölçeği ve
  u32 aralığına yayılmış id'ler denendi.
- **Paketler,** geçti / kaldı / ignored:
  - bayrak açık: **255 / 1 / 18**
  - varsayılan: **248 / 1 / 18**
- **Kalan test:** `seals_of_merged_runs_are_reclaimed`. SEG06 kodu
  devrede olmayan varsayılan profilde de, `56c81cb` kodlayıcısıyla da aynı
  şekilde kalıyor. Derlemeden sonraki ilk koşuda geçip sonrakilerde kalıyor:
  `maintain_idle` birleştirilecek grup bulmuyor. Bu değişiklikle ilgisiz;
  açık işlere eklendi.
- **Statik kontroller:** `cargo fmt --check`; Clippy `-D warnings` varsayılan,
  bayrak, bayrak + sıralama ve `diagnostic-timing` + bayrak profillerinde
  temiz.

## Ölçüm sınırları

- Yalnız ingest; 41 sorgu koşulmadı (okuma kodu ve indeks baytları aynı).
- Sıcak cache; soğuk açılış yok.
- Sözlük ve sıralama kapalı.
- 4R, churn ve küçük commit yükü yok.
- RAM değerleri harness sürecinin Windows private commit sayacı.
