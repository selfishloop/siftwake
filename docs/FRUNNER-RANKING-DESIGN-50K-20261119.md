# Frunner için motor içi sıralama — 50k tasarım ve ölçüm

Kapı kapsamı ve eski slot kontrolü [ek raporda](FRUNNER-RANKING-CONTROL-50K-20261119.md). Mutlak 30 ms yalnız nadir/dar sınıf için uygulanır. 31 Ekim yük kapısı ayrıdır.

19 Kasım 2026 kararı: sıralama motorun görevi. [C ABI Aşama 1](C-ABI-STAGE1-20261118.md) içindeki istemciye bırakılan anahtar penceresi önerisi bu kararla geçersiz. ABI Aşama 2 sıralama seçimini ve kullanıcı onayını bekler.

## Ürün sözleşmesi

50k–500k dosya, en çok 200 sonuç, 50k'da sorgu p95 ≤30 ms. İlk seçim global en yeni eşleşmelerden yapılır. Aynı yenilik grubu içinde içerik alakası kullanılabilir. Bu iş bütün eşleşmeler üzerinde BM25 kurmayı gerektirmez.

- **Kesin yenilik.** Üyelik ve sıra `mtime DESC, doc_id ASC`. Eşit mtime'da deterministik ID. Üretim sözleşmesi imzalı .NET tick hassasiyetini korur.
- **Yenilik grubu içinde alaka.** Önce kesin yenilikle en çok 200 eşleşme seçilir. Yalnız bu küme `UTC gün DESC, score DESC, mtime DESC, doc_id ASC` sırasına konur. Aynı gün içinde daha alakalı bir belge biraz daha yeni belgenin üstüne çıkabilir. Kesin mtime sırası istenirse skor yalnız eşit mtime'da devreye girer. Gün gruplama ürün kararı olarak açık.
- **Pencere.** Öneri N=istenen sonuç sınırı, en çok 200 doğrulanmış eşleşme. N, hibritin 200 adaylık işçi bütçesinden bağımsızdır. N>200 ve puana göre yeniden seçim, bir eski belgenin global en yeni 200'den birini elemesine izin verir.
- **Skor.** Türkçe katlanmış gövdede `sum(min(8, non_overlapping_occurrences(term)))`, tekrarlı terimler tekilleştirilir, saturating i32. Puan ABI kaydına sığar. Testte mevcut normal API ile en çok 200 doğrulanmış gövde tekrar katlanıyor. Entegre doğrulamada aynı folded gövde üzerinde sayım yapılabilir. Salt puan ek maliyeti ölçülmedi. Hibrit işçilerdeki spekülatif sonuçları puanlamadan, seçili pencere hydration'ında da hesaplanabilir.
- **Toplam ve iptal.** Tükenen doğrulama akışı `Exact(n)`, pencere dolduğunda `AtLeast(N)`. `AtLeast(200)` toplamın tam 200 olabileceği durumla da uyumlu. Puan ve sıralama toplam bilgisini değiştirmez. Üretimde puan döngüsü aynı iptal token'ını kontrol eder, kısmi liste dönmez.

## Statik sıralama seçenekleri

