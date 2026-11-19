# Frunner sıralama yazma yolu — 50k ikiz kontrolü

Adım 2, [sıralama tasarımının](FRUNNER-RANKING-DESIGN-50K-20261119.md) yazma deneyi. Düz 16 B hex ID kontrolü ile 33 B ters-mtime + stable ID adayını aynı iş yükünde karşılaştırır. Ürün hedefi, arayüzde en çok 30 sonuç gösterilirken API varsayılan limitinin 50 olması. Bu deney N50 ve N200'ü ayrı ölçer. Üretim motoru, biçim ve varsayılanlar aynı. ABI ve adım 3–5 bekliyor.

## İş yükü ve doğruluk

- Yeni iki kardeş slot, aynı ilk 50.000 cap200k gövdesi, boş başlık ve sabit tohumlu mtime dağılımı. Eski benchmark, önceki sıralama slotu ve korpus değişmedi. Seed'de corpus ordinalı ve payload CRC doğrulanır, slot başına 500 akışlı 100 belge paketi ve son `maintain_idle()`. Aday 50.000 belge + 50.000 küçük ID eşleme kaydı saklar.
- Düz ikiz `frunner/files` içinde `hex16(doc_id)` kullanıyor. Aday aynı koleksiyonda `ters_mtime_hex16|doc_id_hex16` ve ayrı `frunner/rank-map` koleksiyonunda stable ID→rank key. Yazıcı mevcut map kaydını GET ile çözer. Eşleme, sürüm ve anahtar doğrulanır.
- Aday mtime güncellemesinin tek akışlı commit'i `Delete(eski rank key) + Put(yeni belge) + Put(eşleme)`. Silme ve ekleme rank kaydı ile eşlemeyi aynı commit'e alır. Bir tur 5.000 güncelleme + 2.500 silme + 2.500 ekleme, toplam 10.000 mantıksal işlem, %20 churn. Her commit 50 güncelleme, 25 silme, 25 ekleme. Aday 250 motor mutasyonu, düz ikiz 100. Değişiklikler iki kolda da aynı dosya ve corpus ordinalı sırasıyla. Güncellenen/eklenen belge sonuna revizyon marker'ı eklenir.
- Dosya olayı serisinde 6 çevrim × 50/500/1.500/3.000 ms = 24 eşlenik güncelleme. Saat hedef olay zamanından başlar ve yeni snapshot'ta ilk doğru marker sonucu dönünce biter. Scheduler kuyruğu, corpus/tampon/eşleme hazırlığı, commit, snapshot acquire ve marker sorgusu ayrı tutulur. Yazıcı boş aralarda `poll_maintenance()` çağırır. Eski snapshot aynı belge/eşleme sürümünü görür. Dosya izleyicisi, extraction ve UI kuyrukları süreye dahil değil.
- Churn turu sonunda 2 saniyelik yazısız `poll_maintenance()` penceresi. Ardından retained disk, run/WAL ve paged segment metadata'sından tombstone/ölü payload ölçümü. Son bakım öncesi ve sonrası ek bir zorla compact çağrısı yok. Sıralama adayına özel reclaim ayarı yok, iki kolda üretim varsayılanı açık. Bakım progress sayacı flush/merge/revision/cleanup ilerlemesini birlikte içerir.
- Her yazı paketinden yeni snapshot alınır. Doğruluk tanığı olarak bir mtime güncellemesi ve bir silme+ekleme çifti kontrol edilir. Her olayda eski/yeni snapshot ve marker doğrulanır. Son strict reopen sonrası 50.000 canlı belgenin payload, metadata, anahtar, sürüm ve eşleme eşitliği modelle kontrol edilir. Düz kolda süre gözetmeni süreç kesintisi oluşturdu. Kesinti ve devam ayrı kaydedildi.
- Aynı koşuda `olduğu`, `kendisine çıkacağını`, `bir` için hibrit200, N50 ve N200. Sıra, eşleşme, duplicate doc_id ve total türü doğrulanır. Adayda ilk sonucun ID eşlemesi de aynı snapshot'ta doğrulanır. Tek okuyucu, başlangıç ve son idle kolunda 60 zamanlı örnek, churn sırasında kısa snapshot döngüsü. Her iki ucunda yazıcı aktif görülen sorgular loaded özete girer. Yalnız geçmişteki 4R kapısından ayrı bir tanıdır.

Korpus oracle'ı search süreleri dışında. Snapshot doğrulama sırasında pinli kalır ve bu kontrol yazıcıyla aynı süreçte CPU/I/O kullanır. Bu yüzden yazma sonuçları üretim motoru üzerindeki bu eşlenik yükü gösterir. Byte başına veya yalnız rank key genişliğine nedensel etki atfedilmez. Commit aşaması model ve corpus hazırlığını dışarıda tutar. `business_ms` hazırlık + commit, olay görünürlüğü ayrı.

