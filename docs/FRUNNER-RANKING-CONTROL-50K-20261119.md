# Frunner sıralama kontrolü — eski 39 run ve temiz 3 run

Bu kontrol [önceki sıralama deneyi](FRUNNER-RANKING-DESIGN-50K-20261119.md) sonrasında iki farkı tek başına ölçer. Aynı slotta limit 50→200 ve aynı slot/limitte derleme profili değişimi. Eski ve yeni slot arasındaki fark ise anahtar kimliği, sıra, yerleşim ve belge durumu birlikte değiştiği için birleşik ölçümdür. Motor kodu ve varsayılanlar değişmedi.

## Düzen ve doğrulama

| Slot | Veri | Fiziksel durum |
| --- | --- | --- |
| Eski `benchmark-work/fdb` | `shared/texts`, ondalık ID, **10 bayt**. Mevcut [eski key üreticisi](../tools/bench_support/churn.rs:261) ve dönen her anahtar bunu doğruladı. **16 bayt** v2 taslağının hex ID uzunluğu. Bu koşuda 16 baytlık fiziksel kontrol yok. | 50.000 görünür belge, sequence 3101, 39 run, 1.804 delta anahtarı, 532.154.690 B. Churn yerleşimi. |
| Sıralama `benchmark-work/siftwake-ranking/db` | `frunner/files`, **33 bayt** ters mtime + hex ID, boş başlık ve sentetik mtime/size. | 50.000 görünür belge, sequence 500, 3 run, delta 0, 298.747.409 B. Temiz yerleşim. |

Aynı cap200k 50k öneki iki slotun başlangıç tabanı. Eski slot değişiklikleri ve başlık/payload farkları nedeniyle aynı sorgu aynı eşleşme listesini vermek zorunda değil. Okuma koşuları strict open ile açıldı. Yeni ingest, DB kopyası veya maintenance çağrısı yapılmadı. Sorgu yolu 16 Kasım kaynağı `56ee1f0` ile aynı. Git farkı CLI/ithalatçı adları ve crate açıklamasında. Benchmark eklentisi eski slotta mevcut `shared/texts` arama kodunu kullanıyor.

Aynı geçici harness iki profilde. Önceki deneyin hibrit200 çağrısı korunuyor. Sonuç limiti 50/200, offset 0, tek okuyucu, yazarsız, sıcak. Dört dengeli blok, her blokta sorgu/limit başına 3 ısınma ve 15 zamanlı örnek, toplam 60. Limit sırası terslenir. İlk sütun snapshot acquire + search + release, motor sütunu yalnız hybrid search. Belge oracle'ı kapsamında aynı snapshot'ın exact referans sayfası ile kimlik, sürüm, payload ve sıra eşitliği, doğru total türü ve her dönen belgenin Türkçe katlanmış title/body AND eşleşmesi. Exact referansı ölçüm dışında. Eski slot için bu, bağımsız bir yeniden ingest doğrulaması yerine arama yolları arası karşılaştırmadır.

| Profil | LTO | Codegen units | CPU hedefi |
| --- | --- | --- | --- |
| Harness release, önceki sıralama deneyiyle aynı | Cargo release varsayılanı, crate'ler arası ThinLTO istenmiyor | Optimize release varsayılanı 16 | MSVC x64 varsayılan, override yok |
| Harness production-like | ThinLTO | 1 | Aynı |
| Üretim manifesti ve 16 Kasım karşılaştırıcı manifesti | ThinLTO | 1 | Manifest düzeyinde özel CPU hedefi yok. Tarihsel ikililerin efektif target-cpu bayrağı bilinmiyor. |

İki güncel harness aynı güncel kaynak, Cargo.lock, bağımlılık ve rustc hedefiyle derlendi. Production-like varyant üretimin LTO/CGU ayarlarını kullanıyor. Harness ile üretim CLI farklı giriş noktaları ve farklı lockfile'lar kullanıyor. Ayrıca LTO ve codegen-units birlikte değiştirildi, her birinin tekil etkisi ölçülmedi.

## Yeni ölçümler ve sınıf

Süreler ms, nearest-rank. Her slot/profil/limit/sorgu ayrı satır. Sınıflandırma bu 50k'daki doğrulanmış toplam üzerinden. 19 Kasım kural açıklamasıyla mutlak 30 ms kapısı bu üçlüde yalnız nadir/dar `kendisine çıkacağını` için değerlendirilir. Çok yaygın `olduğu` ve `bir` yazarsız tanı olarak kalır.