| Yol | Arama ve doc_id çözümü | Yazma, disk ve reclaim | Biçim ve geri dönüş |
| --- | --- | --- | --- |
| **A · Ters mtime anahtarı** | `hex16(!((mtime as u64) ^ (1<<63))) + "|" + hex16(doc_id)`. Aynı scope/collection içinde artan bayt sırası, azalan imzalı mtime ve artan u64 ID verir. Run ve delta aynı sıra akışına katılır. Görünürlükten geçmiş ilk K doğrulanmış hit global en yeni K'dır. Hibrit worker run öneklerini aynı sırada birleştirir. GET/remove/doc_stat için ayrı stable ID→rank key kaydı gerekir. | Mtime aynıysa rank kaydını güncelle. Değişirse eski rank key'i sil, yenisini yaz ve ID eşlemesini güncelle. Üçü tek akışlı commit. 16 yerine 33 byte anahtar, 50k'da yalnız ham fark 0,85 MB, 500k'da 8,5 MB. Eşleme kaydının kaynak/indeks bedeli ve tombstone'lar ek. Reclaim aynı fiziksel anahtarda gölgelenen put'u kaldırabilir. Tombstone bariyeri ve pin korunur. | Motor codec'leri korunabilir, Frunner anahtar/şema profili değişir. V2 sabit tek kayıt varsayımı güncellenir. Uyumsuz profil için kapat ve gerçek dosyalardan yeniden kur. |
| **C · Stable ID + ayrı mtime yapısı** | Kanonik key sabit. İkinci yapı `(mtime, doc_id)` sırası. Deney nokta GET ve gövde doğrulaması yapıyor. Bir posting aday filtresi eklenirse gereksiz GET düşebilir. ID için ek çözüm yok. | Bir body update, sıralı yapıdan eski mtime kaldırma ve yenisini ekleme. Çıplak 16B çift 50k'da 0,80 MB, 500k'da 8 MB. B-tree/CRC/paging ve emekli sürümler ek. Projeksiyon aynı commit'te görünür olur, eski snapshot kendi görünümünü pinler. | Motor kayıtlarıyla codec aynı olabilir. Ayrı türetilmiş sidecar için sürüm, kaynak kimliği, atomik publish, CRC ve yeniden üretim. Sidecar kaybında strict kaynak doğrulamasından sonra yeniden oluştur, profil uyumsuzluğunda ürün REBUILD. |
| **Run başına azalan sıra / sıralı posting** | Run içinde mtime permütasyonu ve posting kesişmesi, run'lar arasında rank heap. Delta da aynı sıra cursor'ına katılır. Mevcut cursor slot artışına dayanır. Ya bütün posting'ler aynı rank ordinal'de kodlanır ya görünür ordinal permütasyonu ve candidate-membership birlikte okunur. Stable ID lookup veya ters ordinal tablo. | Flush, merge ve reclaim rank ordinal haritasını doğrular ve yeniden üretir. İkinci posting akışı posting toplamıyla büyür. Yalnız 32 bit permütasyonun alt hesabı 50k için 0,20 MB, ters tablo ve posting dosyaları ek. Aynı key'deki güncellemeler mevcut revizyon modeline oturur. | Türetilmiş indeks sürümü ve kaynak bağlaması gerekir. Kaynak codec aynı kalabilir. Eski okuyucu, onarım ve sidecar CRC kapısı gerekir. |
| **Bütün eşleşmeleri doğrula + heap** | Stable key ve payload mtime alanı. Bütün adayları doğrula, eşleşenlerin mtime'ı ve K öğe heap ile global top-K. M eşleşme için O(M log K) seçim ve O(K) sıra belleği, aday doğrulaması ve metadata okuması ayrıca. | Ek yazma yapısı yok. Çok yaygın sorguda erken çıkış avantajı kalkar. | Codec aynı. Yeni seçici ve tipli metadata erişimi. Bu turda uygulanmadı, p95'i ölçülmedi. |

A için önerilen ID eşlemesi, ayrı bir koleksiyonda aynı commit'e katılan motor kayıtları. Upsert/remove önce writer görünümünde eşlemeyi çözmeli. List/doc_stat dosyaya karşılık gelen tek geçerli kaydı göstermeli. Eşleme kaybı sessizce ikinci rank kaydı yaratmamalı. İki koleksiyon varsa motorun tüm DB sayacından Frunner dosya sayısı türetilmemeli. Bir dosyaya birden fazla mutasyon gerektiğinde 10.000 mutasyon sınırı ve paket bütçeleri geçerliliğini korur. Eşleme yazma maliyeti bu turda ölçülmedi.

## Ölçüm düzeni

Yeni tek slot `data/benchmark-work/siftwake-ranking/db`. İlk 50.000 cap200k gövdesi değişmeden okundu, başlık boş, kimlik kaynak ordinalı. Sentetik mtime sabit tohumlu ID karışımıyla son üç yıla dağıtıldı, yaklaşık beşte biri son 7 güne. `size` UTF-8 gövde byte uzunluğu, gerçek dosya boyutu yerine vekil. Mtime test verisinde epoch saniyesi. Var olan FDB/SQLite slotlarına motorla erişilmedi. Yazı 100'lük streamed commit ve sonunda `maintain_idle()`. Motor seçenekleri aynı.

- **A · Mevcut hibrit erken çıkış kontrolü.** `search_first_hybrid_cancellable(N=200, serial_candidates=200)`. Mevcut algoritma, rank anahtarlarıyla doğrudan global mtime top-200 verir. Ayrı sayısal anahtar DB'si yok. Bu yüzden kontrol ve statik A aynı çağrı, anahtar biçim değişiminin tek başına performans etkisi ayrılamaz.
- **B · A + grup içi puanlı yeniden sıralama.** Maksimum 200 doğrulanmış gövdeyi puanla ve yeniden sırala. Üyelik A ile aynı.
- **C · Ayrı mtime sırası ve snapshot nokta GET.** Korpus metadata'sından sıralı key vektörü, aramada en yeni baştan GET + fold + AND. CRC kontrolü GET yolunda. Vektör sorgudan önce hazır, aynı snapshot'a bağlı. Test, kalıcı veya güncellenen sidecar ve posting filtresi içermiyor. GET reverse-key yerleşiminden yapılıyor, stable-ID payload yerleşimindeki C için yalnız yaklaşık okuma deneyi.