Derleme Windows x64/MSVC, `opt-level=3`, **`lto=thin`, `codegen-units=1`**, CPU override yok. Harness ayrı crate, motor kaynakları aynı. Her süreçten önce çalıştırılan ikili SHA256, corpus SHA256 ve 352.892.513 B kaynak boyutu status'a yazılır. Seed düz→aday, churn aday→düz, bir eşlenik çift. Sıcak sistem cache'i, purge/ETW yok. İlk gözetim 35 dk, devam gözetimi ayrıca 20 dk. İkisinde slot başına 2 GB ve toplam ham log için 32 MiB üst sınırı. Disk tepesi 250 ms örnekli.

## Kapılar ve ölçümler

| Ölçüm | Düz anahtar | Ters mtime + ID eşleme |
| --- | ---: | ---: |
| Olay görünürlüğü ≤1 s | GEÇTİ 24/24 | GEÇTİ 24/24 |
| Olay → ilk doğru sonuç p50 / p95 / max (ms) | 55,49 / 61,98 / 87,83 | 60,70 / 83,63 / 87,76 |
| Tek olay commit p50 / p95 / max (ms) | 54,49 / 60,48 / 86,96 | 59,19 / 82,00 / 86,44 |
| Olay hazırlığı p50 / p95 / max (ms) | 0,07 / 0,12 / 0,13 | 0,15 / 0,24 / 0,25 |
| İlk marker araması p50 / p95 / max (ms) | 0,49 / 0,64 / 1,75 | 0,73 / 0,96 / 1,56 |
| 100 dosya işlemli paket, zamanlı örnek | 2.999 / 3.000 | 3.000 / 3.000 |
| Paket commit p50 / p95 / p99 / p99,9 / max (ms) | 129,93 / 1.177,41 / 1.742,85 / 2.669,98 / 2.710,33 | 199,76 / 787,21 / 1.556,20 / 2.466,41 / 3.845,04 |
| Paket hazırlığı + commit p50 / p95 / p99 / p99,9 / max (ms) | 132,02 / 1.178,88 / 1.744,30 / 2.671,57 / 2.712,13 | 219,10 / 805,21 / 1.570,44 / 2.480,57 / 3.851,53 |
| Paket hazırlığı p50 / p95 / max (ms) | 1,51 / 2,07 / 21,40 | 15,56 / 32,84 / 68,61 |
| Commit >1 s | 215 | 116 |
| Commit saati, dosya işlemi/sn | 294,90 | 310,39 |
| Disk ≤1,3× tur kapısı | KALDI 16/30 | KALDI 1/30 |
| Temiz başlangıç tutulmuş disk (MB) | 296,03 | 315,81 |
| En yüksek tur sonu disk (MB / oran / tur) | 470,17 / 1,588× / 20 | 577,11 / 1,827× / 29 |
| Son ölçülen tur disk (MB / oran / tur) | 370,63 / 1,252× / 30 | 560,20 / 1,774× / 30 |
| Son tur run / tombstone / ölü payload (MB) | 8 / 14.849 / 30,48 | 16 / 110.512 / 110,53 |
| Strict reopen tam model oracle | GEÇTİ 50.000 | GEÇTİ 50.000 |

Olay ofseti başına 6 örnek varsa nearest-rank p95 maksimumdur.

| Olay ofseti | Düz görünürlük p50 / p95 / max (ms) | Aday görünürlük p50 / p95 / max (ms) |
| ---: | ---: | ---: |
| 50 ms | 50,10 / 87,83 / 87,83 | 69,56 / 87,76 / 87,76 |
| 500 ms | 50,76 / 61,54 / 61,54 | 54,34 / 61,08 / 61,08 |
| 1500 ms | 57,00 / 60,07 / 60,07 | 57,81 / 68,76 / 68,76 |
| 3000 ms | 50,68 / 61,03 / 61,03 | 63,57 / 65,58 / 65,58 |

## N50 ve N200 arama

Hücreler p95 ms (zamanlı örnek adedi).

