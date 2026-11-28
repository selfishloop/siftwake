# Kelime sözlüğü (SWWRD003): 50k ölçüm — 28 Kasım

[Plan](WORD-DICTIONARY-PLAN-20261128.md). Loglar:
[word-dictionary-20261128](benchmarks/word-dictionary-20261128/).

## Sonuç

Sözlük artık boşluktan değil, harf/rakam olmayan her karakterden bölüyor.
Prefix ve Word sorgusu sözlükte tek bir yan yana aralık; dağınık token kalmadı.

- **Prefix:** ilk sayfa + 50 tam belge medyan toplamı 35,4 → 16,0 ms (−%55).
  Tek sonuç/anahtar sorguları %28–85 hızlı.
- **Word:** aynı toplam 34,1 → 12,6 ms (−%63).
- **Substring:** 571 → 557 ms. Toplam belge doğrulamasında; tek sonuç
  sorguları %29–72 hızlı. "ve" ve "id" bu modda sözlüğü kullanmıyor
  (0,02 ms, değişmedi).
- **Sonuçlar aynı:** üç modda, 80 varyantın hepsinde toplam ve hit sayısı
  eski sözlükle eşit.
- **Disk:** sözlük 78,0 → 47,6 MB, DB 300,9 → 270,5 MB (Tantivy 128,4 MB).
- **Yükleme:** 50k seed 22,6/23,2 → 22,7/21,2 s; türetilmiş kurulum
  4,3–4,5 → 3,5 s. Seed tepe private commit 17,9/18,5 → 19,3/18,2 MiB
  (fark gürültü düzeyinde).

## Tantivy ile aynı oturumda (Prefix)

| Sorgu | İlk sayfa, 50 tam belge (T → S) | Limit 1, anahtar (T → S) |
| --- | ---: | ---: |
| furlong | 0,05 → 0,10 | 0,02 → 0,07 |
| joseph | 0,77 → 0,64 | 0,03 → 0,08 |
| sanat | 1,34 → 0,91 | 0,16 → 0,24 |
| olduğu | 1,22 → 1,02 | 0,11 → 0,36 |
| büyük | 1,57 → 1,07 | 0,25 → 0,35 |
| ilçesine köyleri | 0,38 → 0,53 | 0,06 → 0,18 |
| kısım dişli | 0,53 → 0,36 | 0,08 → 0,18 |
| kendisine çıkacağını | 0,53 → 0,37 | 0,04 → 0,18 |
| id | 1,36 → 0,92 | 0,42 → 0,36 |
| ve | 2,69 → 1,07 | 2,02 → 0,15 |

İlk sayfa + 50 tam belge medyan toplamı: **Tantivy 23,1, Siftwake 16,0 ms.**
Tam sayım + 50 belgede de Siftwake 10 sorgunun 8'inde önde. Yalnız anahtar ve
tek sonuç isteyen sorgularda Tantivy hâlâ önde (0,02–0,11'e karşı
0,07–0,36 ms): sözlük planlaması birkaç konumsal okuma yapıyor, Tantivy mmap
kullanıyor.

## Büyük belge kıyası, SWWRD003 ile yeniden

Aynı `run.ps1` ([önceki rapor](LARGE-COMPARISON-50K-20261128.md)), aynı 41
sorgu × ilk sayfa ve tam sayım, 2 blok × 12 örnek, her sayfa bağımsız modele
karşı kontrol edildi. Loglar:
[large-comparison](benchmarks/word-dictionary-20261128/large-comparison/).

Bu oturumda makine sabahki koşudan yavaştı: Tantivy'nin kendi sayıları da
kötüleşti (seed 10,8 → 15,3 s, Prefix ilk sayfa 33,2 → 38,8 ms). Bu yüzden
karşılaştırma aynı oturumdaki iki motor arasında yapılmalı.

**Sorgu başına medyanların toplamı (p95 toplamı), ms:**

| Tur | Siftwake ilk sayfa | Tantivy ilk sayfa | Siftwake tam sayım | Tantivy tam sayım |
| --- | ---: | ---: | ---: | ---: |
| Prefix | **27,5 (38,6)** | 38,8 (49,2) | **30,2 (42,3)** | 42,5 (53,7) |
| Word | **24,7 (42,0)** | 34,6 (45,6) | **25,2 (42,0)** | 37,3 (50,3) |
| Prefix, büyük belgelerle | **459,8 (569,8)** | 1.109,2 (1.318,5) | **465,5 (571,7)** | 1.108,1 (1.330,6) |
| Word, büyük belgelerle | **380,8 (487,0)** | 1.101,1 (1.260,2) | **383,2 (485,0)** | 1.103,4 (1.266,9) |