Sıcak OS cache, strict açılmış 50k, 1 okuyucu, yazıcı yok. Sorgu sırası döndürülür, A/B sırası terslenir. A/B 3 ısınma + 60 örnek, C 3 + 20. Toplam saat snapshot edinme, arama, sonuç hazırlama ve snapshot bırakmayı kapsar. Oracle süre dışında. Ayrı profilli ikilide A/B için 3+12 örnekle `first.candidate_verify` span'i, worker sürelerinin toplamı. C'nin fold+contains ve GET süreleri tek thread ölçümü. C GET, CRC ve çözümü içerir. B'nin sort süresini comparator ve sort, output/score süresini metadata, fold ve score oluşturur. A ve C'nin sıralı cursor maliyeti aramaya dahil.

### Sonuçlar

| Sorgu | Oracle toplamı | A hibrit mtime p50 / p95 (ms) | B alaka p50 / p95 (ms) | C sıralı GET p50 / p95 (ms) |
| --- | ---: | ---: | ---: | ---: |
| `kendisine çıkacağını` | 17 | 119,80 / **128,90** | 122,14 / **137,11** | 1.990,06 / **2.025,59** |
| `olduğu` | 14.299 | 7,91 / 10,03 | 18,41 / 21,71 | 26,19 / 27,85 |
| `bir` | 41.866 | 2,80 / 3,42 | 8,69 / 10,22 | 9,05 / 9,72 |

| Sorgu | A aday doğrulama profili p50 / p95 (ms) | B aday doğrulama profili p50 / p95 (ms) | B çıktı hazırlama + puan p50 / p95 (ms) | B sıralama p50 / p95 (ms) | C fold + AND p50 / p95 (ms) | C GET p50 / p95 (ms) | C belge okuması |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `kendisine çıkacağını` | 173,89 / 271,28 | 174,63 / 269,80 | 3,56 / 4,47 | 0,0004 / 0,0006 | 1.388,36 / 1.417,57 | 571,92 / 594,93 | 50.000 |
| `olduğu` | 4,88 / 6,07 | 4,78 / 7,20 | 10,79 / 12,36 | 0,0115 / 0,0172 | 17,67 / 19,41 | 7,96 / 8,91 | 730 |
| `bir` | — | — | 6,21 / 7,29 | 0,0115 / 0,0162 | 6,02 / 6,34 | 2,70 / 3,28 | 244 |

A/B profil sütunları thread sürelerinin toplamı, işçiler örtüşüyor. Nearest-rank p95, N=12 profilde max. `bir` için mevcut exact gram coverage aday span'ini atladı. Sonuç hydration'ı devam ediyor. [Verifier](../src/segment/first.rs:233) · [Coverage](../src/segment.rs:2332)

`olduğu` ve `bir` B uçtan uca p95'i A'dan 11,67 ve 6,80 ms yüksek. Karşılaştırıcı sıralaması p95 ≤0,018 ms, görülen maliyet tekrar fold, kelime sayımı ve çıktı hazırlığında. Nadir AND sorgusu A'da da kapıyı geçmedi. A/B profilinde gövde doğrulaması ölçüldü. Geçmiş sayısal-key kontrollü eşleşmiş kol bulunmadığından yavaşlığı rank anahtarına atfetmek mümkün değil. C'nin sıralı vektör kurması bu süreçte 35,24 ms, arama saatinin dışında. Posting filtresiyle iyileştirme ölçülmedi.

Korpus gövdesi **157.147.725 B**, 9.986 belge son hafta, 3 run, sequence 500. Seed ve oracle hazırlığı 119,61 s, senkron son bakım 8,70 s. Bu süreler karşılaştırmalı yazma ölçümü değil. Her koşunun başlamasından önce binary SHA256, korpus SHA256 ve **352.892.513 B** kaynak boyutu status'a yazıldı. Ölçüm slotunun dosya adı/boyutu/SHA listesi seed sonrası ve ölçüm sonrası eşit. Yeni geçici slot DB **298.747.409 B**, harness klasörü **5.267.087 B**. Derleme var olan `target` klasörünü kullandı, ayrıca üretilen release executable **2.712.064 B**. Ham kanıt klasörü **252.293 B**. Geçici klasörler yerinde duruyor.

Standalone harness release profiliyle üretim motoru bir path dependency olarak kullanıldı. Normal ikilide diagnostic feature yok, profil ikilisi ayrı. Sağlama verisi sentetik mtime/size içeriyor. ID eşlemesi, churn, soğuk açılış, 500k ve DLL içinde RAM ölçülmedi. Mevcut snapshot, temizlik ve format yolları korunuyor. Prod kaynak için fmt ve Clippy geçti.