| Aşama | Sorgu | Sınıf | Düz N50 | Düz N200 | Aday N50 | Aday N200 |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| idle_initial | olduğu | Çok yaygın | 2,16 (60) | 7,14 (60) | 2,18 (60) | 7,23 (60) |
| idle_initial | kendisine çıkacağını | Nadir/dar | 97,35 (60) | 98,19 (60) | 100,50 (60) | 99,64 (60) |
| idle_initial | bir | Çok yaygın | 0,76 (60) | 2,02 (60) | 0,88 (60) | 2,51 (60) |
| writer_overlap | olduğu | Çok yaygın | 4,29 (5987) | 10,91 (5986) | 9,11 (4117) | 19,83 (4118) |
| writer_overlap | kendisine çıkacağını | Nadir/dar | 90,53 (5971) | 90,39 (5979) | 134,42 (4102) | 134,95 (4108) |
| writer_overlap | bir | Çok yaygın | 1,86 (5986) | 4,54 (5983) | 4,03 (4117) | 7,49 (4114) |
| idle_final | olduğu | Çok yaygın | 2,06 (60) | 6,49 (60) | 5,15 (60) | 11,45 (60) |
| idle_final | kendisine çıkacağını | Nadir/dar | 67,64 (60) | 67,36 (60) | 77,85 (60) | 77,29 (60) |
| idle_final | bir | Çok yaygın | 0,92 (60) | 2,30 (60) | 1,74 (60) | 2,67 (60) |

## Tur sonu disk ve fiziksel kayıtlar

| Tur | Düz disk MB / × | Düz run / tombstone / ölü MB | Aday disk MB / × | Aday run / tombstone / ölü MB |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 390,39 / 1,319 | 6 / 2500 / 24,92 | 399,81 / 1,266 | 7 / 10024 / 26,01 |
| 2 | 389,17 / 1,315 | 9 / 5000 / 36,56 | 421,72 / 1,335 | 10 / 20024 / 51,44 |
| 3 | 331,90 / 1,121 | 9 / 7500 / 14,59 | 479,49 / 1,518 | 11 / 30018 / 63,31 |
| 4 | 368,99 / 1,246 | 8 / 8400 / 28,73 | 480,91 / 1,523 | 14 / 40017 / 60,89 |
| 5 | 392,42 / 1,326 | 10 / 10900 / 33,34 | 415,56 / 1,316 | 14 / 44381 / 42,28 |
| 6 | 358,66 / 1,212 | 8 / 9800 / 29,82 | 468,04 / 1,482 | 15 / 54381 / 68,55 |
| 7 | 379,92 / 1,283 | 10 / 12300 / 32,02 | 492,75 / 1,560 | 16 / 64381 / 73,82 |
| 8 | 388,25 / 1,312 | 9 / 14800 / 33,28 | 488,28 / 1,546 | 20 / 74381 / 74,23 |
| 9 | 411,36 / 1,390 | 7 / 14150 / 25,44 | 485,69 / 1,538 | 18 / 84285 / 73,36 |
| 10 | 455,97 / 1,540 | 11 / 6647 / 17,82 | 534,47 / 1,692 | 16 / 94285 / 98,26 |
| 11 | 346,50 / 1,170 | 6 / 8747 / 22,87 | 568,94 / 1,802 | 17 / 104285 / 100,21 |
| 12 | 367,74 / 1,242 | 9 / 10047 / 31,03 | 527,04 / 1,669 | 14 / 103757 / 94,67 |
| 13 | 445,45 / 1,505 | 10 / 12147 / 52,45 | 547,98 / 1,735 | 18 / 107357 / 104,33 |
| 14 | 420,13 / 1,419 | 11 / 12549 / 36,53 | 517,33 / 1,638 | 13 / 103776 / 89,96 |
| 15 | 431,07 / 1,456 | 11 / 10747 / 39,87 | 501,51 / 1,588 | 14 / 100976 / 81,41 |
| 16 | 358,70 / 1,212 | 6 / 12598 / 29,55 | 519,34 / 1,644 | 14 / 104576 / 90,54 |
| 17 | 368,68 / 1,245 | 9 / 14748 / 32,07 | 468,86 / 1,485 | 18 / 89072 / 63,92 |
| 18 | 338,23 / 1,143 | 9 / 11150 / 16,98 | 497,52 / 1,575 | 16 / 92672 / 67,93 |
| 19 | 350,15 / 1,183 | 9 / 11303 / 24,34 | 455,30 / 1,442 | 16 / 77600 / 57,55 |
| 20 | 470,17 / 1,588 | 10 / 13803 / 49,41 | 484,37 / 1,534 | 19 / 82000 / 71,83 |
| 21 | 339,55 / 1,147 | 11 / 9503 / 16,95 | 508,34 / 1,610 | 19 / 79200 / 67,41 |
| 22 | 373,51 / 1,262 | 6 / 11603 / 25,87 | 476,99 / 1,510 | 19 / 89200 / 66,61 |
| 23 | 371,70 / 1,256 | 9 / 14103 / 30,80 | 493,27 / 1,562 | 17 / 92512 / 76,93 |
| 24 | 420,00 / 1,419 | 9 / 15803 / 38,97 | 472,79 / 1,497 | 18 / 89712 / 65,95 |
| 25 | 444,39 / 1,501 | 10 / 10598 / 11,09 | 490,37 / 1,553 | 18 / 93312 / 74,85 |
| 26 | 405,47 / 1,370 | 8 / 12698 / 29,78 | 540,06 / 1,710 | 16 / 103312 / 100,48 |
| 27 | 353,80 / 1,195 | 9 / 14398 / 25,03 | 544,54 / 1,724 | 17 / 106112 / 99,09 |
| 28 | 408,51 / 1,380 | 10 / 14698 / 39,40 | 558,60 / 1,769 | 18 / 109712 / 109,89 |
| 29 | 338,72 / 1,144 | 11 / 13149 / 17,07 | 577,11 / 1,827 | 21 / 113312 / 118,11 |
| 30 | 370,63 / 1,252 | 8 / 14849 / 30,48 | 560,20 / 1,774 | 16 / 110512 / 110,53 |

