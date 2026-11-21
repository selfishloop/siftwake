# SEG05 ve blok yazımlı SEG06 — 8 kol, 50k ingest

21 Kasım. İki ikili de `d659c62`'den derlendi:

- **SEG05:** bayrak kapalı.
- **SEG06:** `experimental-compressed-postings` açık; blok başına toplu yazım.

Kollar ABBA + BAAB; değerler 4 kolun medyanı. Her kol boş geçici klasöre 50k
akışlı ingest yaptı (500 belge/commit, `maintain_idle`); klasör her koldan
sonra silindi. Sekiz kolun her biri kendi biçiminde aynı indeks baytlarını
yazdı (SEG05: 133.343.327 B, SEG06: 54.509.733 B; aynı SHA-256'lar).

Önceki adımlar:

- [SEG05 ve SEG06, 8 kol + 41 sorgu](COMPRESSED-POSTINGS-ABBA-50K-20261121.md)
- [Blok başına toplu yazım](COMPRESSED-POSTINGS-BLOCKWRITE-50K-20261121.md)

## Sonuç

| Ölçüm | SEG05 | SEG06 |
| --- | ---: | ---: |
| **Disk** | 308,34 MB | **229,50 MB** (−%25,6) |
| Toplam ingest | 16,89 s | 16,59 s (−%1,8) |
| Yazma, 100 commit | 13,10 s | 12,85 s |
| Bakım | 3,72 s | 3,62 s |
| Süreç CPU | 21,00 s | 20,51 s (−%2,3) |
| Commit p50 / p95 / max | 128 / 146 / 264 ms | 125 / 145 / 252 ms |
| Tepe private commit (OS, süreç ömrü) | 17,79 MiB | 17,78 MiB |
| Açılış | 10,7 ms | 10,6 ms |
| `olduğu` ilk 50 | 3,0 ms | 3,0 ms |
| Nadir AND ilk 50 | 73,5 ms | 76,9 ms (+%4,7) |

Yan yana çiftlerde SEG06 − SEG05:

| Çift | Toplam | CPU | Commit p95 |
| --- | ---: | ---: | ---: |
| 1 | −402 ms | −1.062 ms | −5 ms |
| 2 | −368 ms | −750 ms | −2 ms |
| 3 | +52 ms | −47 ms | 0 ms |
| 4 | −630 ms | −266 ms | 0 ms |

[Ham ingest](benchmarks/compressed-postings-seg05-vs-blockwrite-50k-20261121/ingest.jsonl) ·
[İndeks özetleri](benchmarks/compressed-postings-seg05-vs-blockwrite-50k-20261121/idx-digests.jsonl) ·
[Koşu kimliği](benchmarks/compressed-postings-seg05-vs-blockwrite-50k-20261121/status.json) ·
[Script](benchmarks/compressed-postings-seg05-vs-blockwrite-50k-20261121/run.ps1)

## Değerlendirme

- **Ingest bedeli bu koşuda yok.** SEG06 toplamda ve CPU'da SEG05'ten biraz
  hızlı. Dört çiftin üçünde toplam, dördünde CPU daha düşük. Commit p95 aynı.
  RAM aynı.
- **Önceki ölçümle çelişki.** İlk 8 kollu ölçümde (eski kodlayıcı) SEG06
  ingest +%6, CPU +%10 idi. Blok yazımı kendi ölçümünde CPU'yu %3,2
  düşürdü; bu, farkın tamamını açıklamıyor.
  - İlk ölçümde makine belirgin yavaştı (SEG05 toplam 21,95 s, bu koşuda
    16,89 s).
  - Yavaş makinede kodlama maliyeti daha görünür olmuş olabilir. SEG06'nın
    79 MB daha az indeks yazması da hızlı makinede daha çok kazandırıyor
    olabilir.
  - Bunu ayırmadım. Güvenli okuma: SEG06'nın ingest bedeli 0 ile +%6 arası;
    makine durumuna bağlı.
- **Nadir AND +%4,7.** Blok önbelleği ölçümündeki +%5 ile tutarlı. Kalan
  tek ölçülür okuma bedeli bu; 41 sorgu p95 toplamında görünmüyordu (+%0,8 /
  +%3).

## Varsayılana alma için durum

| Koşul | Durum |
| --- | --- |
| Disk kazancı | Var: indeks −%59, toplam −%26 |
| 41 sorgu p95 ve sonuç eşitliği | Geçti (önceki 8 kollu ölçüm, okuma kodu aynı) |
| Ingest, commit, RAM | Bu koşuda gerileme yok; önceki koşuda +%6 |
| Karışık sürüm: SEG05 run'ları olan veritabanında bayrak açıkken ingest ve merge | **Açık** — yalnız birim testlerde |
| SEG06 dosyalarında kesme, bit değişikliği ve süreç sonlandırma testleri | **Açık** |
| Sürüm ve geri dönüş planı (eski sürümün SEG06 okuyamaması) | **Açık** — onaya sunulacak |

## Ölçüm sınırları

- Yalnız ingest. 41 sorgu bu koşuda tekrarlanmadı; okuma kodu önceki 8 kollu
  ölçümden beri değişmedi.
- Sıcak cache; soğuk açılış yok.
- Sözlük ve sıralama kapalı.
- 4R, churn ve küçük commit yükü yok.
- RAM değerleri harness sürecinin Windows private commit sayacı.