| Slot / profil | Sorgu | Sınıf | Limit | Tam eşleşme | Toplam p50 / p95 | Yalnız motor p50 / p95 | 30 ms nadir kapısı |
| --- | --- | --- | ---: | ---: | ---: | ---: | --- |
| old / default | bir | Çok yaygın | 50 | 41888 | 3,474 / 6,191 | 3,473 / 6,190 | Kapsam dışı |
| old / default | bir | Çok yaygın | 200 | 41888 | 12,276 / 14,648 | 12,275 / 14,647 | Kapsam dışı |
| old / default | kendisine çıkacağını | Nadir/dar | 50 | 16 | 193,215 / 203,091 | 193,214 / 203,090 | KALDI |
| old / default | kendisine çıkacağını | Nadir/dar | 200 | 16 | 193,361 / 219,604 | 193,360 / 219,603 | KALDI |
| old / default | olduğu | Çok yaygın | 50 | 14236 | 10,721 / 16,293 | 10,721 / 16,292 | Kapsam dışı |
| old / default | olduğu | Çok yaygın | 200 | 14236 | 45,744 / 53,511 | 45,743 / 53,511 | Kapsam dışı |
| old / thin | bir | Çok yaygın | 50 | 41888 | 2,634 / 5,479 | 2,633 / 5,478 | Kapsam dışı |
| old / thin | bir | Çok yaygın | 200 | 41888 | 8,172 / 11,064 | 8,171 / 11,064 | Kapsam dışı |
| old / thin | kendisine çıkacağını | Nadir/dar | 50 | 16 | 143,301 / 149,237 | 143,301 / 149,236 | KALDI |
| old / thin | kendisine çıkacağını | Nadir/dar | 200 | 16 | 144,023 / 151,632 | 144,022 / 151,631 | KALDI |
| old / thin | olduğu | Çok yaygın | 50 | 14236 | 7,397 / 12,338 | 7,397 / 12,338 | Kapsam dışı |
| old / thin | olduğu | Çok yaygın | 200 | 14236 | 29,681 / 36,376 | 29,680 / 36,376 | Kapsam dışı |
| ranked / default | bir | Çok yaygın | 50 | 41866 | 0,616 / 0,867 | 0,616 / 0,866 | Kapsam dışı |
| ranked / default | bir | Çok yaygın | 200 | 41866 | 1,856 / 2,598 | 1,855 / 2,597 | Kapsam dışı |
| ranked / default | kendisine çıkacağını | Nadir/dar | 50 | 17 | 76,989 / 119,743 | 76,988 / 119,742 | KALDI |
| ranked / default | kendisine çıkacağını | Nadir/dar | 200 | 17 | 76,820 / 119,480 | 76,820 / 119,479 | KALDI |
| ranked / default | olduğu | Çok yaygın | 50 | 14299 | 1,556 / 2,476 | 1,555 / 2,475 | Kapsam dışı |
| ranked / default | olduğu | Çok yaygın | 200 | 14299 | 5,565 / 7,748 | 5,564 / 7,747 | Kapsam dışı |
| ranked / thin | bir | Çok yaygın | 50 | 41866 | 0,545 / 0,838 | 0,545 / 0,838 | Kapsam dışı |
| ranked / thin | bir | Çok yaygın | 200 | 41866 | 1,688 / 2,358 | 1,687 / 2,358 | Kapsam dışı |
| ranked / thin | kendisine çıkacağını | Nadir/dar | 50 | 17 | 65,002 / 100,334 | 65,001 / 100,333 | KALDI |
| ranked / thin | kendisine çıkacağını | Nadir/dar | 200 | 17 | 65,378 / 99,548 | 65,377 / 99,547 | KALDI |
| ranked / thin | olduğu | Çok yaygın | 50 | 14299 | 1,418 / 2,254 | 1,418 / 2,253 | Kapsam dışı |
| ranked / thin | olduğu | Çok yaygın | 200 | 14299 | 5,113 / 6,763 | 5,113 / 6,762 | Kapsam dışı |