## Durma kararı

**Aday disk kapısında kaldı.** 30. tur **560,20 MB / 1,774×**, en yüksek tur sonu **577,11 MB / 1,827×**. 30 turun 29'u 1,3× üstünde. Düz ikiz 30. turda **370,63 MB / 1,252×**, öncesinde 14 turda 1,3× üstünde. Bu iş yükü altında adayda tombstone ve ölü payload birikimi daha yüksek. Tur 15→20'de adayın fiziksel tombstone ve ölü payload sayıları düşse de disk tavanı korunamadı. Per-tur liveness, normal merge ile revision rewrite katkısını ayrı ölçmüyor. Tepe örnekli disk düz ikiz **499,07 MB**, aday **714,65 MB**. Son strict reopen ve oracle sonrasında slot boyutları sırasıyla **390.136.395 B** ve **561.506.840 B**. Bu son boyutlar iki saniye sonrası alınan tur kapısı ölçümünden ayrı.

Olay görünürlüğü iki tarafta da **24/24**. Adayda hazırlık p95'i 2,07→32,84 ms (corpus/tampon + ID çözümleme), commit medyanı 129,93→199,76 ms, commit p95'i 1.177,41→787,21 ms, max 2,71→3,85 s. Adaydaki en uzun commit sequence 1332, düz ikizde 2384. Bu karışık sonuçların ayrıntılı motor fazı ölçülmedi. Düz ikizin süreç kesintisi ve farklı result window nedeniyle kuyruk farkına nedensellik atfedilemez.

N50, yaygın sorgularda N200'den daha hızlı. Nadir/dar `kendisine çıkacağını` iki limitte de 30 ms üstünde. Yaygın sorgular mutlak 30 ms kapısının dışında. Mevcut 31 Ekim 4R idle/loaded kuralı ayrı. Bu deney 1R ile çalıştığı için 4R kapısının durumu **ÖLÇÜLMEDİ**.

### Kesinti ve kanıt

İlk gözetmen 35 dakika sınırında düz ikizi durdurdu. Son zamanlı commit 18. tur, paket 16, sequence **2240**. Strict reopen **2241**'i buldu. Son dayanıklı paketin gecikme örneği yok. O commit için mevcut kayıtlar doğrulandı ve kalan paketler sequence 2242'den devam etti. 18. turun yazma duvarı devam bölümünü kapsar. Devamdan önce DB açılışı ve faz boşluğu nedeniyle düz kol tek parça çalışma sayılmaz. Orijinal ve devam ikilileri aynı profile sahip, SHA256'ları farklı ve status'ta ayrı. Her iki kol son sequence **3524** ve tam 50.000 belge oracle'ına ulaştı. Süre 17:30:33–18:13:19 UTC.

Geçici klasörler `write-step2/plain` **390.136.395 B**, `write-step2/ranked` **561.506.840 B**, `write-step2` toplam **956.567.842 B**, ortak `harness` **10.769.765 B**. Derleme var olan `target` dizininde. Geçici klasörler yerinde duruyor.

Üretim ağacında fmt ve Clippy geçti.

[Koşu kimlikleri, süre ve disk](benchmarks/ranking-write-50k-20261119/status.json) · [Özet](benchmarks/ranking-write-50k-20261119/summary.json) · [Düz ham örnekler](benchmarks/ranking-write-50k-20261119/run-plain.jsonl) · [Düz devam](benchmarks/ranking-write-50k-20261119/run-plain-resume.jsonl) · [Aday ham örnekler](benchmarks/ranking-write-50k-20261119/run-ranked.jsonl)

**Adım 2 sonucu KALDI.** Adayın yazma düzeni ve ABI için karar bekleniyor. Adım 3–5 ayrı onay bekliyor.