[Koşu kimliği ve dosya hash'leri](benchmarks/ranking-50k-20261119/status.json) · [Normal örnekler](benchmarks/ranking-50k-20261119/normal.jsonl) · [Profil](benchmarks/ranking-50k-20261119/profile.jsonl) · [Oracle](benchmarks/ranking-50k-20261119/oracle.json)

## Doğruluk ve risk

Korpus okuyucusu 50.000 header, ordinal ve payload CRC'lerini kontrol eder. Türkçe katlanmış gövdelerin tam taraması üç sorgu için toplam, global N200 sıra ve puanlı listeyi üretir. Her örnekte ID, sıra, mtime, total türü ve B'nin skoru doğrulanır.

| Yol | Dokunduğu durum ve model oracle'a eklenecekler |
| --- | --- |
| A | MaskCache, aktif WAL shadow ve run slot maskesi artık fiziksel rank key üzerinde çalışır. Eski stable-ID eşlemesi iki fiziksel anahtarı aynı mantıksal belge olarak gösterebilir. Her sequence için stable ID→{sürüm, mtime, gövde}. Eski rank anahtarı eski terimle veya ortak terimle görünmemeli. Güncel arama, eski snapshot, GET ve list aynı model sınırına bağlanmalı. |
| B | Sıra ve puan sorguya ait. Payload/term cache aynı owner ve sequence'ten okunur. Global cache'e score veya query frontier konmaz. Gün sınırı, eşit score/mtime, Türkçe Unicode ve cancel testleri. Eşleşme kümesi kesin yenilik listesiyle aynı. |
| C ve run-order | Sidecar cursor tek view/generation ile eşleşir. Kimlik veya ordinal yanlış hizalanırsa CRC sağlam olsa da yanlış belge dönebilir. Source+derived binding, tombstone, shadow, run yer değiştirme ve pin test edilir. Onarılan yapı eski sıralamayı üretir. |

WAL prefix, normal merge, reclaim ve GC yayım tanığıyla rastgele upsert/delete model testi gerekir. Writer, snapshot ve reopen için eşleşme, sıra, puan ve total kontrolü. Mtime eski→yeni→eski, aynı mtime farklı ID, 199/200/201 sonuç, eski/yeni atomik commit, process-kill, eski okuyucu ve strict kaynak bozulması. [Önceki prefix regresyonu](WAL-PREFIX-VISIBILITY-10K-20261114.md). Bu tur temiz yerleşim ve sorgu oracle'ı ile sınırlı.

## Tantivy ve SQLite karşılaştırması

Mevcut tabloda üçü de belge anahtarı sırasını hedefliyor. Siftwake key sırası, Tantivy `sort_by_field` ile artan ID ve `EnableScoring::disabled`, SQLite `ORDER BY d.id`. Rakipler de bu testte mtime veya relevance sıralamıyor. [Tantivy adaptörü](../tools/native_tantivy/src/tantivy_arm.rs) · [SQLite adaptörü](../tools/native_sqlite/src/bin/content_reads.rs)

Sıralama gelince iki tablo. Birincisi kesin `mtime DESC, doc_id ASC` top-200. İkincisi aynı pencerede aynı capped TF ve UTC gün/score/tie-break. Aynı corpus, sentetik metadata veya gerçek dosya metadata'sı, AND substring oracle, limit, doğrulanmış alt sınır, ID/score tamponu, warm/cold ve snapshot sınırı. SQLite FTS5 trigram ve metadata sırası, Tantivy FAST alan ve uygun segment sırası, Siftwake seçilen yol. Dengeli sıra ile p50/p95, ingest ve güncelleme maliyeti, RAM/disk birlikte raporlanır. BM25 ayrı bir iş yüküdür.

README için önerilen tek cümle:

> These benchmarks measure verified substring search in document-key order, with modification-time and relevance ranking outside the measured workload.

## Durma kararı

**30 ms kapısı KALDI.** Her kol 2/3. Üç kolda her ham örneğin oracle kontrolü geçti. Bindings, indeks ve motor uygulaması başlamadı. Sonraki seçim için ters mtime anahtarı en dar statik tasarım. Tam 200 üyelik ve sırasını mevcut doğrulanmış erken çıkış karşılıyor. Puanı en çok bu 200 içinde ve yenilik grubu dahilinde eklemek mantıklı. Anahtar eşlemesinin atomik yazma/disk etkisi ayrıca kanıt gerektiriyor. Önce 17 eşleşmeli sorgunun seyrek sonuçta aday doğrulama maliyeti ve mevcut kapı için kullanıcı kararı beklenir.