31 Ekim eşzamanlılık kuralı aynen duruyor. 4R idle p95 ≤30 ms olduğunda loaded p95 ≤30 ms. Diğer durumlarda loaded p95 ≤2×idle. Buradaki 1R idle üzerinden güncel loaded geçişi hesaplanamaz.

## Tarihsel ölçümler

16 Kasım, temiz 3 run, sayısal ID, hibrit200/ilk 50, 24 sıcak örnek. `olduğu` p50/p95 **1,646/1,850 ms**, `kendisine çıkacağını` **68,649/72,279 ms**. `bir` matriste yok. Sorgu API'si o harness'te zaten alınmış snapshot ve tokensız çağrı. Yan yana olan değerler limit 50'yi eşler. Farklı koşu, yerleşim, snapshot ölçeği ve zamanlama sınırı kalır. [16 Kasım matrisi](benchmarks/tantivy-comparison-50k-20261116/query-matrix.md)

31 Ekim, 50k churn/41-case iş yükü, hibrit200/ilk 50. Aşağıda FDB'nin her ölçüm kolu. `bir` listede yok. Tarihsel kolların bugünkü 39 run fiziksel yerleşimiyle aynı olduğu varsayılmadı. Loaded karar tarihsel 4R idle ile verilmiştir. [31 Ekim tablosu](ESTIMATOR-50K-20261031.md)

| Tarih / kol | Sorgu | Limit | 1R idle p50 / p95 | 4R idle p95 | Loaded p95 | Geçerli loaded sınırı | Tarihsel karar |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| 16 Kasım / FDB | olduğu | 50 | 1,646 / 1,850 | — | — | — | Ölçülmedi |
| 16 Kasım / FDB | kendisine çıkacağını | 50 | 68,649 / 72,279 | — | — | — | Ölçülmedi |
| 31 Ekim / 0/before | olduğu | 50 | 3,039 / 4,029 | 5,124 | 12,128 | 30,000 | GEÇTİ |
| 31 Ekim / 0/before | kendisine çıkacağını | 50 | 107,455 / 115,491 | 345,067 | 411,101 | 690,133 | GEÇTİ |
| 31 Ekim / 0/after | olduğu | 50 | 3,258 / 3,963 | 4,966 | 10,441 | 30,000 | GEÇTİ |
| 31 Ekim / 0/after | kendisine çıkacağını | 50 | 104,464 / 115,930 | 284,112 | 308,780 | 568,225 | GEÇTİ |
| 31 Ekim / 1/after | olduğu | 50 | 2,878 / 3,976 | 4,879 | 11,658 | 30,000 | GEÇTİ |
| 31 Ekim / 1/after | kendisine çıkacağını | 50 | 106,306 / 117,676 | 290,181 | 304,961 | 580,361 | GEÇTİ |
| 31 Ekim / 1/before | olduğu | 50 | 2,515 / 3,513 | 4,607 | 12,489 | 30,000 | GEÇTİ |
| 31 Ekim / 1/before | kendisine çıkacağını | 50 | 101,112 / 115,220 | 335,849 | 379,572 | 671,698 | GEÇTİ |
| 31 Ekim / 2/before | olduğu | 50 | 2,662 / 3,774 | 4,424 | 10,211 | 30,000 | GEÇTİ |
| 31 Ekim / 2/before | kendisine çıkacağını | 50 | 99,642 / 108,187 | 308,555 | 439,097 | 617,109 | GEÇTİ |
| 31 Ekim / 2/after | olduğu | 50 | 2,112 / 3,001 | 3,803 | 10,774 | 30,000 | GEÇTİ |
| 31 Ekim / 2/after | kendisine çıkacağını | 50 | 83,581 / 89,282 | 225,322 | 273,264 | 450,644 | GEÇTİ |
| 31 Ekim / 3/after | olduğu | 50 | 2,120 / 3,033 | 3,529 | 9,533 | 30,000 | GEÇTİ |
| 31 Ekim / 3/after | kendisine çıkacağını | 50 | 82,897 / 90,642 | 218,082 | 293,435 | 436,165 | GEÇTİ |
| 31 Ekim / 3/before | olduğu | 50 | 2,106 / 3,034 | 3,663 | 18,346 | 30,000 | GEÇTİ |
| 31 Ekim / 3/before | kendisine çıkacağını | 50 | 82,755 / 89,454 | 306,642 | 448,271 | 613,284 | GEÇTİ |