Sabahki koşuda (SWWRD002) Prefix ilk sayfa 59,1'e karşı 33,2, Word 57,7'ye
karşı 26,7 ms'ydi. Siftwake'in daha hızlı olduğu vaka: Prefix'te 82'nin 60'ı
(önce 6), Word'de 52'si (önce 2).

- **İki kelimeli sorgularda ~2 ms tabanı kalktı:** "kısım dişli" Word
  2,14 → 0,25 ms (Tantivy 0,08), "ilçesine köyleri" 2,27 → 0,69 ms (0,57).
- **Sık kelimede tam sayım:** "ve" Word 8,28 → 0,95 ms (Tantivy 1,76), "id"
  4,15 → 1,00 ms (1,55).
- **Tantivy'nin önde kaldığı vakalar** küçük farklar: en büyüğü
  "İnternetten hazinem" 0,22–0,24'e karşı 0,05–0,07 ms ve "ilçesine köyleri"
  Prefix'te 0,71'e karşı 0,65 ms; fark vaka başına ≤ 0,6 ms.
- **Değişmeyenler:** Disk 270,5'e karşı 128,4 MB. Yükleme Siftwake 30,2/31,6 s,
  Tantivy 15,3/15,5 s (2 kat). Okuyucu hazır 26–30 ms'ye karşı 4–5 ms.
  Yükleme tepe private commit 19,6'ya karşı 42,9 MiB. Büyük belge yazarken
  motor payı 32 MiB'lık belgede 37,6'ya karşı 250 MiB. Hafif WAL katmanı
  tekli güncellemede görünür olana kadar 2,2 ms, varsayılan 49 ms, Tantivy
  60 ms.
- **Tekrar:** Word blok 1'de Tantivy seed'i Windows "Access is denied" ile bir
  kez düştü, boş slotla yeniden başladı
  ([retries.log](benchmarks/word-dictionary-20261128/large-comparison/word/retries.log)).
- Motor: `d8bd499` + commit edilmemiş SWWRD003 değişiklikleri; ikili SHA
  `plan.json` içinde. Sıcak cache, tek süreç.

## Yöntem ve sınırlar

- Önceki ikili: toplu okumalı SWWRD002 (`d8bd499` + toplu okuma). Yeni:
  SWWRD003. Sözlük sürümü farklı olduğu için her kol kendi seed'iyle ölçüldü:
  eski, yeni, eski, yeni; her seed sonrası dosyalar ısıtıldı. Prefix 30 tekrar,
  iki turun medyan ortalaması; Word ve Substring yalnız ilk turda, 10 tekrar.
- Tantivy 0.27.0 aynı araçla, aynı oturumda, 30 tekrar × 2.
- Sıcak cache, tek süreç, 50k trwiki corpus (SHA `881756DA…CF12`), 3 run.
- Ölçülmedi: soğuk cache, eşzamanlı yazma altında arama, SQLite.
- Noktalama içeren terimler ("a-b", "ka'") sözlüğü artık kullanmıyor; trigram
  yoluna düşüyorlar, ayrıca ölçülmedi.

## Testler

- Kelime, önek ve alt dize planları belge taramasıyla aynı slotlar
  (`word_and_prefix_plans_match_a_scan_of_the_run`,
  `windowed_dictionary_reads_match_bisection_and_a_scan`).
- SWWRD002 ve SWWRD004 etiketli dosyalar yok sayılıyor, sonuçlar aynı,
  yeniden kurulum SWWRD003 yazıyor (`unknown_dictionary_version_is_ignored`).
- Bozuk, eski ve kısaltılmış sözlük sonuç değiştirmiyor; kurulum sırasında
  süreç sonlandırma trigram yolunda bırakıp geçici dosyaları temizliyor
  (mevcut testler, yeni formatla geçti).
- Tam test paketi, `cargo fmt --check`, `cargo clippy --all-targets -- -D
  warnings` temiz. `.fdb`/`.ready` ve 0.1 fixture'ı değişmedi.
