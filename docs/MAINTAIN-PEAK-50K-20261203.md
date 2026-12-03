# Büyük belgelerden sonra bakımın bellek tepesi — 3 Aralık

Soru: [üç motor RAM ölçümünde](THREE-ENGINE-RAM-50K-20261203.md) 2/8/32 MiB
belgelerden sonraki bakım 66,5 MiB tepe yaptı (Tantivy ve SQLite 3,5 MiB).
Neden?

Not: Tantivy kolu bu adımda yalnız birleşme iş parçacıklarını bekliyor; ortada
iş olmadığı için 4–5 ms ve 3,5 MiB. Karşılaştırma eşit iş değil. SQLite kolu
kendi bakımını yapıyor.

## Düzenek

- Prob: bench aracının kopyası,
  [`instrument.mjs`](benchmarks/maintain-peak-20261203/instrument.mjs) ile:
  - `maintain_idle` aşamalarına zaman damgalı `PHASE` satırları;
  - `large-maintain` adımında 2 ms'de bir private commit örneği.
  - Yalnız ölçüm içindir, repoda yok.
- Akış ([`run.ps1`](benchmarks/maintain-peak-20261203/run.ps1)): 50k seed,
  `large 0/1/2`, `large-maintain`. Slot `data/benchmark-work/fdb/large-comparison`,
  her koşudan sonra boşaltıldı.
- Aşama özeti: [`phases.mjs`](benchmarks/maintain-peak-20261203/phases.mjs).
- Önce (`2388AFE9…`) ve sonra (`2151537A…`) ikilileri, aynı oturumda sırayla
  önce, sonra, önce, sonra.

## Kaynak

Önce ikilisinde, aşama başına en yüksek private commit (MiB):

| Aşama | Süre | Tepe |
| --- | ---: | ---: |
| Açılış | ~25 ms | 33,3 |
| Birleştirme (merge) | ~180 ms | 33,5–33,6 |
| Yayım + mühürleme (sıkı kontrol) | ~245 ms | 34,3–34,7 |
| Türetilmiş indeksler (gram dosyası, mtime sırası) | ~480–500 ms | **66,8–67,1** |

- Tepe, bakımdan sonra kurulan türetilmiş indekslerde. Merge'ün yazdığı run
  kelime sözlüğünü taşıyor; eksik olanlar gram dosyası (belge okumaz) ve mtime
  sıra önbelleği.
- Sıra önbelleği (`order::build`, `order::build_fields`) her belgeyi
  `read_document` ile tam okuyordu. Yalnız `mtime` alanı için 32 MiB'lık
  belgenin saklanan baytları (32 MiB, OFF1) ve `to_document`'in kopyaladığı
  metin (32 MiB) aynı anda bellekteydi.

## Düzeltme

- `DiskIndex::read_fields`: `read_document` ile aynı kontroller (CRC, anahtar,
  sürüm), ama yalnız alanları çözüyor; başlık ve metin kopyalanmıyor
  (`payload::View::fields`). Eski (JSON) gövdeli run'larda `read_document`'e
  düşüyor.
- `order::build` ve `order::build_fields` bunu kullanıyor.
- Disk biçimi değişmedi; sonuç dosya baytları aynı (223.409.100 B).
- Test `read_fields_matches_read_document_and_checks_the_payload`: kısa,
  LZ4'lü ve 1 MB'lık belgede alanlar `read_document` ile aynı, mühürlü açılıştan
  sonra bozulan bir gövde baytı reddediliyor. CRC kontrolü kaldırılınca test
  düşüyor (mutasyon).
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, tam test
  (326 geçti, 22 yok sayıldı).

## Ölçüm

| | Önce | Sonra |
| --- | ---: | ---: |
| Bakım tepe private (bench JSON) | 66,8–67,2 MiB | **34,8–34,9 MiB** |
| Türetilmiş indeks aşaması tepesi | 66,8–67,1 MiB | 34,7–34,8 MiB |
| Bakım süresi | 1.007–1.035 ms | 999–1.000 ms |

Loglar: `before1/`, `after1/`, `before2/`, `after2/` (`maintain.jsonl`,
`maintain.stderr`, `phases.txt`).

## Kalan

- Tepe artık ~34 MiB ve dört yerde aynı: açılış, merge, mühürleme, sıra
  önbelleği. Her biri 32 MiB'lık belgenin bir tam kopyasını (saklanan baytlar,
  CRC için) bir anda tutuyor. Daha aşağısı için gövdeyi parça parça okuyup
  CRC'yi akışla hesaplamak gerekir; dört yolda ayrı iş, ölçülmedi.
- Açılıştaki 33 MiB'ın hangi okumadan geldiği ayrıca bakılmadı.
- Türetilmiş aşamanın ~490 ms'i (bakımın yarısı) değişmedi; süresi bu işin
  konusu değildi.
- Ölçülmeyenler: soğuk cache, eşzamanlı yük, Linux, light WAL kolu,
  `sorted_fields` ile ek alan önbellekleri (aynı yol, ayrı ölçülmedi).