## Neden ayrımı ve kapı

1. **Derleme profili.** ThinLTO/CGU1, nadir AND sorgusunun p95'ini eski 39 run'da N50/N200 için **203,09→149,24 / 219,60→151,63 ms**, temiz 3 run'da **119,74→100,33 / 119,48→99,55 ms** indirdi. Birleşik profil etkisi eski slotta yaklaşık %27–31, temiz slotta %16–17. Bu p95 farkının tamamını LTO'ya veya CGU'ya tek başına atfetmek mümkün değil.
2. **Limit.** ThinLTO'da `olduğu` N50→N200 p95 eski slotta **12,34→36,38 ms**, temiz slotta **2,25→6,76 ms**. `bir` **5,48→11,06 ms** ve **0,84→2,36 ms**. Nadir AND iki limitte de 16 veya 17 belge döndürdü ve akışı tüketti. Medyanlar eski slotta 143,30/144,02, temiz slotta 65,00/65,38 ms. Limit, bu sorguda 30 ms açığını açıklamıyor.
3. **Anahtar ve fiziksel yerleşim.** Aynı ThinLTO/N50 ile 39 run sayısal slotta nadir sorgu **149,24 ms**, 3 run ters-mtime slotta **100,33 ms**. Anahtar örneği 10→33 B, run sayısı 39→3, delta 1.804→0. Ayrıca okunan belge gövdeleri, başlıklar, aktif sıra, segment dağılımı ve eşleşme kümeleri farklı. Anahtar byte etkisi ve run sayısının tekil etkisi bilinmiyor. Bunları ayırmak aynı metin, başlık, revizyon ve sabit run planında anahtar genişliği dışında her şeyi sabit tutan bir yerleşim ve ardından aynı anahtarla run sayısı değişen ikinci kontrol gerektirir.
4. **Tarihsel karşılık.** 16 Kasım temiz ve 3 run sonucu 1,85/72,28 ms. En yakın yeni temiz ThinLTO/N50 satırları 2,25/100,33 ms. 31 Ekim FDB 1R N50 `olduğu` 3,001–4,029 ms, nadir AND 89,282–117,676 ms. Bugünkü 39 run ThinLTO/N50 12,34/149,24 ms. Tarihsel oturumlar arası fark izole edilemedi. Önceki ters-mtime varsayılan release N200 nadir p95'i 128,90 ms, yeni aynı profilde 119,48 ms. Bu iki oturumun ölçüm akışı farklı, sayı farkı hızlandırma kanıtı sayılmadı.

**Nadir/dar 30 ms kapısı KALDI.** Dört slot/profil birleşiminin her iki limiti de kaldı. `olduğu` ve `bir` çok yaygın sınıfta. 31 Ekim yük kapısı yeni ölçümde **ÖLÇÜLMEDİ**. Tarihsel tabloda gösterilen 31 Ekim dar sorgu kolları, kendi 4R idle değerleriyle hesaplanan yük kapısını geçti. Bunlar ayrı iki kapı. ABI Aşama 2 bekliyor.

16/16 geçerli subprocess, 1.440 zamanlı ve 288 ısınma örneği. İlk akışta status dosyasını izlerken Windows dosya paylaşımı hatası oldu ve bir kol için çıktı oluşmadı. Tamamlanan 10 kol korundu. Yeni süreç eksik 6 kolu aynı sırada tamamladı. Eksik başlangıç status'ta tutuldu, örnek sayılmadı. İki slotun önce/sonra dosya adı, boyut ve SHA256 envanteri aynı. Korpus boyutu ve çalıştırılan ikilinin SHA256'sı her süreçten önce status'a yazıldı.

Geçici harness klasörü **10.730.637 B**, mevcut sıralama DB'si **298.747.409 B**. Derleyici mevcut `target` dizinini kullandı. Yeni DB veya korpus oluşturulmadı. Ölçüm logları ve özet **517.817 B**. Geçici klasörler yerinde duruyor.

[Koşu kimlikleri ve slot kontrolleri](benchmarks/ranking-control-50k-20261119/status.json) · [Özet ve blok bazında p95](benchmarks/ranking-control-50k-20261119/summary.json) · [Ham ölçüm klasörü](benchmarks/ranking-control-50k-20261119/)
