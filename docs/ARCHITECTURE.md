# Siftwake mimarisi ve geliştirme geçmişi

Güncel önizlemenin sözleşmeleri [motor kılavuzunda](ENGINE.md).
Aşağıdaki tarihli geliştirme kayıtları, o aşamadaki FDB adını ve sürümlerini kullanır.

12 Kasım: Otomatik revizyon geri kazanımı varsayılan açık. Yazıcı başına
bir revizyon işçisi immutable run referanslarından planı ve çıktıyı
hazırlar. Commit yolu yalnız tamamlanmış sonucu devralır. Aynı sıralı
run öneki doğrulanmadan çıktı yayımlanmaz. Araya yeni run eklenebilir.
İşçinin girdileri, çıktısı ve okuyucu snapshot'ları dosya temizliğine
karşı korunur. Boşta ilerleme için `poll_maintenance()`, bilinçli
senkron bakım için `maintain_idle()` kullanılır. [Doğrulama](BACKGROUND-RECLAIM-DEFAULT-50K-20261112.md)

4 Kasım: [Blok4 karar önerileri](BLOCK4-DECISIONS-20261104.md) ile küçük WAL/
reclaim/Owned API kapsamları ve [2b tasarımı](BLOCK2B-COLD-CACHE-DESIGN-50K-20261104.md)
yazıldı. Kod/varsayılan/format değişmedi; yalnız belge, uygulama onayı bekler.

3 Kasım 3a tanısı: diagnostic request içinde en çok64 term owner + overflow0,
owner/run eşlemesi ve sabit payload gap histogramı eklendi; doğrulama/worker/
format/varsayılan semantiği aynı. SQLite tanı client'ında nested BEGIN hatası
nedeniyle A/A tamamlanmadan duruldu; optimizasyon yapılmadı. Sonraki yalnız
[çalışma alanı onarımında](BLOCK3A-REPAIR-20261103.md) izinli16 kayıt guarded
delete ile temizlendi;50k oracle/41case/kill-reopen/eski okuyucular geçti,
slotlar ready. Yeni ölçüm, harness düzeltmesi veya bakım çağrısı yok.

3 Kasım son cache deneyi: yalnız `diagnostic-timing` içinde startup
`FDB_TERM_CACHE_ARM=K|A|D`; yoksa K, normal build de K. A normal SEG05 page
miss'inde tek process-wide decoder/RAII/cancel scope ile read/CRC/decode'u
metadata mutex'i dışına alır; resident+in-flight allowance960KiB, lookup64KiB.
Legacy/oversized fallback seri, strict doğrulama aynı. D K yolunda yalnız page
allowance4MiB; lookup64KiB. Yeni thread/WORKERS izni/kalıcı format yok.
K/A/D ortak bounded eviction/owner sayaçları kullanır. Normal wall'da ayrıntılı
timing kapalı, açık Request tanı örnekleri ayrı tutulur. Kaynak/indeks CRC,
snapshot sequence/pin ve exact/capped semantiği korunur. İki aday da net toplam
gap kazancı/normal41 kapısını birlikte geçmedi: default değişmedi, **Ek-TC** kapandı.
Bu, brifteki Blok 2'nin kapanışı değildir; ölçek kapsamı KISMEN, gerçek soğuk
cache ve uzun snapshot başlamadı. [Brife göre durum](BRIEF-BLOCK-STATUS-20261103.md).
[Sınırlar, kaynak SHA ve bütün sonuçlar](TERM-CACHE-50K-20261102.md).

Aşağıdaki kayıtlar önceki adımların tarihsel sonuçlarıdır.

2 Kasım görünürlük tanısı: yalnız benchmark zaman sınırları ve mevcut opt-in
request/commit sayaçları açıldı; motor sourceSHA aynı. Tek4R havuz bloğunda
gapin%99,97'si ilk sorgu,%98,6'sı posting/sözlük hazırlığı; snapshot hazırlığı
commitin içinde küçük. Terim önbelleği süreçte ortak; miss sayfasının
read/CRC/decode'u cache guard içinde. Kilit edinimi/read-decode süreleri
ölçüldü; mutex sahibi/OS-cache/scheduler nedeni ölçülmedi. Optimizasyon yok.
[Ayrık timeline,nested sayaçlar ve profil sınırı](VISIBILITY-PHASE-50K-20261102.md).

Aşağıdaki kayıtlar önceki adım sonuçlarıdır.

2 Kasım B'de engine kaynakları accepted try/seri default ile SHA eşit kaldı.
Yalnız ayrı benchmark koleksiyonları/araçları eklendi. Ters-mtime başa ekleme,
atomik mtime sil+ekle,1000B yol/1017B ID,eski snapshot/CRC/kill/legacy geçti.
Commit kapısı geçti; görünürlük ve havuz okuma kapıları KALDI,sonraki işler yok.
Ana50k payload/version korundu;havuz canlı kayıtları temizlendi. Dönen ilk50
payload farklı olduğu için okuma farkı saf key-byte maliyeti değildir.
[Ölçüm yöntemi ve bütün sonuçlar](FRUNNER-KEY-50K-20261102.md).

Aşağıdaki kayıtlar önceki adım sonuçlarıdır.

2 Kasım 2026: kullanıcı onayıyla hibrit200 tek try/seri varsayılan oldu.
Gizli thread-local REFERENCE_WAIT=true eski bloklayan geri dönüş yolunu korur.
İzin yoksa aynı frontier caller'da seri; ek thread/tekrar/bekleme yok.
Exact/serial arama ve opt-in melez API seçimi, cancel/snapshot/CRC/pin/bütçe,
kalıcı biçimler ve kabul edilmiş maske+capped delta aynı. Önceki üç artmama
kapısı KALDI olarak korunur; kullanıcı bilinen CPU/geniş tarama/loadedRAM
bedellerini sonradan kabul etti, eşikler değiştirilmedi. N60 tekrarında normal41
kapısı KALDI: default40/38/38/39, gizli geri dönüş40/40/40/41,
SQLite41/41/41/41.253+161 test/fmt/iki clippy,CRC/oracle,6kill/reopen ve
eski okuyucu geçti. Varsayılan kullanıcı kararıyla korunur; sonraki işler yok.
[Rapor](HYBRID-DEFAULT-50K-20261102.md).

Aşağıdaki kayıtlar tarihseldir.

31 Ekim yan maliyet bloğu: engine kaynak SHA aynı; mevcut diagnostic-timing
ikilisiyle request caller+child CPU, ayrı normal ikiliyle p95, ayrı native
motor prosesiyle private/working set ölçüldü. Normal41 okuma/yazma ESTIMATOR
N60 raw çiftleri; yeni CPU/altılı tarama/RAM dört eşleşmiş çift. Prototip
diagnostics opt-in, `REFERENCE_WAIT=true` varsayılan. 2ms bekleme yok;
format/CRC/pin/sequence/bütçe ve kabul edilmiş maske+capped delta aynı.
Yazma korunum ve D60/15 kapıları geçti; CPU/geniş tarama/loadedRAM artmama
kapıları kaldı. Yeni çalışma veya varsayılan değişikliği yapılmadı.
[41 sorgu ve maliyetler](SIDE-COST-SUMMARY-50K-20261031.md) ·
[Ham ölçümler ve kapsam](SIDE-COST-50K-20261031.md).

Aşağıdaki kayıtlar önceki turların tarihsel sonuçlarıdır.

31 Ekim: yalnız benchmark örnekleme koordinasyonu değişti; **motor kaynakları
SHA eşit.** 1R/4R idle 60 ve loaded≥60 gerçek örnek; 16k writer alt sınırı,
her okuyucu 15 tam aktif tur bitirmeden durmaz. 1476 faz satırında p95, max'tan
ayrı. Eşik aynı; kontrol 39/40/41/41, aday 41/41/40/40, SQLite 41/40/40/40:
A kapıları KALDI. `REFERENCE_WAIT=true` varsayılan, tek try/seri diagnostics
opt-in; maske+capped delta korunuyor. 2 ms tek condvar beklemesi yalnız tasarım
notu, uygulama yok. 251 test/oracle/kill/eski okuyucu/fmt/clippy geçti;
format/bütçe/CRC/sequence/pin aynı.
[Ölçüm yöntemi,ham tablolar ve nedensellik sınırları](ESTIMATOR-50K-20261031.md).

Aşağıdaki kayıtlar önceki turların tarihsel sonuçlarıdır.

30 Ekim kapanış: **hibrit200 izin bulunamazsa caller seri frontier prototipi
ölçüldü ve KALDI; varsayılan eski bekleme korundu.** Yeni yol yalnız volatile,
thread-bound diagnostics scope ile opt-in: bir `try_lock`, izin yoksa mevcut
cursor/heap/verifier ile seri devam, yeni worker/parallel scratch yok. İzin varsa
aynı RAII/min-grant muhasebesi; exact/serial, snapshot/CRC ve biçimler aynı.
4R A34/36/38/36, yazma−%10,40, geniş zx/CPU ve loaded motor RAM artışı nedeniyle
sonraki aşamaya geçilmedi. D ingest/fresh-idle60/15MiB ve251+159 test,
oracle/kill/eski okuyucu geçti. Kabul edilmiş merge maskesi ve capped delta
korunuyor. [Kapanış ve bütün sınırlar](HYBRID-SERIAL-50K-20261030.md).

Aşağıdaki kayıtlar önceki turların tarihsel sonuçlarıdır.

30 Ekim son durum: **Adım1/2 KABUL; A kapısı KALDI; D motor-only RAM GEÇTİ.** Dört no-reset çiftte FDB40/41,37/41,39/41,36/41. Idle üreticisi50,69–397,12ms(medyan227,18),timmy110,58–435,11ms(231,06); kaynağı yalnız gürültüye bağlanmadı. Gerçek profile p95 örneklerinde üreticisi326msnin290msi,timmy177msnin148msi ortak hibrit işçi izni Condvar beklemesi; term mutex≈0,003–0,007ms.1R/4R/few ve gerçek cache hit/miss/CPU/sequence tablosu var. Motor prosesinde aday ingest peak private15,18–15,39MiB,fresh idle2,30MiB(60/15kapıları geçti);runtime+tek giriş buffer dahil,model/oracle/history/profil/katalog dışarıda. RAM yük altıquery kapsamını kapatmıyor. Optimizasyon uygulanmadı;izin beklerken caller serial devam yalnız öneri.100lü/B/C/2,6sn/WAL handle başlamadı. Reclaim default kapalı;case34/geniş negatif yerleşim,signed-zero,yazma/bakım vequeryRAM/disk açık. [Kapı tablosu,kanıt ve tek öneri](READ-ADMISSION-RAM-50K-20261030.md).

Aşağıdaki kayıtlar tarihsel sonuç/kararlardır.

30 Ekim güncel: **Adım1 kullanıcı kabulü korundu; capped delta uygulandı ve ayrı ölçüldü. A4R+tekli sorgu kapısı KALDI (39/41 geçti); duruldu.** Üreticisi idle79,98→loaded288,70ms (sınır159,97); timmy86,67→199,13ms (173,34). FDB throughput%91,40 /SQLite%71,10 ve commit4,90/16,02/23,26ms p95/p99/p99,9 GEÇTİ; max48,48ms,>100ms0.249 test/fmt/default+diagnostic clippy,oracle/kill/eski okuyucu geçti. Yazmasız maske sayıları gerileme/gürültü diye sınıflanmıyor: neden atfı kanıtlanmadı. Yeni yazmasız maske kapı koşusu yapılmadı; delta-only 1R/4R ayrı ölçüldü. Motor-only RAM D ölçülmedi; benchmark process RAM o kapı değildir.100lü/D/B/C/E/WAL düzeltmesi başlamadı. Biçim/256KiB/default exact/serial,full shadow/pin/CRC aynı; yeni100k yok. Reclaim default kapalı. Yazma/bakım, arama regresyonları/case34, disk/RAM/eşzamanlı yük,signed-zero,500 drain ve eski2,6sn uç açık. [Güncel kapılar ve kötü sonuçlar](CONCURRENT-DELTA-1-50K-20261030.md).

Aşağıdaki kayıtlar önceki kararların tarihsel kaydıdır.

29 Ekim güncel — **SONRADAN REVİZE:** kullanıcı eski sonuçları gördükten sonra sorgu/uzun-tekli kapılarını değiştirdi. Mevcut ham veride sorgu41/41 GEÇTİ; uzun tekli p99,9 kontrol43,68/yüklü44,30ms, >100ms3/4 adet (%0,00916/%0,01221). Eski KALDI tabloları aynen korunuyor. Throughput FDB%80,11 /SQLite%73,97; Dirty500291–292ms,4,32–4,44MiB geçti. 1–4 profil tamamlandı: hızlı case0/3 aktif delta taraması,case39/40 posting/cache beklemesi; büyük yeni commit uçlarında WAL handle açma çağrısı baskın. Eski74,84/125–200ms uçlarla aynı neden oldukları bilinmiyor. [Eski/yeni kapılar ve bütün ölçülen profiller](WRITE-REVISED-PROFILE-50K-20261029.md). **4R+100lü yeni arama kapısı KALDI:16/41.** Tamamlanan tek dengeli çiftte case0 74,36/case3 84,76ms; throughput FDB%100,17 /SQLite%72,18 geçti.100lü p95 35,49–37,72ms ama max2,60–2,67sn;4R process peak private162,41MiB(model/oracle/history dahil). Durma kuralıyla ek SQL kolu amaçlı sonlandırıldı; sonuçlara katılmadı ve slot aborted_requires_owner_reset işaretlendi.100lü ayrı profil/500lü drain ve Frunner anahtarı BAŞLAMADI.3 kill/reopen+eski okuyucu ve testler geçti. Raporda capped delta ilkN erken durma tasarımı yalnız öneri; uygulama yok. Optimizasyon yok; snapshot.mask düzeltmesi ayrı onay bekliyor. Aynı881756DA ilk50k,sabit slotlar; source/private/,kalıcı biçim,256KiB ve varsayılan exact/serial aynı. 100k/ön filtre/Blok3/4/C ABI/gerçek-soğuk/uzun snapshot yok. Önceki sonuçlar aşağıda tarihseldir.

29 Ekim: sorguya özel kontrollü posting sayfaları + ilerleyen lower-bound
cursor eklendi. Geri giden ID/evicted hint güvenli binary fallback kullanır;
CRC/ID-sırası,256KiB/8MiB/512KiB bütçeleri ve kalıcı biçimler aynı.
Optional alan bütün zorunlu cursor'lardan sonra ayrılır. Exact/serial default,
melez 200/cancel opt-in kaldı. [37-case p95/CPU ve açık CPU kapısı](POSTING-PAGES-50K-20261029.md).
[Test deadlock'u](PARALLEL-TEST-DEADLOCK-20261029.md) test-only path pause ile
çözüldü; üretim working pool artırılmadı. Entry256KiB sınırı değişmedi;
100k yeni max200KB kullanıcı corpus'unu bekliyor. Ön filtre/Blok3/4/C ABI yok.
Önceki sonuçlar tarihseldir.

28 Ekim [Türkçe corpus ölçek ölçümü](TRWIKI-SCALE-20261028.md):
bu tur motor kaynakları ve kalıcı biçimler değişmedi; exact/serial varsayılan,
melez 200/cancel opt-in, join/CRC reuse ve reclaim default kapalı.
50k RAM/strict-open geçti, capped arama kaldı.100k streamed ingest,
tek kodlanmış entry 256 KiB sınırında 444345B metni reddetti; atomik grup
görünmedi. Bu 64 MiB transaction sınırı değildir. Küçük posting probe'ları
tanıda baskın; sayfalı/ilerleyen okuma önerisi uygulanmadı. Uzun snapshot,
50k yazma ve soğuk cache ölçümleri [açık işte](OPEN-WORK.md) bekliyor.
İlk paralel test takılması ayrıca açık; seri test tekrarları geçti.
Aşağıdaki eski karar ve sonuçlar tarihsel kayıttır.


28 Ekim son ek: [melez/cancel tasarım](HYBRID-CANCEL-DESIGN-20261028.md) ve
[ölçülen KALDI sonucu](HYBRID-CANCEL-50K-20261028.md). Melez serial200'den
sonra aynı cursor/scratch/pending ID'leri dinamik source kuyruğuna devreder;
prefix tekrarlanmaz. Negatifte+%6,50 p95 nedeniyle default değildir.
`CancelToken` sticky/cloneable; Database ve Snapshot first-page/exact deney
API'leri opt-in iptal taşır, `Error::Cancelled` kısmi sayfa değildir. Normal
token progress sayacı tutmaz; observed token yalnız diagnostik tanıktır.
Permit beklemesi2ms checkpoint; tek belge senkron I/O/fold ve metadata içi
zorla kesilmez, kaynaklar önceden doğrulanmış olmalıdır. Caller UI request-ID
ile bitiş/cancel yarışını çözer. Background açılış ayrı yaşam döngüsüdür.

Aktif iptalli delta belge belge sınırlı ilerler; owned exact JSON projection,
light Value equality kontrol davranışlarını korur. Normal yolların signed-zero
farkı ayrı açık semantik konudur. WAL/payload/SEG biçimi değişmedi.
Yeni açılış hedef50k≤1000ms/100k≤2000ms; tüm kaynak/directory/index CRC
background kontrolü sürer, kaynak başına lazy bu tur yapılmayacak. Türkçe
corpus offline hazır, yeni DB ölçümü melez kapısı nedeniyle başlamadı.
Ön filtre/bitset/position yalnız offline; Blok3/4 ve C ABI yok.
Aşağıdaki önceki300ms ve lazy önerisi tarihsel karardır.


28 Ekim son durum: [50k capped/exact deneyleri](CAPPED-EXACT-50K-20261028.md)
opt-in Rust API'dir. `search_first` global key heap/candidate cursor ile N'de
durur; total `Exact(n)` veya `AtLeast(n)` ve sequence/health taşır. Offset0,
limit1..200. `search_with_execution` exact sayımı korur; en fazla4 işçi,256KiB
coalesced payload window ve yalnız açık seçenekle pinli kaynak CRC reuse.
Serial cap8MiB posting workspace, paralel worker512KiB; bunlar proses RAM'i
değildir. Snapshot aynı API'yi kendi sabit commit sürümüyle sunar.

`OpeningDatabase` ayrı clean-MAN03/native prototiptir: foreground lock/manifest/
source header/pin, background kaynak+SEG05 directory+index CRC, ortak en fazla4
worker. Pending yazı API'si yok; `try_finish` aynı DB/lock/pin'i devreder.
Bu ilk sürüm kaynak başına erken sonuç yerine **tüm strict doğrulama bitişini**
bekler; hazır handle tek başına başarı değildir. Cache eksik/bozuksa ERR_REBUILD,
arka planda cache rebuild yapılmaz. Normal `Database::open` seri/strict kalır.
Yeni ilk arama≤300ms kapısı [306–757ms ile KALDI](BACKGROUND-OPEN-50K-20261028.md);
burada duruldu. Biçim değiştirmeyen ilk prototip default değil.237 test ve
kill/eski okuyucu oracle'ı geçti. Query4/capped4 150ms kapısı geçti; CPU artışı raporda.
[Ön filtreler](PREFILTER-OPTIONS-50K-20261028.md) yalnız tahmin/onay bekliyor.
Kaynak/WAL/manifest/SEG formatı ve0.1 fixture aynı.100k gerçek corpus bekler;
Blok3/4 ve C ABI başlamaz. Aşağıdaki eski durumlar tarihsel kanıttır.

28 Ekim: Blok1 kabul edildi; [Blok2 ilk50k ölçüm kapısında durdu](BLOCK2-SCALE-50K-20261028.md).
RAM/ortak kelime hedefleri geçti;15/38 pooled arama p95'i 10k'nın5 katını aştı.
Yalnız benchmark/catalog/oracle araçları değişti; motorun kabul edilmiş Blok1
kaynak SHA'ları aynıdır. Biçim/varsayılan değişmedi. 100k/soğuk/uzun snapshot,
kalan50k yazma profili ve Blok3/4/C ABI'ye geçilmedi.

27 Ekim son ölçüm: [güncel kapılar](WRITE-HARDENING-GATES-10K-20261027.md).
30tur1c/1d ve yeni%75/SQLite100'lü throughput ölçütü geçti. Snapshot/commit
profilinde eski419ms tekrarlanmadı; handle hazırlığını worker'a taşıma koşulu
doğrulanmadığı için o değişiklik yapılmadı. `start_write_profile(capacity)` /
`take_write_profile()` yalnız opt-in volatile, frame sayısıyla sınırlı wall
izleyicisidir; hedef operation sequence ve her yayının visible sequence/WAL
ID'sini tutar. Varsayılan kapalı, snapshot/source/worker pinlemez, kaynağa
yazmaz. İç içe fazlar örtüşür. Yeni233test ve her adımın kurtarma/compat
kanıtı raporlardadır;100'lü4R arama/RAM ve büyük commit uçları açıktır.
Blok2/3/4 ve C ABI yeni kullanıcı onayına kadar başlatılmaz.

27 Ekim Blok1: opt-in küçük WAL katmanı256 anahtar/8MiB fiziksel WAL'da
adres/proof kesitini dondurup worker'da kaynak+indeks hazırlar. Tail standart
eski/yeni WAL'lara sync edilir; hazır run+tail tek manifest ile yayımlanır.
128-entry/8MiB çağrı,2048-key/64MiB hard WAL ve Options sınırları; shared
worker8MiB/intake6MiB bütçesi. Eski snapshot eski adres/WAL pinini korur.
Kalıcı format değişmedi; eski okuyucu testi şartı korunur.
`start_merge_all()` / `merge_all()` (0.4.0-beta.3, 26 Aralık 2026 kullanıcı kararı)
bütün run'ları tek geçişte en çok 2^20 canlı belge ve 1 GiB kaynaklık run'lara
birleştirir. Kendi şeridi (`Lane::Whole`) vardır:
commit'ler ve küçük birleştirmeler onu beklemez; istekten sonra gelen run'lar
girmez. Daha yeni *run'ların* örttüğü sürümler ve en eski girdiyi içeren grupta
silme kayıtları yazılmaz; yalnız WAL'ın örttükleri kalır. Unix'te çıktı dosyaları
yazılırken 50 ms'de bir diske itilir (`Pace`): itilmezse ext4 yüzlerce MB'ı bir
commit'in sync'i içinde yazıyordu (1 s). Kapanış adımı iptal eder. Büyük çıktı
262.144 kayıttan büyükse arka plan sürüm temizliği onu yazamaz; en az beşte biri
örtülüyse aynı şeritte tek başına yeniden yazılır. Dosya biçimi aynıdır.

Otomatik büyük birleştirme (`Options::large_merges`, varsayılan açık; 27 Aralık
2026 kullanıcı kararı): yan yana en az 8 dolu run (anahtar ya da bayt olarak
`LARGE_MERGE`'ün yarısından büyük) birikince bakım onları aynı kodla tek run'a
birleştirir (`select_full`). En büyük girdi ötekilerin toplamını aşamaz ve çıktı
2^20 belge / 1 GiB'ı geçemez; bu yüzden bir belge yaklaşık bir kez daha yazılır.
Diskte girdilerin iki katı boş yer yoksa ya da adım hata verirse aynı run'lar
yeniden denenmez; yeni bir dolu run, `maintain_idle` ya da yeni açılış dener.
`maintain_idle` sırası gelmiş birleştirmeyi bitirir. `merge_all` elle kalır.
`maintain_idle()` açık bakım+future-orphan GC'sini tek çağrıda bitirir; süre
bütçesi garanti etmez. Yalnız mührü olmayan (yeni yazılmış) koşuları ve bozuk
olduğu bilinenleri baştan okuyup doğrular (0.4.0-beta.3, 26 Aralık 2026
kullanıcı kararı; önceden her çağrıda hepsini okuyordu). Tam kontrol:
`check_now`, `start_check`, `check_integrity`. Strict-open scratch temizliği doğrulamadan sonra,
recovery flush yeni worker başlatmadan önce çalışır. Tombstone ancak daha
eski immutable kaynakta aynı anahtar yoksa kaldırılır; WAL kanıt sayılmaz.
[Tasarım](WRITE-HARDENING-DESIGN-20261027.md) ve
[ölçülen başarısız kapı](WRITE-HARDENING-10K-20261027.md): normal768 uçları
düzelse de4R throughput ve419ms uç örnek nedeniyleBlok1 KALDI. Varsayılan
WAL/reclaim kapalı; sonraki blok/C ABI'ye geçilmedi. Aşağıdaki önceki dönem
ölçümleri tarihsel kanıttır.

26 Ekim son kullanıcı kararı: Adım2 **kabul edildi**, o adımın kapısı kapatıldı.
Ölçülen throughput ve iki arama artışı açık izleme maddesi olarak korunur.
Adım3 artımlı maske/küçük commit/dirty açılış çalışması başladı; aşağıdaki
KALDI sonuçları önceki ölçümün tarihsel kanıtıdır. Reclaim varsayılan kapalı.


Güncel kullanıcı kararı: önceki arama adımının ±%5 kapısı ortam gürültüsü
nedeniyle o adım için kapatıldı; parçalı geniş tarama ve case34 açık kaldı.
Snapshot prototipi bu karardan sonra başlatıldı. Aşağıdaki önceki kapı
sonuçları tarihsel ölçümdür; snapshot tasarımı belgenin sonundadır.
[Adım2 ölçümü KALDI](SNAPSHOT-CONCURRENT-10K-20261026.md): pin/oracle/kill
geçti; throughput ve ek koşudaki iki sorgu kapısı açık, Adım3 başlamadı.

2026-10-26 bakım maliyeti sonucu kullanıcı tarafından kabul edildi; reclaim
varsayılan kapalı kalır. Ayrı sorgu profili, seed maskesinin posting kesişimi
ve payload doğrulamasından önce uygulandığını doğruladı. Query-only
`set_query_visibility_pruning(true)` deneyi görünür kaydı0 segmentleri ve
küçük secondary posting cache'lerindeki görünmez ID'leri daha önce eler.
Cache aynı256KiB sınırda, retain yerinde; source/CRC/schema/sıralı ID kontrolleri
aynı. 37 sorgu kapısı geçmediği için bu da varsayılan kapalıdır. Disk/bakım
politikası değiştirilmedi; snapshot Adım2 başlatılmadı.
[Profil ve sınırlar](REVISION-VISIBILITY-SEARCH-10K-20261026.md).

Önceki maliyet ölçümünde aday varsayılan kapalıydı:
iki normal koşuda 10 tur bakım 13,95/13,50s ile 12s kapısının üstünde,
38 sorgunun 24'ünde p95 kontrol +%5 sınırı aşıldı. Case34 kullanıcı kararıyla
izleniyor. Snapshot ve küçük commit/dirty open adımlarına geçilmedi.
[Maliyet, profil ve kapsam sınırları](REVISION-RECLAIM-COST-10K-20261026.md).

Ölü revizyon geri kazanma prototipi `engine/revisions.rs` içindedir.
`segment_liveness()` immutable segmentlerin key/metadata akışlarını birleştirip
gölgelenmiş kayıt ve encoded payload uzunluklarını sayar; en yeni tombstone
görünür bariyer sayılır. Kaynak/indeks framing ve sözlük byte'ları kayıtlara
tam atfedilmez. Bu diagnostik tarama toplam kaynak kayıt sayısına bağlıdır.
`set_revision_reclamation(true)` açık bakımın boyut katmanı merge'leri bitince
geri kazanma işi planlamasını sağlar; `start_revision_reclamation()` doğrudan
bir işi başlatır. Aday seçim ≥%50 ölü payload'ı önceler; toplam ölü/canlı payload
%20'yi aşınca ≥%20 segmentler de uygundur. En az64KiB kazanç aranır. Tamamen
gölgelenmiş, tombstone taşımayan bitişik kaynaklar doğrulandıktan sonra çıktı
kopyası/indeks yazımı olmadan aynı job içinde emekli edilir. Görünürlük maskesi
plan ve kopya seçimi için tekrar kullanılır. Eski %20/sabit pacing kıyası
`set_revision_maintenance_responsive(false)` ile açıkça seçilir.
İş başına kaynak≤256MiB, remap≤1MiB, mevcut tek worker/builder/source bütçeleri;
Kaynak kopyası boşta pacing beklemez; get/search/search_into aktifken1MiB
aralıklarla32MiB/s pace edilir. CRC doğrulama ve indeks I/O'su
bant genişliğiyle kısıtlanmaz; metadata maskeleri/map/sonuç/caller tahsisleri bu
tek limitlerin dışındadır. Bunlar tüm proses RAM'i garantisi değildir.
Yalnız daha yeni immutable kaynağın örttüğü kayıt atılır; aktif delta yetki
vermez. Yeni tombstone ve version korunur, posting map u32::MAX ile filtrelenir.
Kaynak CRC/index doğrulaması, mevcut FDBLOG04/TXN2/OFF1/SEG04/manifest03,
manifest yayımı ve Weak/pin emekliliği aynıdır. Başka reader açıkken kaynak
silinmez; son pin bırakıldıktan sonraki reclaim eski dosyaları toplar.
Yazıcı yalnız yayımlanmamış responsive revision işini cooperatively iptal edip
join eder; sonra input/builder lease alır. CRC/native entry/posting refill
sınırlarında cancellation kontrolü, pacing için uyandırılabilir Condvar vardır.
Tamamlanmış job install edilebilir. Normal merge drain davranışı aynıdır;
fsync/OS I/O zorla kesilmez. Bu bir snapshot API veya her evre için gecikme
garantisi değildir. Sürekli iptal edilen bakımın disk sınırı ayrıca açıktır.
Yeni kaynağın son CRC/şema doğrulamasından önce immutable lease alınır; aynı
handle ve doğrulanmış records-only builder/index yayımlanan Run'a taşınır.
Tekrar source open/validation ve gereksiz trigram üretimi önlenir.
[Önceki disk/kurtarma kanıtı](REVISION-RECLAIM-10K-20261025.md).

2026-10-24 merge posting cursor'u input başına bir kez kurulur;mevcut
8KiB tampon merge ömrünce tekrar kullanılır. Her terimde posting,
consumed/available/position ve previous/mapped_previous sıfırlanır;
eski byte'lara yeni positional read olmadan erişilmez. Kaynak/indeks CRC,
sıralı ID/map/bounds/duplicate kontrolleri ve çıktı codec'i aynı. Cursor
Vec'i input sayısına bağlıdır;bu tüm merge/proses RAM sınırı değildir.
Normal ilk10k/iki çift/API akışlı toplam-%3,01,owned-%2,54,ikisi2/2 düşük;
ayrı bakım yalnız1/2 çiftte düşük ve önceki+%11,97 nedeni kanıtlanmadı.
CPU akışlı-%1,75/1 çift düşük,owned-%3,19/2 çift düşük. OS private/WS
medyanları akışlı+2/+244KiB,owned+136/+304KiB;genel RAM kapısı açık.
Disk349.805.698B/API içi byte eşitliği ve sekiz full10k oracle geçti.
Diagnostic span'ler tek ingest/drain sınırına göre wall sürelerini ayırır;
iç içe/worker span'leri toplanamaz. Önceki fold/gram/posting kazanımları,
kalıcı format/feature/dependency/WAL/protokol aynı;kesik/bozulma/kill
kontrolleri geçti. Geniş38-case12 düşük/26 yüksek;yoğun100 örnekte
QUİXOTE+%12,60/0 çift hızlı,the1+%5,68/1 çift hızlı p95 açık. Önceki
farklı oturum artışları kapanmaz. Genel arama/CLI,RAM,bakım,açılış,disk ve eşzamanlı/
soğuk işler açık. [Kanıt ve sınırlar](MAINTENANCE-WORKSPACE-10K-20261024.md).

2026-10-24 RAM gram posting eklemesinde normal bounded yol sıralı başlık/
gövde birleşimini64 referanslı parçalarla mevcut sözlükte tarar. Parça başına
en fazla8×input sözlük girdisi ziyaret edilir;eksik ve cap sonrası anahtarlar
exact lookup'a döner. Gram üst sınırı<64 veya sözlük>16×üst sınırsa scalar
yol korunur. Posting temsilleri,slot geri kullanımı,builder byte muhasebesi,
sorgu,kalıcı biçim/feature/bağımlılık/WAL aynı;önceki fold ve gram sıralama
korunur. Normal iki çift/API akışlı toplam-%4,16/CPU-%6,21,owned CPU-%4,96
fakat toplam+%0,19/1 çift düşük:yalnız dar CPU/akışlı toplam adımı tutulur.
Son bakım akışlı+%26,07/owned+%11,97,ikisi2/2 yüksek;neden ayrıştırılmadı.
Akışlı private+166KiB/WS+396KiB,ikisi2/2 yüksek;owned RAM yaklaşık aynı.
Disk349.805.698B ve API içi source/index/ready byte'ları aynı,sekiz full10k
oracle geçti. İlk38-case23 düşük/15 yüksek;yoğun100 örnek/yol the/1+%11,56
(0/2 hızlı),the200+%3,95/quixote28/10+%8,53(1/2 hızlı) pooled p95 açık.
Frankenstein pooled-%2,01 ama çiftler0/2 hızlı;tipik/p95 farkları kapatılmaz.
Genel RAM/arama,owned latency,bakım,açılış/disk/eşzamanlı/gerçek-soğuk açık.
[Tasarım,teşhis ve sınırlı sonuç](POSTING-MERGE-10K-20261024.md).

2026-10-24 uzun gövde gram çıkarımı normal bounded profilde sınırlı sayısal
sıralama kullanır. Önceki tam-anahtarlı1024 giriş cache ve scalar packing
aynı;cache miss'ler en fazla8192 u64 pending tamponda sort/dedup olur.
Taşmada eşsiz parça mevcut sayısal ağaca eklenir;sonuç aynı sıralı String
kümesidir. Pending eleman alanı en fazla64KiB;fallback ağaç/sonuç/proses RAM
sınırı değildir. Bağlama yalnız folded>=1024 byte BodyCache yolu;query/kısa
gövde ve önceki hızlı fold aynı. Diagnostic tree-probes artık ağaca sunulan
parça anahtarlarını,cache-misses ayrı bütün miss'leri sayar. Yeni format,
feature,dependency veya WAL/kalıcılık değişikliği yoktur.
Normal iki çift/API akışlı toplam-%10,24/CPU-%14,86,owned toplam-%19,16/
CPU-%18,05;hepsi2/2 düşük. Owned çift farkları-%13,17/-%24,51,genel tahmin
değildir. Sekiz full10k oracle ve API içi source/index/ready byte-eşitliği
geçti;disk aynı. Son bakım karma,akışlı WS+400KiB/2 çift yüksek;genel RAM,
arama,açılış ve concurrent/cold açık. İlk38-case13 düşük/25 yüksek p95;
100 örnek/durum yoğun tekrarda beagle+%6,38,frankenstein+%8,96,the200+%1,96
p95 iki çiftte yüksek kaldı;man-%15,93/son sayfa-%0,58 iki çiftte düşük.
Genel sorgu kapısı geçmedi,artışlar kapatılmadı;normal yazma kazanımı tutuldu.
[Tasarım,dar ön test ve normal yazma kanıtı](GRAM-SORT-10K-20261024.md).

2026-10-22 yazma kazanımı yeni uygulamayla normal bounded profilde korundu.
`BodyCache` miss'i ayrı call sınırındaki `fold_for_intake` üzerinden mevcut
`fold_into`yu kullanır;String kapasitesi scalar sınıfıyla eşlenir,Unicode
genişleme/kısalma ve çıktı eşitliği testlidir. Referans profil scalar kalır.
Test-only scalar/exact/rounded seçimi normal library/CLI'ye derlenmez;
yeni feature/format/durability veya sorgu mantığı değişikliği yoktur.
Normal4 çiftte akışlı toplam-%4,51,owned-%4,81;CPU ikisinde4/4 düşük.
Genel RAM/arama kabulü geçti denmez:karma man p95+%19,74,tek man kontrolü
+%1,26/3 çift hızlı/cycle p95 aynı;CLI quixote kuyruğu da açık.
[Ayrıştırma,düzeltilmiş test,etkin karar ve kanıt](INTAKE-FOLD-RECOVERY-10K-20261022.md).

2026-10-21–22 intake normalleştirme ayrı deneyi reddedildi. Bounded
BodyCache miss'inde mevcut `fold_into` kullanımı dar aşamada-%81,6,
gerçek akışlı toplam-%3,77/owned-%5,62 verdi;fakat private RAM azalmadı
ve sıcak AND CLI p95+%7,20 aynı CPU çekirdeğinde4/4 çiftte tekrarlandı.
Runtime geri alındı;BodyCache scalar fold,delta/flush/bütçeler ve bütün
kalıcı formatlar aynı. Yalnız test-only modül+read-only probe ve benchmark
worker/tool ekleri kaldı. Kaynak doğrulaması,feature/dependency/WAL/protokol
değişmez;genel RAM/arama kapısı açık.
[Deney,koşullar,ret kararı ve kanıt](INTAKE-FOLD-10K-20261021.md).

2026-10-20 RAM LZ4 ön testi bağımsız `tools/ram_text_probe` içinde kaldı;
engine'e dependency/feature/codec eklenmedi.200 metinlik gruplarda özgün
gövdeyi bağımsız block/Box olarak saklamak-%34,17 alan verdi,ancak sahipli
UTF-8 sonuç hazırlama1/50/200'de4/4 süreçte yavaş. CRC modu ayrıca ölçüldü.
Ön kapı reddedildi;normal delta/arama/builder ve kalıcı kaynak/cache aynı.
RAM sayaçları değil metin kapasitesi toplamlarıdır;DB araması ölçülmedi.
[Tasarım,sınırlar ve ölçüler](RAM-TEXT-LZ4-10K-20261020.md).

2026-10-20 owned RAM teşhisi: watermark flush'ı sonraki geçerli commit'e
kaldığından önceki1k resident belge+folded indeks ile yeni500 input çakışıyor.
`diagnostic-memory` altında opsiyonel `install_observer` callback'i commit
aşamalarının allocation snapshot'ını alır; normal derlemede çağrılar yoktur.
Erken flush+hızlı intake fold4 çiftte private-%16,67/toplam-%3,92 verdi;
ancak watermark sonrası6 CLI sorgusunun tamamı4/4 çiftte yavaşladı.
Her iki runtime değişikliği geri alındı; bounded owned/delta watermark,
fold,kalıcı biçimler ve feature'lar aynı. Caller Vec RAM'i/genel arama kapısı
kapanmadı. [Teşhis,reddedilen prototip ve kanıt](OWNED-MEMORY-10K-20261020.md).

2026-10-18–19 yazma adımı: normal bounded profilinde `finish_delta`, RAM slotu
ile checkpoint kimliği arasındaki eşlemeyi bir kez kurar.4 byte/slot geçici
Vec her posting girdisindeki Key/BTreeMap aramasını kaldırır. Boş slot,
eksik Key ve hedef sınırı kontrol edilir; remap sonrası sıralama/yinelenen ID
kontrolü korunur. Slota yeniden atanmış kimlik kalıcı sıra sanılmaz. Bounded
olmayan merge bileşeni eski lookup yolunu korur. Kaynak/WAL/manifest/payload/
cache/protokol ve feature'lar aynı; tablo diske veya sorgu cache'ine yazılmaz.
Normal akışlı toplam -%18,12/4 çift,owned -%25,90/2 çift ve CPU kazancı var.
Owned OS private+310KiB/WS+454KiB,streamed son bakım ve genel query p95/RAM
kapıları açık. [Teşhis, ölçüm ve doğrulama](WRITE-STAGES-10K-20261018.md).

2026-10-18 sonraki kullanıcı kararıyla sonuç tamponlu V3 normal bounded-engine
profiline alındı. `Database::search_into` çağıranın önceki SearchPage'ini tüketir;
uygun gruplu sorgularda yalnız exact kapasiteli String'leri tekrar kullanır.
Eski metadata/links filtrelemeden önce bırakılır; içerik her defasında güncel
doğrulanmış baytlardan doldurulur. Hata boş page bırakır. İlk kullanım, limit1,
direct ve checked-payload capture sorguları normal aramaya döner. `search`
imzası ve sahipli sayfa semantiği korunur; CLI/dış entegrasyon yapılmadı.
Kalıcı format, bağımlılık ve feature değişikliği yoktur. Önceki genel hız/RAM
kapısı geçmedi; geçiş kullanıcı kararıdır ve kalan p95/RAM işleri açıktır.
[Güncel kullanım ve doğrulama](RESULT-BUFFERS-ACTIVE-20261018.md).

## Geçişten önceki deney kaydı

2026-10-18 sonuç metni tamponu prototipinin genel geçişi reddedildi.
Arşiv yamasındaki `search_into`, çağıranın eski sonucundan yalnız metin
String'lerini taşıyor, diğer metadata'yı filtrelemeden önce bırakıyor ve
yalnız exact kapasiteyi tekrar kullanıyordu. Baytlar her çağrıda yeniden
okunup CRC/schema/UTF-8/key/version doğrulanıyordu; yeni format veya feature
yoktu. Tekrar edilen 200 sonuçta güvenilir dar kazanç çıktı; mevcut normal
okuyucunun p95 artışı ve küçük sayfa farkı kapanmadı, OS RAM azalmadı.

Engine/payload/segment ve ilgili test kaynakları f89b827 HEAD blob'larına
byte-eşit geri döndü. Yeni API/helper normal kaynaklarda bulunmaz. Deneyin
tam kodu, worker'ı ve testleri uygulanabilir patch'te; aktif kodda yalnız
bağımsız, read-only metin aktarım ölçüm aracı ve benchmark araç desteği kaldı.
Eski doğrulamalar, feature'lar, Cargo ve kalıcı kaynak/cache formatları aynı.
[Deney, kabul kararı ve kanıtlar](RESULT-BUFFERS-10K-20261018.md).

2026-10-18 hydration profili tamamlandı. Yalnız `diagnostic-timing` altında
result read/CRC/schema/UTF-8, Key/title/text kopyası, fields/links oluşturma
ve key/version kontrolü ayrı ölçülür; normal derlemede sayaç yoktur.
Checked borrowed view ve owned decode'un iki-geçişli metadata yolu,
tahsis sırası ve64KiB ortak sonuç penceresi korundu. Tek-geçişin iki
varyantı ve ayrı128KiB sonuç penceresi hız kabulünü geçmeyip geri alındı.
Normal ABI/API/format/dependency/feature değişmez. Profilde String tahsisi+
kopyası baskın; allocator/memcpy/first-touch ayrı atfedilmedi. Sonraki
bağımsız hipotez caller sonuç tamponunun tekrar kullanılmasıdır; yeni
ömür/API sözleşmesi ve kendi ölçümü gerekir; bu hipotezin sonraki deneyi
yukarıdaki raporda ölçülüp genel geçiş için reddedilmiştir.
[Profiller, deneyler ve sınırlar](HYDRATION-10K-20261018.md).

2026-10-18 sonraki dar takip varsayılanda korundu: checked reuse sonuç
tamponu, bilinen total ve limitin küçüğüyle bir kez ayrılır. Sonuç Vec'i
50 kayıtta66 yerine52 kapasiteyle döner; ölçülmüş2.464B fazlalık giderildi.
Uygunlukta dördüncü scalar bulununca durulur. Bounded gövde doğrulamasında
ilk1KiB probe korunur, sonraki bloklar4KiB olur; overlap/UTF-8 ve tam fold
semantiği aynıdır. Referans motor1KiB kalır. Scratch'in ek peak heap'i
yaklaşık12KiB artar; canlı sonuç heap'i azalırken OS RAM azaldı denmez.
Beagle iki normal düzende dört çift hızlı; harpoon tipik blok hızlandı,
genel p95/the200 hydration ve kalan sorgular açık.
[Ölçümler ve sınırlar](SEARCH-FOLLOWUP-10K-20261018.md).

## Varsayılan geçişi

2026-10-18 güncel varsayılan: kullanıcı, ölçülen checked-page yolunun
varsayılan motora alınmasını istedi. Önceki arşiv prototipin aynı çalışma
algoritması mevcut `bounded-engine` profilinde etkinleştirildi; yeni feature,
API, codec veya kalıcı format eklenmedi. Genel hız/OS RAM kabul kapısının
geçilmesi bu kararın gerekçesi değildir; kalan farklar açık tutulur.

Grouped hydration, offset=0, limit<=50, en fazla4096 UTF-8 byte sorgu ve
en az bir terimde üçten fazla Unicode scalar koşullarında CAPTURE=true
yolu seçilir. Sözcük adına göre özel yol yoktur. Contains doğrulamasından
geçen aynı slice, private ve sorgu ömürlü `Box<[u8]>` içine kopyalanır;
global Key sırasıyla en fazla50 kayıt/2MiB encoded byte tutulur. Bu bütçe
map/key/result allocation'larını kapsamaz. Sonuç hazırlanırken aynı sahipli
baytların ikinci dosya okuması/CRC'si kaldırılır; schema/UTF-8 yeniden
kontrol edilir. Candidate CRC/schema/UTF-8/key/version ve kaynak lease
korunur; yeni bir disk okuması bu istisnayı kullanamaz. Delta görünürlüğü
ve genel sıra korunur, sayfa dışı kopyalar fallback hydration'dan önce
bırakılır. Büyük kayıt/bütçe dışı sonuçlar ve uygun olmayan sorgular mevcut
okuma yolunu kullanır. `--no-default-features` referans motoru etkilenmez.

Sonuç Vec kapasitesindeki ölçülmüş+2.464B fazlalık ilk geçişte düzeltilmedi;
yukarıdaki takipte giderildi. [İlk geçişin doğrulaması ve sınırlar](DEFAULT-CHECKED-PAGE-10K-20261018.md).

## Önceki deneyler ve kararlar

2026-10-18 kullanıcı arka plan işlerini kapattıktan sonra aynı frozen
executable ile yeniden ölçüldü. Quixote 38-case / 120 örnekte iki kapalı
kontrole göre p95 -%11,64/-%10,59; yoğun 240 örnekte -%13,68/-%14,96.
Geniş/yoğun her iki kontrolde 4/4 süreç hızlı. Uzun negatif +0,9/+1,7µs
artık artışla açık; sayfa artışları dar yükte tutarlı tekrarlanmadı.
Yeni source/API/format/feature yok; genel hız ve OS RAM kapısı açık.
[Kontrollü tekrar ve bütün sorgular](REUSE-REPEAT-10K-20261018.md).

2026-10-18 aynı executable/süreçte off0/off1/on kontrolü tamamlandı.
Normal 38-case 120 örnek/koşulda p95 plasebo da kararsız; genel geçiş yok.
İki normal query-history düzeninde uzun negatif off0'a karşı 4/4 süreçte
p95 artışı verdi; payload read/CRC ve ek heap işi yoktur. Quixote ikinci
read/CRC azalması korunur. Ayrı requested-heap profilinde canlı +2.464B,
52→66 sonuç Vec kapasitesi ×176B ile eşleşti; OS private/WS farkını tek
başına açıklamaz. CPU/wall kontrolünde büyük bekleme gözlendi; process
AboveNormal öncelik bunu bütünüyle çözmedi. Runtime/API/feature/format
kaynakları başlangıca döndü. Ortak boş/negatif yol korunmalı, pozitif
sonuç kapasitesi ayrı düzeltilip ölçülmeli; henüz uygulanmış çözüm değil.
[Kanıtlar ve sınırlar](REUSE-CONTROLS-10K-20261018.md).

2026-10-18 checked-page prototipinde doğrulanmış binary contains slice'ları
global Key sırasıyla en fazla50 kayıt/2MiB encoded byte tutan query-local
private Box alanında denenmiştir. Dönen50 kaydın ikinci read/CRC'si kalkar;
schema/UTF-8 decode sırasında tekrar kontrol edilir. Source/key/version
doğrulaması ve fresh read CRC'si sürer. Offset0/limit<=50/uzun terimli
sorgulara dar yol, oversized/bütçe/deep sayfaya eski fallback vardır.
Const CAPTURE=false eski pair-slot/ordinal/exact allocation yolunu koruyan
ayrı kod üretir. Dar quixote p95-%11,11 (4/4 süreç) fakat geniş15 düşük/
23 yüksek p95, query private+64KiB/WS+170KiB: varsayılan geçiş reddedildi;
bu cache runtime tasarımına eklenmeyecek. Kod/beş yeni test patch'tedir.
Format/feature/dependency,0.1 fixture ve sabit10k verisi değişmez.
[Ölçüm ve karar](CHECKED-PAGE-10K-20261018.md).

2026-10-18 query-only CRC/UTF-8 interleave deneyi reddedildi.8KiB geçerli
UTF-8 parçaları sırayla IEEE CRC durumuna ekleniyordu; tam schema ve
identity korunuyordu. Normal4-case kontrolünde zx4/4 ve holmes3/4 süreçte
daha yüksek p95 verdi. segment/payload kaynakları cb2c19e'a byte-eşit döndü;
unsafe içeren private helper/testler yalnız arşiv patch'indedir. Yeni
format/feature/bağımlılık yok. [Ölçüm ve sınırlar](VALIDATION-CHUNK-10K-20261018.md).

2026-10-17 ikinci payload gruplama prototipi de reddedildi. Kuyruk ve
posting/kesişim döngüsü ayrı inline edilmeyen helper'a alındı; iki erken
dispatch hariç eski fonksiyonlar byte-eşitti. Üç sorguluk400 örnek/variant
kontrolünde the/200 artışı tekrarlanmadı, fakat holmes p95 kazancı da
tekrarlanmadı. Runtime ve testler f6d18dd'a döndü; yeni format/feature/
bağımlılık yok. Genel case-index seçicisi benchmark aracı olarak kaldı;
motor sorgu sözcüğüne göre özel yol seçmez. [Kanıt ve sınırlar](PAYLOAD-ISOLATED-10K-20261017.md).

2026-10-17 bilinen aday payload'larını 64 slot/128KiB, en fazla4KiB gap ve
%5 ek veri bütçesiyle gruplama deneyi reddedildi. Okuma çağrıları azalırken
CRC/schema/UTF-8/key/version ve tarama işi korundu; normal kelimelerde dar
kazanç fakat hızlı sayfalarda açıklanmamış p95 artışı vardı. Genel posting
döngüsüne eklenen kuyruk/branch varsayılanda tutulmadı; segment ve testleri
6eb3a89'a byte-eşit döndü. Mevcut geniş-seed read-ahead ve hydration yolu
aynıdır. Patch, yerleşim analizi, normal A/B, aynı-SHA A/A ve RAM sınırları
[deney raporunda](PAYLOAD-BATCH-10K-20261017.md). Bu tur format değişmez.

2026-10-17 grouped page hydration: seçilen sıralı slotların sayısal
metadata'sı ve key karşılaştırması aynı query-local doğrulanmış yapraktan
okunur. Her decode öncesi yeniden sahipli Key kurma ve metadata lookup
tekrarı kaldırılır. Payload okuma penceresi/CRC/schema/UTF-8/version ve
source lease değişmez; büyük belge fallback'i sürer. Yeni cache/format/
feature/bağımlılık yok; mevcut leaf sınırı 256 KiB ve cursor sorgu ömürlü.
Aynı 10k'da 200 belgeli sayfa normal p95 -%11,04, 4/4 süreç ve16/16 blok;
query/get peak private/WS medyanı artmadı. Genel p95 ve payload I/O açık.
[Ölçümler, testler ve sınırlar](SEARCH-HYDRATION-10K-20261017.md).

2026-10-17 bounded-engine contains: yalnız1–2 küçük ASCII harfinden oluşan
ve Unicode/Türkçe fold'dan üretilemeyen harfleri kullanan sorgu parçaları,
özgün metindeki bütün ASCII case yazımlarıyla kesin aranır. `c/g/i/k/o/s/u`
harfleri veya başka terimler varsa önceki canonical fold/chunk yolu sürer.
Tüm Unicode scalar'ların ASCII katkıları ve hiçbir scalar'ın silinmediği
test edilir; bu özellikler yokluk kanıtını da geçerli kılar. Payload
CRC/schema/UTF-8/key/version önceden doğrulanır; yeni cache/heap tamponu,
format, feature veya bağımlılık yok. No-default reference aynı kalır.
Geniş arama, ayrı profil ve bellek sınırları
[aynı-veri arama raporundadır](SEARCH-STAGES-10K-20261017.md).

2026-10-17 eski nesil temizliği: strict açılış ve başarılı yayın sonrası,
güncel ready yeniden doğrulanıp eski ready'ler, ardından artık referanssız
standart kaynak/cache dosyaları kaldırılır. DB kökü kilit alınmadan önce
canonicalize edilir. Aktif WAL, canlı Run, Weak ile izlenen retired okuyucu
ve Job.output_id korunur. Root'tan büyük/eşit orphan ID bir sonraki yayına
kadar saklanır; allocator ID tekrar kullanmaz. Public `reclaim_obsolete`
önce full integrity yapar; otomatik hatalar yazma sonucunu zehirlemez.
Windows publication write-through rename, Unix directory sync kullanır;
kalıcı biçimler aynı. Süreç sonlandırma güç kesintisi testi değildir.
Mevcut10k'da105 dosya/622,9MB kaldırıldı,973→350MB; canlı17 core dosya
byte-eşit, eski/yeni okuyucu ve10k oracle geçti. Yazma+bakım2 çiftte+%1,34,
open serileri tutarsız; genel performans/RAM kapısı kapanmaz.
[Davranış, güvenlik ve ölçüm](RECLAIM-10K-20261017.md).

2026-11-23 kullanıcı kararıyla açılış, yazma, bakım ve ayar API'si
sadeleşti.
- **Açılış:** `open(dir)` ve `open_with_options(dir, options)`.
  - Doğrulama biçimi `Options::check` ile seçilir: `Sealed` (varsayılan),
    `Strict` ya da `Deferred`.
  - Ayrıca `Options::record_reads`.
  - `open_strict`, `open_deferred`, `open_record_reads`, `open_sealed` ve
    `OpeningDatabase::open_for_search` kalktı; `Page::validation` de
    onlarla birlikte gitti.
- **Yazma:** tek `commit`.
  - `Vec`, `Mutation` ya da `Result<Mutation>` iterator'ı alır.
  - `bounded-engine` derlemesinde akış yolunu kullanır; belge başına geçici
    olarak en çok 256 KiB.
  - Sahipli yol `diag::DiagnosticWrite::commit_owned` olarak kaldı.
  - `commit_streamed_chunks` → `commit_chunked`.
- **Ayarlar:** `Options` içinde: `derived_indexes`, `revision_reclamation`,
  `streamed_wal_layer` (0.4.1'de kaldırıldı), `wal_sync`.
- **Bakım:** uygulamada kalanlar:
  - `poll_maintenance(budget) -> MaintenanceStep`;
  - `maintain_idle`, `wait_for_derived_indexes`, `flush`,
    `check_integrity`.
- **`diag`'a inenler:** birleştirme, eski sürüm temizliği, önbellek
  hazırlığı, oturum içi setter'lar ve teşhis sayaçları
  (`DiagnosticMaintenance`, `DiagnosticSettings`, `DiagnosticInfo`,
  `DiagnosticReader`, `DiagnosticWrite`).
- **`Stats`:** önbellek boyutları artık burada.
- **Disk biçimi değişmedi.**

[Plan](RUNTIME-API-PLAN-20261123.md) · [Ölçüm](RUNTIME-API-50K-20261123.md).

2026-11-23 kullanıcı kararıyla arama API'si tek giriş noktasına indi:
`search(&q)` ve `search_cancellable(&q, &token)`; `Database`,
`Snapshot` ve `OpeningDatabase` aynı imzayı taşır.
- **Sorgu alanları:** `q.sort` (`Sort::Key` varsayılan,
  `Sort::Field { name, order }`) ve `q.count` (`Count::Fast` varsayılan,
  `Count::Exact`). Sonuç tek tip `Page`, toplam `MatchTotal`.
- **Yol seçimi motorda:**
  - anahtar + `Fast` + offset 0 + limit ≤ 200: ilk sayfa yolu (200 seri aday,
    sonra en çok 4 işçi);
  - diğer anahtar sorguları: tam yol;
  - alan: önbellekli sıralı yol (offset 0, limit ≤ 200, yalnız `Fast`).
- **Sıralama alanları açılışta bildirilir:** `Options::sorted_fields` (en çok
  8, varsayılan `["mtime"]`). Listede olmayan alana göre sıralama `Invalid`.
  Bakım listedeki alanların önbelleklerini kurar, listeden çıkanlarınkini
  siler. Sorgunun alanı gizlice kaydetmesi, `Options::mtime_order`,
  `drop_sorted_field` ve `prepare_order_indexes` kalktı.
- **Teşhis yolları:** `siftwake::diag` (`search_with_execution`,
  `search_into`, `search_direct_slots`/`search_grouped_slots`,
  `search_with_waits` vb.).
- **Feature adı:** `mtime-order` → `sorted-fields`.
- **Disk biçimi değişmedi.**

[Plan](SEARCH-API-PLAN-20261123.md). Aşağıdaki 22 Kasım notları
tarihseldir.

2026-11-22: `search_sorted(&q, field, SortOrder)` herhangi bir tam sayı alana
göre ilk sayfayı verir. Eşitlerde anahtar sırası; değeri olmayanlar iki yönde
de sonda.
- **Önbellek:** alan başına türetilmiş SWSRT001 (`run-….sort-<crc32>.idx`,
  alan adı başlıkta). Alan ilk kullanımda kaydedilir; bakım önbelleği arka
  planda kurar.
- **Kayıt:** diskteki dosyalardan geri okunur. En çok 8 alan;
  `drop_sorted_field` siler.
- **Bozuk önbellek:** bozuk veya yabancı dosya kullanılmaz, yeniden kurulur.
- **Reclaim:** bu dosyaları run'ın türetilmiş dosyası olarak tanır.

[Plan](SORTED-FIELDS-PLAN-20261122.md) · [Ölçüm](SORTED-FIELDS-50K-20261122.md).

2026-11-22: sıralama önbelleğinin kurulması açılış seçeneği
`Options::mtime_order`. Varsayılan `true`; `false` olunca bakım yalnız sözlüğü
kurar, `search_recent` aynı sayfayı bütün eşleşmeleri sıralayarak verir.
Diskteki önbellekler her iki durumda kullanılır.
[Ölçüm](RECENT-ORDER-50K-20261122.md).

2026-11-28: sözlük SWWRD003. Kelime, katlanmış metnin harf/rakam dizisidir
(SWWRD002 boşluktan bölüyordu); sözlük yalnız harf/rakamdan oluşan terimleri
cevaplar, diğerleri trigram yolundadır. SWWRD002 dosyaları yok sayılır ve
bakımda yeniden kurulur. [Ölçüm](WORD-DICTIONARY-50K-20261128.md).

2026-11-28: commit, delta flush ve WAL prefix flush'ı run builder kayıtlarını
kaynağı yazarken toplar (`write_run_recorded`); kaynağı geri okuyup
ayrıştırmaz. Her kaynak çerçevesi diskten geri okunup CRC'si yazılan
baytlarınkiyle karşılaştırılır. Merge ve revizyonlar RAM sınırı için
`reused_builder` ile kaynağı okur. Dosyalar aynıdır.
[Ölçüm](INGEST-STAGES-50K-20261128.md).

2026-11-21 kullanıcı kararıyla sözlük (`word-dictionary`, SWWRD002) ve
sıralama (`mtime-order`, SWORD001) da varsayılandır. İkisi türetilmiş
önbellektir: `maintain_idle` sonrası arka planda kurulur, kaynaktan yeniden
kurulabilir. Aynı gün varsayılan profildeki bütün özelliklerin `experimental-`
öneki kaldırıldı (`sealed-open`, `compressed-postings`, `streaming-open`,
`write-pipeline` vb.). Eski adlar takma ad olarak Cargo.toml'da duruyor.
Varsayılan dışı denemeler `experimental-` adını korur.

2026-11-21 kullanıcı onayıyla SEG06 (`compressed-postings`, eski adı
`experimental-compressed-postings`) varsayılan native Run yazıcısıdır. Posting'ler 128 id'lik delta+varint
blokları ve uzun listelerde blok tablosuyla yazılır (`FDBSEG06`/`FDBEND06`,
dizin girdisinde bayt uzunluğu; mühür SWSEAL sürüm 2). SEG05 ve SEG04 run'lar
olduğu gibi okunur ve merge ile SEG06'ya geçer; zorunlu dönüştürme yok.
Bayraksız derleme (`--no-default-features --features
bounded-engine,sealed-open`) SEG06 önbelleğini kaynaktan SEG05
olarak yeniden kurar; `.fdb`/`.ready` biçimleri değişmedi.
[Testler, sürüm ve geri dönüş](COMPRESSED-POSTINGS-TESTS-20261121.md).

2026-10-17 kullanıcı onayıyla SEG05 flag1 varsayılan native Run yazıcısıdır
(2026-11-21'den beri bayraksız derlemede).
Flush/delta posting reuse, merge ve eksik/bozuk cache yeniden indekslemesi,
doğrulanmış FDBLOG04 entry adreslerini doğrudan dictionary'ye taşır. Önce
kopyalı SEG04 üretip dönüştürmez. Reuse sırasında tam belge nesnesi kurulmaz;
tam yeniden indeksleme terim çıkarmak için tek belgeyi çözer. Kayıt/posting
spool'ları checksum'lı ve akışlıdır; nihai directory ikilidir. Tam kaynak CRC
geçmeden builder yayımlanmaz. Sağlam eski cache'ler otomatik yazılmaz;
Legacy kaynaklar ve no-default temel profil SEG04 yolunu korur. WAL/manifest/
kaynak/payload biçimleri aynı. [Güncel geçiş ve sınırlar](DEFAULT-SEG05-10K-20261017.md).

Önceki prototip ve ölçüm geçmişi:
2026-10-17 isteğe bağlı SEG05 cache prototipi: typed binary directory ve
FDBLOG04 source entry referansları; yeni kaynak/WAL/manifest/payload biçimi
yok. Normal builder/onarım/merge SEG04 kalır. CRC/schema/identity ve source
lease sürer; kaynak referansında5/42B entry/frame aralıkları mevcut bounded
read-ahead'e katılır. Tam dictionary taraması sürer, resident adres/belge
tablosu eklenmez. Normal4 çiftte open260→170ms; canlı idx353,7→81,9MB,
private/WS artışı yok.38-case32/5/1 ve yoğun8 sayfa5/3: genel/default geçiş
kapısı açık.133 sabit-slot dosyası deney sonunda eski okuyucuyla byte-eşit
SEG04'e döndü;0.1 fixture aynı. [Wire/API/kurtarma](SEG05-CACHE.md),
[ölçüm ve açık sınırlar](COMPACT-INDEX-10K-20261017.md).

2026-10-17 indeks CRC okuması: `segment::checksum` soğuk/ayrı fonksiyonda
tam prefix'i en fazla1MiB exact-read tamponuyla doğrular. Küçük indeks için
tampon prefix boyutuyla sınırlıdır; EOF bozuk indeks sayılır ve kaynak
rebuild yolu korunur. Header/footer/binding, tam CRC, JSON directory/slot/
sıra ve kaynak doğrulaması aynı. Kaynak/WAL `format::prefix_crc` yolu
değişmedi; yeni format/feature/bağımlılık yok. İki normal dört-çift seride
ilk kullanım -%4,20/-%6,18,8/8 hızlı. Büyük sözlük COW/reuse denemesi yoğun
aramada%5–10 artışla reddedildi; üretimde yok. Geniş arama, Vec RAM, disk,
concurrent/cold işleri açık. [Son kanıt/sınırlar](INDEX-OPEN-10K-20261017.md).

2026-10-17 normal strict açılış: yayınlanmış FDBLOG04 Run kaynaklarında
ayrı prefix CRC ve sahipli belge replay'i yerine tek sınırlı doğrulama geçişi.
Frame CRC'sinden birleştirilen kaynak CRC'si ready checksum'ıyla eşleşir;
frame/schema/UTF-8/key/link/version/sınır kontrolleri ve source lease korunur.
Kaynak tamamen doğrulanmadan cache kabul edilmez. Sağlam cache replay'i
atlatır; eksik/bozuk cache eski builder yoluyla yeniden oluşturulur. Yeni Run,
WAL ve JSON/0.1 yolları aynı; yeni format/feature/bağımlılık yok. Dört normal
release çiftinde430→270ms strict open, pending0; bütün arama/RAM/disk
kapıları kapanmış sayılmaz. [Ölçüm ve doğrulama](STRICT-OPEN-10K-20261017.md).

2026-10-16 varsayılan profil: `bounded-engine`, önceki ölçülmüş
builder-budget birleşiminin aynısını varsayılan derlemeye taşır.
Kaynak cfg'leri yeni ada bağlı; `experimental-builder-budget` yalnız
uyumluluk alias'ıdır. Bağımsız rkyv/WAL-delta/shared-documents/sync-control
deneyleri ve diagnostic sayaçlar açılmaz. Normal commit ve strict open
semantiği korunur; akışlı API artık özel derleme bayrağı gerektirmez.
Yeni kalıcı biçim veya bağımlılık yoktur. Önceki tarihli raporlardaki
default-kapalı durumu tarihsel kanıttır; güncel kullanım/sınırlar
[DEFAULT-PROFILE](DEFAULT-PROFILE.md) içindedir.
[Geçiş doğrulaması ve kalan performans sınırları](DEFAULT-PROFILE-VALIDATION-10K-20261016.md).

2026-10-16 kısa bloklu ölçüm: iki worker oracle'ı resident tutar; DB
her blokta tek süreçte açılır/kaynak doğrulanır/ısınır,25 turdan sonra
kapanıp kilit bırakılır. Kilit veya motor API'si değişmedi. Dört süreç
çifti×8 blok, aynı CPU, diagnostic kapalı. İki farklı-sürüm serisinde8/8
yeni p95 düşük; same-exe kontrolünde the tek-sonuç +%6,44/4 çift yüksek.
Bu yeni benchmark/codegen/cache düzeni önceki kesintisiz oturumun tüm
nedenlerini kapatmaz; yeni motor optimizasyonu/default terfisi yok.
[Kanıt/sınırlar](INTERLEAVED-SEARCH-10K-20261016.md).

2026-10-16 arama teşhisi: yalnız benchmark araçlarına profile-pages,
çağıran-thread çevrim sayacı ve isteğe bağlı CPU affinity eklendi.
Sekiz sayfada1.920 instrumented doğrulamada tüm iş sayıları aynı, body
gram çıkarımı0. Normal aynı-CPU A/A'da ishmael +%4,23 p95; A/B +%3,45,
quixote +%9,64. Ortam kararsızlığı kanıtlı; kod üretimi/yerleşim etkisi
ayrılmadı ve genel/default kapısı açık. Yeni format/bağımlılık/feature yok,
motorun arama davranışı aynı. [Kanıt/sınırlar](SEARCH-ATTRIBUTION-10K-20261016.md).

2026-10-16 body gram üretimi: builder-budget içinde BodyCache'in en az1024B
folded gövdesinde üç21-bit scalar geçici u64 anahtarına paketlenir.1024 giriş/
8KiB stack tablosu tam anahtar eşitliğini kanıtlar; çakışma ağaç probe'una
döner. Tekrarsız set BTreeSet<u64>, çıktı aynı BTreeSet<String>. Whitespace
pencereyi keser. Query grams kaynağı aynı; çıkarıcı inline(never), yalnız write
body yolunda. Yeni kalıcı biçim/feature yok. Son dört paired10k yazma+bakım
31,908→28,241s (-%11,49),4/4 hızlı;122 core dosya sekiz koşuda aynı.
Private commit +88KiB/WS+28KiB medyan; global RAM/hız kapısı geçmedi/default
kapalı. Read matrix33/5,800 örnekli sayfalar1/7; ishmael tek-sonuç +%4,87,
4/4 yüksek. Bu artışlar kapatılmadı; diğer açık işler raporda.
[Ölçüm/uyumluluk/sınırlar](GRAM-BODY-WRITES-10K-20261016.md).

2026-10-16 builder-budget contains: payload CRC/UTF-8/schema/key/version
kontrolünden sonra ASCII parçanın özgün body'deki lowercase/Titlecase/UPPERCASE
yazımı pozitif kanıt olabilir; eksiklik/mixed-case/Unicode eski fold yolundadır.
Body ilk64KiB/UTF-8 sınırı,128-byte stack yazım tamponu, run/query'de8 denemede
en az6 başarı yoksa spekülasyonu durdurma. Boyutlar semantik limit değildir;
ek büyük cache/feature/format yok.56 adayda815→0 body fold/scan, read/CRC56
kalır. Aynı10k/4 pair/800 örnekte dar sayfalar%4–15 düşük, dördü4/4 hızlı;
geniş matrix21/17, genel/default kapısı geçmedi. Diğer açık işler korunur.
[Ölçüm/kanıt/sınırlar](RAW-TEXT-PROOF-10K-20261016.md).

2026-10-15 ölçüm kontrolü: dar posting'lerde aynı256KiB adaptif pencereyi
açma denemesi hedefte payload request56→56, window hit0→0; geniş38-case
9 düşük/29 yüksek. Runtime bütünüyle geri alındı; önceki source lease kalır.
Yeni format/feature/bağımlılık yok. Test runner `-Candidate`/çift `-Pairs`
parametreleriyle aynı executable A/A ve dengeli varsayılan4 çift sağlar;
her sıra/hash/örnek sayısı raporlanır. Özet pooled p95 yanında çift farkı ve
medyanını verir, eski üç-çift logları okur. A/A dalgalanması motor regresyonu
diye sunulmaz; önceki açık işleri kapatmaz.
[Ölçüm ve reddedilme kanıtı](BENCHMARK-CONTROL-10K-20261015.md).

2026-10-15 source lease: builder-budget içinde Windows/plain-path Run dosyası
CRC/schema doğrulamasından önce FILE_SHARE_READ ile açılır. Aynı handle
Arc<DiskIndex> ömrünce kalır; mevcut writer açılışı reddettirir ve son sahip
kapanana kadar write/truncate/delete/rename engellenir. Aktif WAL/Legacy,
reparse/junction ve Windows dışı yollar önceki metadata guard'ını kullanır.
Covering source path guard'ı yalnız bu OS güvencesi varsa atlanır; index
handle guard ve source authorization/ilk tam doğrulama sürer. Yeni format,
feature, bağımlılık veya unsafe yok. Aynı10k/üç çift/600 örnek the /0/1 p95
0,8123→0,2459ms,3/3 hızlı. Geniş matrix14/38 düşük; genel kapı geçmedi,
diğer artışlar açık/default kapalı. [Ölçüm/test/sınırlar](SOURCE-LEASE-10K-20261015.md).

2026-10-15 küçük sayfa teşhisi: diagnostic-timing içinde covering guard,
source path metadata ve index handle metadata span'leri ayrıldı; normal
build'de sayaç yok, mevcut kontroller aynı. Aynı10k/3 proses ×3 warm örnekte
limit1 toplam0,3466ms/guard0,2778ms; fold/scan0. Posting full-prefix ve
GetFileAttributesExW varyantları yoğun sayfa kapısını geçmedi ve kaldırıldı;
Windows dependency/feature eklenmedi, değişmeyen Unicode-aralık normalizer'ı
korunur. Harness --pages-only ile200 örnek/proses ve loglarda limit sağlar.
Bu teşhis aşamasında sahiplik tasarımı açıktı; sonraki uygulama yukarıda.
[Deneyler ve kanıt](PAGE-GUARD-10K-20261015.md).

2026-10-15 builder-budget query normalizer'ı değişmeyen Unicode işaretlerinde
kopyalama aralığını korur; yalnız Türkçe/Unicode fold sonucu gerçekten değişen
scalar'da aralığı böler. ASCII lowercase tüm aralıkta, byte sonucu öncekiyle
aynı. Ek heap buffer/cache yok;32-bayt prefix ve iki-tampon chunk yolu,
CRC/schema/identity/source izinleri, default ve kalıcı format aynı. Aynı10k/üç
çift matrix35 düşük/3 yüksek; zx/the zx/quixote whale3/3 hızlı. İndeksleme
private9,13→9,18MiB, bakım+0,94MiB/WS+0,375MiB ve tek-sonuç sayfasında
0/3 hızlanma nedeniyle genel RAM/hız kapısı geçmedi; default'a geçiş reddedildi.
[Kanıt ve sınırlar](CHANGED-RUNS-10K-20261015.md).

2026-10-15 doğrudan overlap tamponuna normalleştirme ve tek residual parça
varyantı denendi; aynı10k üçer pair32/6 ve21/17. İki parçalı arama gerilemesi
iki denemede0/3 hızlı kaldı; iki runtime değişikliği geri alındı. fold_into ve
iki-tampon chunk döngüsü önceki halindedir. Yeni format/feature/heap cache yok.
[Reddedilen deney ve sınırlar](CHUNK-COPY-REJECTED-10K-20261015.md).

2026-10-14 builder-budget sorgu normalizer'ında ASCII prefix araması dört
8-bayt word'ün OR'u ile32 baytta bir kontrol edilir; mixed blok ve tail mevcut
8-bayt exact-position yolunu kullanır. Güvenli array loads; Türkçe/Unicode fold
sonucu, buffer/cache yapısı, CRC/identity/source guards ve kalıcı format aynı.
Default8-bayt algoritması korunur. Aynı10k/üç pair matrix33/5; zx/the zx3/3
hızlı. Tek RAM/write teyidi indexing9,14MiB/WS13,34MiB,bakım+0,66MiB ve
toplam+%3,41 nedeniyle genel gate geçmedi.
[Kanıt ve sınırlar](WIDE-FOLD-10K-20261014.md).

2026-10-14 builder-budget profilinde bütün canlı kayıtları kaplayan gramdan
iki Unicode karakterlik alt-parça kanıtı da türetilir. Parse sırasında en fazla
64 gram/16 KiB owned kapasite/run; source authorize/fingerprint guards korunur.
Scope ayrılır, kanıt yoksa mevcut payload taraması sürer: izole kısa metin
gram üretmeyebilir, özetten yokluk kanıtı çıkarılmaz. Reversed directory order
geçerlidir ve kısa-parça taramasına döner. Format/default aynı. Aynı 10k/üç
paired `he`132→1,81ms; indexing private9,09MiB/disk aynı/WS+0,30MiB.
Genel matrix15/23 nedeniyle default kapısı geçmedi.
[Kanıt ve sınırlar](SHORT-COVERAGE-10K-20261014.md).

2026-10-14 builder-budget profilinde complete trigram posting'i kesin contains
kanıtı olarak kullanılabilir. Yalnız source kontrolünden sonra authorize edilir;
source/index length+mtime bağları tekrar kontrol edilir, bilgi yoksa payload
doğrulaması sürer. İki karakter/uzun parça için payload taraması aynı, mixed
AND'de yalnız kesin parçalar çıkarılır. Dönen belge CRC/schema/key/version
hydrate edilir. Kaynak/.idx/payload biçimi değişmez, yeni text/result cache yok.
Genel count/prefix yolunu kullanır; offset5000/9950 ölçümünde3/3 hızlı.
Bu tüm aramalar veya ilk pending-source latency için hız garantisi değildir.
[Ölçüm/korunan kontroller/sınırlar](COVERED-TEXT-10K-20261014.md).

2026-10-14 düşük RAM profilinde binary-query record cursor ve borrowed key
karşılaştırması eklendi. Genel tüm-gram Bloom/fence preflight ve mevcut1MiB
directory cache içinde64KiB hot posting konumu/960KiB page payı kullanılır.
Payload CRC/validation/key/version kontrolleri sürer; source/payload formatı
ve default seçimi aynı. RAM'in bu10k profilde kabulü genel heap garantisi veya
hız kapısının kapanması değildir. [Ölçüm/sınırlar](BOUNDED-SPEED-10K-20261014.md).

2026-10-14 opt-in `experimental-builder-budget` altında `commit_streamed`:
tek native staging frame/synced WAL, index-only bitmap delta, işlem sonunda
source/manifest yayını ve resident delta0. Ortak16MiB working allowance,
14MiB intake+builder ve2MiB earmarked cache/scratch; RSS ölçümü değildir.
Posting directory spool ve mevcut IDX byte aralıklarında sparse/page-cache
term dictionary;64KiB/run genel Bloom, AND early-out. Format aynı/default kapalı.
Ölçüm indexing111→9,13MiB; toplam27,24→31,54s ve aktif-data arama gerilemesi
nedeniyle default kapısı reddedildi. [Kanıt/sınırlar](BOUNDED-MEMORY-10K-20261014.md).

2026-10-13 existing experimental-wal-delta encode_located ortak tek-frame
encode kullanır; ikinci payload→frame kopyası kaldırılır. Pending flush
öncesi limit kontrolü, sonrası encode; row offsets/checksum aynı. RAM'de
tam belge yerine WAL referansı ölçüldü fakat delta search hız kapısı geçmedi;
default kapalı. [RAM kazanımı/hız kaybı](COPY-REDUCTION-10K-20261013.md).

2026-10-13 delta gram dictionary scope→gram→posting olarak RAM'de gruplanır;
scope bir kez sahiplenilir, mevcut gram update borrowed lookup kullanır.
Kalıcı Term::Gram sırası/codeci ve document/folded body temsili aynı.
[Üç write/RAM pair ve unflushed delta arama ölçümü](DELTA-DICTIONARY-10K-20261013.md).

2026-10-13 commit frame limit validation pending flush öncesinde korunur;
non-WAL-delta encode pending flush sonrası, başarılı append/sync sonrası
encoded Vec drop delta apply öncesinde yapılır. Aynı codec/durability/source
yolu; yeni feature/format yok. [Indexing private124→112MiB,3/3 pair hızlı](RAM-LIFETIME-10K-20261013.md).

2026-10-13 ASCII prefix araması güvenli8-byte load ile, query token fold'u
aynı sözleşmeli fold_into ile hızlandırıldı. Experimental payload window,
tamamlanan pencerenin en az3/4'ü kullanılmazsa sorgunun kalanında exact read'e
döner; broad seed yarı-live eşiği korunur. CRC/schema/source guards ve
kalıcı biçimler aynı. [11 önceki case düşüşü,36/2 genel matris](REGRESSION-READS-10K-20261013.md).

2026-10-13 experimental-grouped-read altında query-local256 KiB native payload
window: broad seed ve fiziksel adjacency ile etkinleşir; record CRC/schema /
identity ve VFY block/source guard'ları korunur. Default compile dışı, yeni
feature/format yok. [Geniş query%20–22 kazanç fakat11 matrix regresyonu](WINDOW-READS-10K-20261013.md).

2026-10-13 OFF1 string64+ byte için pinned simdutf80.1.5 safe basic API;
kısa/invalid girdide std UTF-8 ile aynı validity ve detailed error korunur.
CRC/offset/typed grammar/doc limits/key/version aynı. Frame reuse/pre-plan
prototipleri regresyon nedeniyle geri alındı; source replay allocation aynı.
[İlk search208→173 ms, warm query%18–27 ve strict/memory sınırları](UTF8-READS-10K-20261013.md).

2026-10-13 ortak IEEE CRC:128+ byte girdide pinned crc32fast1.5.0 runtime CPU
dispatch, küçük başlıklarda mevcut table yolu. Raw state complement sözleşmesi,
crc_combine ve bütün byte/format/checksum değerleri aynı. Strict/deferred,
WAL/source/index/cache kontrolleri korunur; opt-in API kararı değişmez.
[İlk search381→229 ms, strict962→582 ms ve dört warm-query ölçümü](CRC-READS-10K-20261013.md).

2026-10-13 deferred native source doğrulaması: TXN2 frame'ları ortak framing /
whole-source CRC kontrolünden geçer; OFF1 borrowed görünümünde owned belge
üretmeden validate_doc ile aynı key/text/field/link/scope/size limitleri ve
version kontrol edilir. Strict ve experimental-streaming-open replay aynı;
source verified işareti ancak tam kaynak/count/sequence kontrolünden sonra.
[Tekrarlı ilk arama ölçümü](BORROWED-SOURCE-10K-20261013.md).

2026-10-13 opt-in `open_record_reads` + explicit `prepare_record_reads`: REF01
slot→source offset/len/CRC tablosu source end/CRC/sequence veSEG04 root'a bağlı;
SVFY actual source block CRC'si manifest root'a bağlı. Positive get gerçek
source kaydını kontrol eder; negative/tombstone get, search vewrite tam source
kontrolünü korur. Default yollar, source/WAL/SEG04 biçimi ve0.1 aynı.
[İlk get107→0,20 ms; warm-search regresyonları ve sınırlar](SOURCE-RECORD-READS-10K-20261013.md).

2026-10-12 VFY01 derived block checksum cache: explicit `prepare_open_checks`
tam integrity sonrası küçük CRC table yazar; `open_deferred` header/directory
ve touched payload/posting block'larını256 KiB CRC ile kontrol eder. Table CRC,
SEG04 prefix root ve binding şart; cache yok/bozuksa full fallback. Source
kontrolleri aynı; default strict veSEG04/OFF1 değişmedi. [298→60 ms open,
first-use maliyeti ve compatibility testleri](BLOCK-OPEN-10K-20261012.md).

2026-10-12 opt-in `open_deferred`: index CRC/grammar ve active WAL açılışta,
immutable kaynak doğrulaması segmentin ilk kullanımında. Get lookup öncesi,
search ve publication/write öncesi source kontrolleri şart. `check_integrity`
bütün kaynakları ve WAL'i yeniden kontrol eder; stats pending kaynaklarda
provisional. Default strict aynı; format değişmedi. [319 ms open, ilk-use
maliyeti ve güvence sınırları](DEFERRED-OPEN-10K-20261012.md).

2026-10-12 normal immutable open: replay sırasında doğrulanan frame CRC'leri
header/footer ile birleştirilerek manifestteki tam kaynak CRC kontrol edilir.
Ayrı source prefix taraması kaldırıldı; bütünlük karşılaştırması publication'dan
önce biter. Legacy unknown ve streaming-open önceki taramayı korur.
[Beş çift:946→747 ms; bozulma/kill testleri](OPEN-SOURCE-10K-20261012.md).

2026-10-12 aday seçiciliği profili: dar/negatif sorgularda false-positive payload
ve metin normalleştirme maliyeti baskın. Karışık Unicode girdinin ASCII run'ları
topluca dönüştürülür; bütün Unicode scalar eşitliği, CRC ve kesin toplam korunur.
Hedef dört sorguda üç çiftte kazanç; 34/38 p95 düşüş, dört artış raporlandı.
[Profil, SQLite dahil tam matris ve sınırlar](SELECTIVITY-READS-10K-20261012.md).

2026-10-12 geniş okuma matrisi: mevcut 10k DB, 30 query girişi + 8 sayfa,
beşer proses, exact full-document oracle. SQLite comparator p95'inde tüm
senaryolarda FDB hızlı; fakat az/hiç sonuçlu bazı sorgular hâlâ pahalı.
Motor/format değişikliği yok; negatif scan kontrolü küçük koşu farkları gösterdi.
[38 senaryo, get boyutları, p99 sınırları ve kaynak hash'leri](READ-MATRIX-10K-20261012.md).

2026-10-12 normal contains yolu uzun gövdeyi UTF-8 sınırlarında 1 KiB
parçalarla katlar; terim örtüşmesini korur ve tüm AND terimlerini bulunca durur.
Tam payload CRC/biçim/kimlik doğrulaması ve kesin toplam değişmedi.
[Aynı 10k DB: geniş p95 %46–48 düşüş, test ve ölçüm sınırları](CONTAINS-CHUNK-SCAN-10K-20261012.md).

2026-10-12 mevcut 10k DB üzerinde read-only ölçüm: sıcak cache, tam toplam
ve ilk 50 full belge, dar contains p95 FDB10,63 / SQLite19,70 ms.
Geniş sorgular FDB'de ~771–773 ms; delta boş, feature default kararı değişmedi.
[Kapsam, koşu değişkenliği ve hash doğrulaması](CONTENT-READS-10K-20261012.md).

2026-10-12 flush RAM delta dictionary'sini yeniden kullanır; mevcut bitmap
yoluyla birlikte 10k gövde fold/grams geçişi (önce20k), sıfır builder terim üretimi.
Format ve source doğrulaması korunur; default kapalı.
[Aynı belgelerde iki SQLite eşleşmesi](DELTA-FLUSH-10K-20261012.md).

2026-10-12 bağımsız merge posting reuse ölçümü: builder terim üretimi
20k → 10k; 10k belgede son bakım medyanı 24,85 → 4,55 s.
Kaynak/payload doğrulaması sürer, format aynı; default kapalı.
[Corpus, SQLite ve doğrulama sınırları](MERGE-REUSE-10K-20261012.md).

2026-10-12: default TXN2 output tamponu toplam payload uzunluğu ve footer
için önceden ayrılır; frame baytları ve sync davranışı aynı kalır.
[10k tekrar ölçümü ve opt-in bitmap değerlendirmesi](CONTENT-OPTIMIZATION-10K-20261012.md).

## Güncel kalıcı payload: FDBLOG04 / FDBSEG04

2026-10-11 kullanıcı kararıyla yeni veritabanları default olarak native OFF1
ikili belge payload'ı yazar. `FDBLOG04` içindeki `TXN2` binary Batch change
listesini, `FDBSEG04` / `FDBEND04` ise ikili belge payload'larını sürümlendirir.
Manifest ve index directory formatı aynı kalır. rkyv runtime/feature gerekmez;
genel API fields/protokol JSON biçimini kullanabilir. WAL, source/checkpoint,
flush ve merge yeni codec'i kullanır. Contains adayında CRC/grammar/identity
doğrulandıktan sonra title/text ödünç alınır; tüm belge yalnız hidrasyonda çözülür.
Default frame output'u ve query payload tamponu tekrar kopyalamayı azaltır;
normalleştirme ve CRC/UTF-8 tarama maliyeti sürer.

Ek payload-bench dosyası yoktur, ancak `.fdb` ve `.idx` içindeki mevcut payload
kopyaları halen vardır. RAM yerleşimi, directory JSON, source/cache ayrımı ve
index köken doğrulaması korunur. Eski parser/0.1 fixture korunmuştur; eski
veri migration'ı artık ürün gereksinimi değildir.
[Format ayrıntıları ve testler](NATIVE-BINARY-VALIDATION-20261011.md).

[Kalıcı sürümün genel ölçümü](NATIVE-GENERAL-PERFORMANCE-20261011.md): aynı
fold/query/maintenance koduyla default JSON kontrolü, iki 100k corpus ve üçer
eşleşmiş process çifti. Uzun contains 27/27 hızlı, açılış ve uzun belge get
üç çiftte hızlı; kısa yazma/küçük sorgular karışık. Kaynak/index kopyalama düzeni
iki varyantta da korunur; source-offset yerleşimi henüz ölçülmedi. RAM kazancı
gösterilmedi, kısa corpus WS arttı; disk kısa %10,42 / uzun %1,75 küçüldü.

[Yeni SQLite karşılaştırması](NATIVE-SQLITE-GENERAL-20261011.md): native ikili
FDB uzun yaygın/iki karakter/AND sayfalarında21/21 eşleşmiş karşılaştırmada hızlı;
dar sorgu karışık. Kısa yazma+bakımda SQLite üç çiftte hızlı, RAM/diskte küçük.
Bu SQL/schema/cache sözleşmesi genel motor eşdeğerliği değildir; source-offset
düzeni bu ölçümde de değişmedi.

Aşağıdaki JSON/SEG03 ve deneysel performans bölümleri önceki sürümleri ve
ölçüm geçmişini açıklar. Kalıcı payload/codec için bu bölüm güncel sözleşmedir.

### Belge kaydı: FDBLOG06 / FDBLOG07 (28 Aralık)

OFF1 hâli 256 KiB'tan kısa belgeler kısa biçimde yazılır; ilk bayt biçimi söyler:

| Bayt | İçerik | Yazan |
| --- | --- | --- |
| 1 | kısa biçim, sıkıştırılmamış | commit, bakım |
| 2 | varint uzunluk, LZ4 bloğu | commit (128 bayttan uzunsa ve küçülüyorsa) |
| 3 | sözlük CRC'sinin alt 16 biti, varint uzunluk, zstd çerçevesi | bakım, kısa biçim ≤ 2.048 bayt |
| 4 | 3 ile aynı, zstd yerine LZ4 bloğu | bakım, daha uzunlar |

- **Kısa biçim** (`payload/compact.rs`): sürüm, başlık uzunluğu, id, scope,
  collection, fields, links, başlık, metin. Sayılar ve uzunluklar varint;
  OFF1'in 44 baytlık sabit başlığı yok. Daha uzun belgeler OFF1 kalır,
  sıkıştırılmaz ve parça parça okunur.
- **Kaynaklar:** `FDBLOG06` log ve sözlüksüz run (düzeni FDBLOG04), `FDBLOG07`
  sözlüklü run (düzeni FDBLOG05). Depolama biçimi 3.
- **Sözlük:** 64 KiB'a kadar, canlı slotlara yayılmış 2.048 belgenin ilk 1
  KiB'larından zstd eğiticisiyle yapılır; eğitilemezse ham örnekler. Veritabanı
  başına bir kez yapılır, sonraki birleştirmeler onu kullanır ve belleğe bir kez
  alınır. LZ4 de aynı sözlüğü kullanır.
- **Neden iki sıkıştırma:** zstd %20–27 daha küçük ama açması iki kattan yavaş.
  Kısa belgede bu 1 µs'nin altında; sınırsız bırakılınca 50 bin uzun belgede
  kelime içi arama dörtte bir yavaşladı ([ölçüm](benchmarks/short-docs-20261228/README.md)).
- **Denetim:** çerçevede ayrı checksum yok; kaydın CRC'si onu kapsar. Çözülen
  uzunluk tam tutmalı, sözlüğün CRC'si uymalıdır; yoksa `Corrupt`.
- **Eski veritabanı:** OFF1, OFZ1 ve OFZ2 okunur, birleştirme onları yeni biçime
  çevirir. Eski sözlükle yalnız okunur. 0.4.0'ın FDBLOG04 logu açılışta tek
  baytla FDBLOG06 yapılır: 0.4.0 onu sonra `FormatTooNew` ile reddeder, kısa
  kayıtları bozuk sanmaz.
- Derlemek için C derleyicisi gerekir (`zstd-sys`).

### 0.4.0'a kadar run sözlüğü: FDBLOG05 / OFZ2 (13 Aralık)

Bu sürüm bunları yalnız okur.

Bakımın yazdığı run'lar (merge ve revizyon yeniden yazımı) bir payload
sözlüğü taşıyabilir. Sözlük kaynak veridir, `.swdb`'nin başındadır:

- `FDBLOG05`, u32 uzunluk, sözlük (en çok 64 KiB, LZ4 penceresi), u32 CRC
  (uzunluk + sözlük); ardından FDBLOG04 ile aynı TXN2 frame'leri. Kaynak
  CRC'si sözlüğü de kapsar.
- `OFZ2` payload: `OFZ2`, u32 OFF1 uzunluğu, u32 sözlük CRC'si, sözlükle
  sıkıştırılmış LZ4 bloğu. Her payload yine tek başına açılır; yalnız run'ın
  sözlüğü gerekir. Açarken sözlük CRC'si payload'dakiyle karşılaştırılır:
  başka bir sözlükle (bozuk ya da değiştirilmiş) açılmaz, `Corrupt` olur.
- Seçim: veritabanında tek sözlük. Sözlük alan her çıktı, sözlüğü olan en
  büyük run'ın (tüm run'lar arasında) sözlüğünü kullanır; o sözlükle
  sıkıştırılmış payload'lar bayt bayt kopyalanır ve bir belge sözlükle bir
  kez sıkıştırılır (`diag::payload_recodes` bunu sayar). Sözlüğü olan girdi yoksa
  bütün girdilerin canlı slotlarına yayılmış 64 belgenin OFF1 başlığından
  sonraki ilk 1 KiB'ı alınır. Girdiler 4 MiB kaynaktan küçükse sözlük yok
  (FDBLOG04).
- Kopyalama: OFZ1, OFF1 ya da başka sözlüğün OFZ2'si yeni sözlükle yeniden
  kodlanır (daha küçükse; başka sözlüğün OFZ2'si her zaman). Yeni run'ın
  kayıt uzunluğu ve CRC'si yazılan baytlardan alınır.
- Commit'ler ve WAL değişmedi: OFZ1/FDBLOG04. 256 KiB üstü payload'lar her
  zaman OFF1 (parça parça okunur).
- Kodlayıcılar kendimizin (standart LZ4 blok biçimi, `lz4_flex` de açar):
  `payload/dict_lz4.rs` sözlüğün hash tablosunu (2^15 giriş, 6 baytlık
  anahtar) run başına bir kez kurar ve her belgede kopyalar;
  `payload/prefix_lz4.rs` sözlüğü tamponun önünde tutarak açar ve sıcak
  okuma yollarına belgeyi kopyasız ödünç verir (`payload::Inflater`).
  OFZ1 ikisinde de `lz4_flex`.
- `DiskIndex` sözlüğü run kaynağına bağlanırken okur ve CRC'sini denetler;
  native denetim, indeks yeniden kurulumu ve sayfalı okuma aynı sözlüğü
  kullanır.

### Depolama biçimi sürümü (16 Aralık)

`siftwake::FORMAT_VERSION` (C ABI: `sw_format_version`) bu sürümün yazdığı
en yeni depolama biçimi; ondan eski her biçimi okur. 1: 0.3.1'e kadar
(FDBLOG01/03/04 run kaynakları, manifest 3 ya da 4). 2: 0.3.2'den beri
(bakım FDBLOG05 run'ları yazar; 0.3.1 bunları okuyamaz). 3: 0.4.1'den beri
(FDBLOG06/07, manifest 5, `.swdb` dosyaları; 0.4.0 okuyamaz). Yalnız kaynak
dosyalar sayılır; `.idx` önbellekleri eskiyse yeniden kurulur.

`siftwake::storage_format(dir)` (C ABI: `sw_content_probe_format`) klasörü
açmadan ve kilitlemeden güncel manifesti ve her kaynağın ilk 8 baytını
okur; kaynakların gerektirdiği en yeni biçimi, veritabanı yoksa 0 döner.
Bakım arada yeni manifest yayımlayıp eski run'ları silerse yeniden okur.

Kural: yeni bir depolama biçimi manifest sürümünü (ya da run kaynağı
magic'ini) da artırır. Böylece 0.3.3 ve sonrası, kendinden yeni bir
klasörü açılışta `Error::FormatTooNew` (C ABI `SW_FORMAT_TOO_NEW`) ile
reddeder ve hiçbir dosyayı değiştirmez. Bilinen ailenin (FDBLOGnn,
FDBMANnn) daha büyük numarası ve 4'ten büyük manifest sürümü "daha yeni"
sayılır; başka her bilinmeyen magic bozuk kaynaktır. 0.3.2 ve öncesi bunu
ayırt edemez: 0.3.1 DLL'i 0.3.2 klasörüne `SW_REBUILD_REQUIRED` döner.

### Kelime sözlüğü: SWWRD005 blok düzeni (14 Aralık)

`words.idx` türetilmiş önbellektir; SWWRD004 ve diğer sürümler yok sayılır,
bakımda yeniden kurulur. Kelime numaraları ve `grams.idx` (SWGRM001) değişmedi.

- **Bölümler:** başlık (128 B), belge listeleri (kelime sırasıyla; uzunluk +
  artan slot farkları), kelime blokları, blok tablosu, sonra gram listeleri,
  gram dizini, çitler ve 64 KiB blok CRC tablosu. Başlıkta 72 = kelime
  bloklarının, 80 = blok tablosunun başı.
- **Kelime blokları:** 16 kelime; her kelime blok içindeki öncekiyle ortak
  önek uzunluğu, kalan bayt sayısı, kalan baytlar ve belge listesinin bayt
  uzunluğu. Bloğun ilk kelimesi tamdır, blok tek başına çözülür.
- **Blok tablosu:** blok başına iki u32 (metin ofseti, ilk belge listesinin
  ofseti) ve kapanış girdisi. Kelime başına 4 baytlık ofset tablosu kalktı.
- **Okuma:** ikili arama blok ilk kelimeleri üzerinde, son adım bellekte
  çözülen pencerede. Kelime metni taramaları (gram kurma, gram'sız alt dizi
  araması) belge listelerine dokunmaz; aday kelimelerde yalnız eşleşenlerin
  listeleri okunur. Çözücü sırayı (kelimeler artan), önek ve uzunlukları,
  liste uzunluklarının tabloyla toplamını denetler; bozuk veri `Corrupt`.
- **Yazma:** commit/merge yazıcısı listeleri dosyaya akıtır, kelime
  bloklarını `.build-…` geçici dosyasına yazıp arkasına ekler; bellekte
  yalnız blok tablosu (16 kelimede 8 B) kalır. Bakım kurucusu da kelime
  bloklarını geçici dosyada toplar.
- **Arama ayrıntıları:** son pencere tek okumayla gelir, ilk kelimeler
  üzerinde aranır, tek blok çözülür; kelime planı bulduğu listenin aralığını
  taşır. Gram'sız alt dize taraması kelimeleri tek tamponda kurar, ortak
  önekteki eşleşmeyi taşır ve yalnız yeni kısmı arar.
  [Ölçüm](WORD-BLOCKS-50K-20261214.md).

### Kelime sözlüğü: SWWRD007 sayı bölümü ve alaka sırası (0.4.0)

SWWRD005 düzenine sayı bölümü eklendi (006), belge listeleri paketlendi (007:
128 belgelik bloklar, sabit genişlik, varint veya bit kümesi); eski sözlükler yok sayılır, bakımda
yeniden kurulur. Bölümü yalnız `Sort::Relevance` okur (`src/segment/counts.rs`).

- **İçerik:** kelime başına, her belgede kaç kez geçtiği (sekiz basamak) ve
  başlıkta olup olmadığı; 128 belgeden uzun listelerde blok başına en yüksek
  puan; kelimenin en yüksek puanı (1 bayt); belge uzunluğu (2 bayt). Puan
  formülü dosyadaki sınırlara girer: formül değişirse sözlük sürümü de artar.
- **Puan:** BM25; başlık ayrı ve iki kat ağır. Belgede aranan kelimenin tamamı
  varsa yalnız o, yoksa onu içeren kelimeler 0,3 ağırlıkla sayılır. Puanlar tam
  sayıya çevrilir; toplama sırası sonucu değiştirmez. Eşit puanda anahtar sırası.
- **Arama (`src/engine/relevance.rs`):** en iyi puanı yüksek bloklardan başlar;
  kalan blokların sınırı sayfadaki son puanın altına inince durur. Önce bütün
  terimler tam kelimeyle aranır; iki terimde kelime parçaları kademe kademe,
  ikiden çok terimde veya sayfa dolmadıysa hepsi birden, en seyrek terimin
  belgeleri üzerinden daraltılarak aranır.
- **Sözlüğü olmayan belgeler** (hafif WAL katmanı, bozuk önbellek) metinden
  okunup puanlanır. Kelime ağırlıkları yalnız var olan sözlüklerden gelir:
  sözlük eksikken çok kelimeli aramada sıra, onarılana kadar biraz değişebilir.
  [Ölçüm](benchmarks/bm25-engine-20261223/engine/table.txt).

## Deneysel commit sync kontrolü

`experimental-wal-sync-control` altında `Database::set_wal_sync(false)` yalnız
commit append sonundaki sync_all'ı atlar. WAL byte/CRC/framing, atomik batch,
checkpoint/source/manifest kalıcılık yolu değişmez. Her yeni/reopened DB true
başlar; CLI opt-in sunmaz. Tekrar true yapmak pending WAL byte'larını sync eder,
hata motoru poisoned yapar. Sistem/elektrik kesintisinde sync-off onayları
kaybolabilir; process-kill testi OS cache'ini ayakta tuttuğundan bunu kanıtlamaz.
[Ayrı commit ve bakım dahil ölçüm](WAL-SYNC-VALIDATION.md).

## Posting oluşturucu kotası

`bounded-engine` (eski `experimental-builder-budget` alias'ı) posting spill tahmini tamponuna oluşturucu başına
1 MiB tercih/256 KiB minimum ve ortak 2 MiB havuz uygular. I/O lease önce değil,
posting lease sonrasında alınır. Geçici spill merge fan-in en fazla32 okuyucudur;
ara dosyalar aynı geçici codec ile yazılır ve Drop temizliği sahipliği izler.
Kota toplam heap/RSS sınırı değildir. Varsayılan dahil spill beklenen uzunluğu
açılış/EOF'ta kontrol edilir; CRC ve strict ID sırası 4 KiB blok I/O'da korunur.
[Ölçüm ve hata testleri](BUILDER-BUDGET-VALIDATION.md).

## Resident belge paylaşımı ve delta sorgu anahtarları

`experimental-shared-documents` belge anahtarını docs/indeks/shadow arasında
tek Arc<Key> ile paylaşır. Docs standart HashMap, shadow sıralı BTreeSet'tir;
indeks mevcut Arc'ı alır. Hash tablosunun iterasyon sırası slot sırası veya
public key sırası sayılmaz. Query sıralama ve flush shadow key sırasını kullanır.
Flush docs hash kapasitesini de bırakır. İlk B-tree + paylaşımlı anahtar deneyi
unique okuma hızını bozduğundan HashMap lookup yoluna geçildi.
Row title/version/serialized_len/links ile gövde ve alan kümesini taşır. En fazla
4096 byte gövde ve 16 skaler alan içeren küçük kümeler CRC bucket ve tam byte
eşitliğiyle paylaşılır. Gövde ve alan cache'lerinin her biri 128 KiB tahmini
admission bütçesi ve 256 entry sınırı kullanır. Alan canonical JSON byte'ları
hash çakışmasında değer eşitliğini ve sayı gösterimini korur. Büyük/karmaşık
veya cache sınırına takılan değerler kendi String/BTreeMap'lerini tutar.
Bu bütçeler allocator ek yükünü ve toplam proses belleğini kapsamaz.

Get/search API'si caller-owned StoredDocument döndürür; ortak gövde/alanlar
kopyalanır, WAL I/O veya JSON decode gerekmez. Caller'ın dönen belgeyi
değiştirmesi engine verisini etkilemez. Recovery normal checksum/schema
doğrulaması sonrasında aynı RAM yerleşimini kurar. Başarılı flush cache'i
bırakır. Kalıcı codec değişmez. WAL-delta aynı anda açıksa WAL yolu önceliklidir;
all-features testi resident paylaşım yolunu kapsamıyor, seçilmiş feature testi
ayrıca gereklidir. Resident text sayacı paylaşılan gövdeleri bir kez sayar;
alan ağaçları/B-tree/Arc kapasitesi ve toplam proses RAM'i değildir.

Delta sorgu adayları sonuç başına yeni Key ve üç String allocation üretmez;
indeksin Arc<Key>'lerini taşır. Ara matched-ID Vec kaldırıldı. Compact slot
sırası key sırası olamayacağı için Arc referansları key değerine göre sıralanır.
Disk/delta merge cursor yalnız ilerlediği anahtarın owned kopyasını üretir;
sayfa payload'ları mevcut hydration sözleşmesiyle döner. Sonuç sayısı, key
sırası, visibility ve offset davranışı korunur. Bu sorgu değişikliği default
ve deneysel indeks yollarında uygulanır; belge paylaşımı default kapalıdır.
[Anahtar paylaşımı doğrulaması](SHARED-KEYS-VALIDATION.md).

## Flush/merge posting yeniden kullanımı

Bu bileşen güncel `bounded-engine` varsayılanının parçasıdır. Aşağıdaki
tasarım ayrıntıları ve bağlantılı ölçümler ilk bileşen deneyinin kapsamını korur.

`experimental-merge-postings` bağımsızdır; write-buffer-budget/streaming-metadata
yollarını otomatik açmaz. Worker önce input kaynak prefix checksum ve immutable
length'i, SEG03/SEG04 bütün dosya checksum/footer'ını doğrular. Legacy kaynak WAL append'i
nedeniyle checkpoint prefix'inden uzun olabilir; yalnız published prefix bağlanır.
MergeKeys en yeni kayıtları seçer; her input için u32 old→new slot map kurulur.
Tombstone/eski sürüm u32::MAX ile dışarıda kalır, output tombstone slotları korunur.

Kaynak checkpoint mevcut codec ile tamamlanır. Bu kaynak akışı Builder'a
payload/record olarak eklenir; terms/grams üretimi yapılmaz. Input term dictionary
iterator'ları heap ile, her eş term'in posting'leri 8 KiB/input penceresiyle
birleştirilir. Source ID sırası, bounds, monotonic remap ve duplicate output ID
kontrol edilir. Boş kalan term atılır. SEG03/SEG04 directory/footer aynı biçimde yazılır.
Sonra normal open_source bütün authoritative kaynak doğrulamasını tekrar yapar;
worker manifest yayınlamaz. Bu ek kaynak doğrulama geçişi hız ölçümüne dahildir;
native TXN2 binary payload veya legacy JSON mevcut codec ile okunur.

Map 4 byte/input fiziksel kayıt, root/term dictionaries ve scratch ortak I/O
reservation kotası dışında kalır; toplam heap/RSS bütçesi değildir. Flush indexleri
mevcut delta dictionary'sinden oluşturulur: scope/collection/exact/numeric/gram/link
listeleri sorted checkpoint slot'larına remap edilir. Tombstone slot'ları korunur;
RAM slot sırası disk kayıt sırası sayılmaz. Bir term'in remapped ID listesi dışında
toplu posting kopyası yoktur. Source replay ve normal open_source doğrulaması
sürer; metin/terim çıkarımı yeniden yapılmaz. Güncel bounded-engine varsayılanında açıktır.
[Önceki merge doğrulaması](MERGE-POSTINGS-VALIDATION.md).

## Deneysel WAL konumlu delta

`experimental-wal-delta` delta değerinde StoredDocument yerine WAL byte konumu,
length/CRC/version tutar. Commit encoder aynı kalıcı JSON/framing byte'larını
üretir; metadata bakım/flush sonrasında yeni active log başlangıcına bağlanır.
Recovery normal frame/source doğrulamalarını korur ve borrowed raw JSON
aralıklarından konum bulur. Tam WAL frame ve Batch geçici olarak hâlâ decode
edilir. Get/search/flush tek belgeyi okuyup CRC/key/version kontrol eder.
Guard/accounting tam belge okumaz. Hatalı append/index uygulaması motoru
poisoned yapar. Kalıcı format değişmez; default kapalıdır.

Resident full document sayısı bu feature'da sıfırdır; folded text/index,
shadow/record keys ve builder allocation'ları RAM'dedir. Toplam heap/RSS bütçesi
değildir. RAM azalması unflushed delta okuma hızını korumadı; bu yol default'a
alınmaz. Karar/ayrı query kapısı: [WAL delta doğrulaması](WAL-DELTA-VALIDATION.md).

## Akışlı metadata

Güncel bounded-engine varsayılanında açıktır; eski component adı ve
tasarım/ölçüm tarihçesi aşağıda korunur.

`experimental-streaming-metadata` streaming-open/paged-metadata içerir.
SEG03 checksum/bounds kontrolünden sonra kayıt JSON'u tek entry scratch ile
çözülür; her kayıt sıralama/offset/len/version açısından doğrulanır. PackedRecord
Vec, bütün ID string pool'u ve group dizini üretilmez. Token/posting sözlüğü
hâlâ RAM'dedir; Root fence/deletion bitmap N ile büyümeyi sürdürür.

Mevcut MET04 header/footer/global CRC/binding/root count doğrulanır. Ardından
SEG03 kayıt akışıyla bir leaf ve en fazla 32 leaf fence üzerinden bütün cache
kayıtları karşılaştırılır: numeric metadata ve allocation üretmeyen key byte
karşılaştırması, leaf/root identity, count, contiguity ve sayfa CRC korunur.
Deletion bitmap kayıt akışıyla büyür; cache header'daki count kadar peşinen
allocation yapılmaz. Cache ancak bütün SEG03 directory parse/validation ve
bütün slot eşitliği bittikten sonra kullanılır. .fdb replay/checksum, bu kontrolün
ardından da normal open_source içinde koşar; sağlam cache bozuk kaynağı gizlemez.

Eksik/bozuk sidecar create-new temporary içinde 64-record leaf / 32-fence
directory ile yeniden üretilir. Header count finish'te patch edilir; root JSON
16 MiB bounded sink ile yazılır, prefix/footer CRC ve sync/rename tamamlanır.
Sonra SEG03 bağımsız olarak tekrar parse edilir ve üretilen her slot karşılaştırılır.
İlk üretim geçişi de token/posting dictionary parse eder; bunlar doğrulama sonrası
bırakılır ve ikinci geçişte tekrar kurulur. Bu ek parse maliyeti ölçüm kapsamındadır.
MET04 byte biçimi değişmez. Sidecar builder'ın SEG03 rename'ından önce ortaya
çıkabilir; türetilmiş cache'tir, kaynak/manifest publication yetkisi yoktur.

DiskIndex.open bu feature'da paged sonuç verir; enable_paging ikinci kez byte
saymaz veya aynı tabloyu yeniden üretmez. Eski resident reference'i gerektiren
codec/fault-injection testleri açık resident mode kullanır; yeni streaming mode
ayrı cache cut/corruption/byte eşitliği ve tam DB testleriyle doğrulanır.

Record leaf, JSON scratch, directory fence, root/deletion ve token alanları ortak
I/O reservation kotası dışında kalır. Sabit toplam RAM garantisi değildir.
Ölçüm: [metadata akışı doğrulaması](STREAMING-METADATA-VALIDATION.md).

## Delta posting yerleşimi

Compact ve bitmap bileşenleri güncel bounded-engine varsayılanında açıktır.

`experimental-compact-delta-postings` posting içindeki Arc<Key> yerine u32
slot numarası tutar. Bir key→slot B-tree ve Option<Slot> Vec'i anahtar ile
folded metni çözer. Silme bütün eski posting'lerden ID'yi çıkardıktan sonra
slot'u boşaltır; boş numaralar yeniden kullanılır, update sayısıyla slot listesi
büyümez. Query sonuçları slot sırasıyla değil anahtar sırasıyla yeniden sıralanır.
Bu ek delta sort maliyeti ve slot Vec kapasitesi ölçüm kapsamındadır.

Kapasite commit WAL append'den önce konservatif batch üst sınırıyla kontrol
edilir; açılışta index kurulum hataları Result ile döner. Kalıcı WAL sonrası
beklenmeyen index hatası motoru poisoned yapar. u32 ID'ler yalnız RAM'e aittir;
source/cache formatı veya eski fixture değişmez. Kaynak bozulması denetimi sürer.

`experimental-delta-bitmaps` compact feature'ını içerir; liste dört ID'ye kadar
inline array, sonra sorted Vec, yeterli yoğunlukta u64 bitmap taşır. En az 64
ID ve gerekli bitmap byte sayısı <= ID sayısı*2 olduğunda bitmap'e geçer.
Uzak bir ID, bitmap'i aşırı büyütmek yerine sparse temsile döndürür. Bitmap
32 ID altına indiğinde sparse olur; sparse <=4 ID olduğunda inline olur.
Duplicate insert ve olmayan remove cardinality değiştirmez. Sparse insert/remove
lineer kaydırma yapabilir; density conversion, bitmap iteration ve retained Vec
capacity genel RSS kotası değildir. Bir slot dört milyardan fazla delta key'i
kapsamaz; sınır preflight ile hata verir, wrap edilmez.

Ölçüm: [delta posting doğrulaması](DELTA-POSTINGS-VALIDATION.md).

## Deneysel ortak delta metni

`experimental-shared-delta-text` bağımsız RAM yerleşimi deneyidir. Delta
indeksinin doğrulama metni birleşik title+newline+body String yerine ayrı title
ve Arc<str> body taşır. 256 KiB tahmini body-cache'e alınan aynı kaynak metni
aynı katlanmış gövdeyi paylaşır. Cache'e sığmayan gövde bağımsız Arc taşır;
çeşitli veya büyük içeriklerde tekrar paylaşımı garanti edilmez. Cache admission
sınırı tahminidir; belge referansları ve allocator kapasitesi toplam kotası değildir.

Sorgular Unicode whitespace ile terimlere ayrılır; hiçbir terim başlık/gövde
arasındaki newline'ı geçemez. Contains bu nedenle title veya body'de ayrı
çalışır. Trigram posting ve sıralama/gölgeleme düzeni değişmez. Builder da
aynı BodyCache tipini kullanır, paylaşım mantığı kalıcı payload'ı değiştirmez.
`resident_text_bytes` feature açıkken ortak folded body allocation'larını bir
kez sayar, cache'te kalan folded gövdeleri de kapsar; kaynak belge title/text
baytları ayrıca sayılır. Raw cache anahtarları, posting/B-tree/Arc yönetimi,
allocator kapasitesi ve proses belleği bu sayaç değildir.

Ölçüm: [ortak delta metni doğrulaması](SHARED-DELTA-TEXT-VALIDATION.md).

## Checkpoint yazma bütçesi

Bu bileşen güncel bounded-engine varsayılanına dahildir.

`experimental-write-buffer-budget` write-pipeline içerir. Yalnız unpublished
run checkpoint'inde değişiklikler doğrudan checksummed BufWriter üzerinden
JSON frame'e akar; büyük Vec<Change>/encoded frame tamponları oluşturulmaz.
Payload/footer sonra header length/CRC yazılıp sync edilir; kaynak formatı
aynıdır. WAL atomik encode yolunu korur. 8 MiB frame hedefi ve 64 MiB cap
korunur; büyük/composite alanlarda preflight boy sayımı kaydı ayrı frame'e alır.

Kaynak output buffer'ları (8..64 KiB) ve builder payload+spool buffer'ları
(16 KiB) ortak proses çapında 256 KiB byte reservation paylaşır. Lease'ler
allocation öncesi alınır, buffer'lardan sonra bırakılır; source/builder lease'leri
birlikte tutulmaz. Delta, caller/WAL, posting/spill/body/token, packed metadata,
page/output ve tekil belge bu kota dışındadır. Tam heap/RSS bütçesi değildir.
Detaylar: [yazma bütçesi doğrulaması](WRITE-BUFFER-BUDGET-VALIDATION.md).

## Disk metadata yolu

Bu bileşenler güncel bounded-engine varsayılanına dahildir; maintenance-slots
da birleşim içinde açıktır. Bağımsız feature adları karşılaştırma amacıyla korunur.

`experimental-write-pipeline` streaming-open/paged-metadata yolunu içerir.
Merge-policy, record-spool, maintenance-slots ve merge-slot artık bağımsız
`experimental-write-*` feature'larıdır. Güncel umbrella merge-policy, record-spool
ve merge-slot içerir; bakım kilitleri yalnız maintenance-slots ile açılır. Aynı koddan
tek bileşen çıkararak ölçüm: [bileşen doğrulaması](WRITE-COMPONENTS-VALIDATION.md).
Otomatik bakım yalnız dört benzer boyutta contiguous run seçer (max/min <= 2).
Açık start_compaction/compact kalan 2..4 contiguous run'ı da seçebilir; eski
100 bin key, 64 MiB source ve max/min <= 4 sınırları korunur. Adaylar arasında
keys/(run_count-1) maliyeti en düşük grup seçilir; büyük eski run'ı her küçük
flush'ta tekrar yazmak azaltılır. Sıra/görünürlük ve manifest yayın protokolü
değişmez. Otomatik bakımın beklemesi daha fazla run ve sorgu işi yaratabilir.

Bu feature'da Builder kayıt metadata'sı Vec<Record> yerine uzunluk + CRC
kontrollü geçici spool'a yazılır; RAM'de count ve son Key kalır. Finish spool'u
tek entry scratch (en fazla 256 KiB) ile okuyup aynı SEG03 JSON records dizisini
üretir. Spool yalnız geçici cache üretimidir, authoritative veri değildir;
normal dönüşte/drop'ta temizlenir, process-kill kalıntıları otomatik GC edilmez.
SEG03 footer/global CRC ve bağımsız DiskIndex.open kontrolü yine uygulanır.

`experimental-write-maintenance-slots` ayrıca açıksa write_run, kaynak
yazımı/checksum bitimine kadar proses çapında tek kaynak
çalışma slotunu tutar. Bu slot bırakıldıktan sonra doğrulama, cache builder
ve metadata paging için ayrı tek builder slotu alınır. Bir kaynak yazıcısı
ve bir builder örtüşebilir; iki kaynak yazıcısı veya iki builder örtüşemez.
Foreground flush ve background merge aynı iki sınırı paylaşır. İki kilit
birlikte tutulmaz; bunlar genel bir byte/RSS bütçesi değildir.
RAM delta, caller batch, output, token sözlüğü, cache rebuild yapan başka open
ve source frame/packed table allocation'ları ayrıca kalır. Merge, seçilmiş
run/slot'un payload'ını direct-slot ile okur; CRC/key/version doğrulanır ve
anahtarı yeniden arama işi kaldırılır. Kalıcı FDBLOG01/03, MAN03 ve SEG03
formatı değişmez. Ölçüm: [yazma hattı doğrulaması](WRITE-PIPELINE-VALIDATION.md).

`diagnostic-timing` isteğe bağlı geliştirme sayacıdır. Commit validation/guard,
frame encode, foreground maintenance, delta-size JSON, WAL write/sync, delta
index uygulaması; builder, segment open, positional read ve sorgu candidate/page
aşamalarının wall sürelerini toplar. İç içe span'lar ve worker'lar örtüşür;
toplamları CPU veya proses elapsed süresi değildir. Aktif span ancak bittiğinde
sayaca girer; worker tamamlanmadan alınan snapshot pencere sınırını aşabilir.
Sayaç/timer/Mutex normal build'de derlenmez. Profiling ayrı binary ile yapılır;
karşılaştırma binary'sinde feature kapalıdır. Ayrı atomik allocation sayacı
örnekleri RAM attribution için korunur; timing sayaçları allocation/RSS ölçmez.

`experimental-paged-metadata` gruplu/direct-slot feature'larını içerir. Yalnız
bu build'de kaynak doğrulaması tamamlandıktan sonra her run'ın PackedRecord,
ID String ve grup tablosu bırakılır. Default build mevcut resident yolu korur.
Kaynak/manifest biçimleri değişmez; SEG03 payload/posting cache'i de korunur.
Yeni `run-*.records04.idx` / `generation-*.records04.idx` yalnız türetilmiş
metadata cache'idir. SEG03 silindiğinde/yenilendiğinde kaynak replay ve cache
yeniden yapımı geçerlidir; hiçbir cache bozuk `.swdb` kaynağını kabul ettirmez.

Sidecar başlığı FDBMET04, SEG03 uzunluğu/footer CRC'si, sequence ve slot count
taşır. 64 slot'luk yaprakların anahtar bileşenleri ilk anahtara göre byte-prefix
sıkıştırılır; bağımsız u32 entry offset tablosuyla slot'a doğrudan erişilir.
Prefix UTF-8 karakter sınırında olmak zorunda değildir; birleşmiş anahtar UTF-8
olarak doğrulanır. Anahtar sırası scope/collection/id UTF-8 leksikografik sırasıdır;
uzunluk prefix'leri sıralama anahtarı olarak kullanılmaz.

32 yaprağa bir disk dizin sayfası, yani 2048 slota bir RAM root fence vardır.
Dizinler aynı binary kayıt kodlamasını kullanır; descriptor offset/length/slot
alanları yaprak sayfasını tanımlar. Root dizini JSON'dur ve 16 MiB ile sınırlıdır.
Her sayfanın CRC32'si, FDBMEND4 footer'da bütün cache ve footer CRC32'si vardır.
Açılışta slot/dizin sayıları, kesintisiz yerleşim, tüm kayıt/key/version alanları
bağımsız doğrulanmış SEG03 diziniyle karşılaştırılır. Bozuk/kayıp/eski sidecar
aynı SEG03'ten create-new temporary + sync + rename ile yeniden kurulur. Rename
öncesi eski türetilmiş sidecar kaldırılabilir; kesilme kaynağı kaybettirmez.
Normal cache yapımının process-kill kalıntıları otomatik GC edilmez.

Foreground ve merge worker aynı proses çapındaki 256 KiB raw-page cache'ini
kullanır. Mutex altında sayfa decode edilip owned sonuç döner; pinned sayfa
referansları bütçenin dışında tutulmaz. Yeni okuma buffer'ı ayrılmadan eviction
yapılır. Dizin/anahtar decode sonuçları, yönetim girişleri, çıktı belgeleri,
root fence ve transient build/replay bu raw-page bütçesine dahil değildir.
Tombstone bitmap'i yaklaşık slot başına bir bit RAM kullanır; posting döngüsü
her aday için metadata sayfası okumaz. Root ve bitmap hâlâ kayıt sayısıyla büyür.

Key/find/version/get/merge iterasyonu I/O hatalarını Result üzerinden taşır.
Key binary karşılaştırması geçici String üretmeden sıkıştırılmış byte parçalarını
karşılaştırır. Run'lar arasındaki görünürlük için Database başına en fazla
64 KiB slot payload / 256 girişlik ek cache kullanılır; yönetim Vec'i ayrıca
yer kaplar. Açılışta veya ilk sorguda hesaplanır, run listesi değiştiğinde temizlenir.
RAM delta gölgelemesi her sorguda ayrıca uygulanır. Cache'e sığmayan görünürlük
normal fallible key taramasına döner.

Metin doğrulaması için sorguya ait bir cursor son metadata yaprağını yeniden
kullanır. Ek owned yaprak buffer'ı en fazla 256 KiB, payload penceresi en fazla
64 KiB'dir; bu iki buffer ortak raw-page cache kotasına dahil değildir. Yaprak
değişirken eski metadata buffer'ı yeni buffer ayrılmadan bırakılır. Yakın payload
aralıkları aynı yaprakta 4096 bayt gap ve 64 KiB pencere sınırıyla okunur. Seçilen
her payload kendi CRC ve sıkıştırılmış anahtar/sürüm identity kontrolünden geçer;
seçilmeyen aradaki payload parse edilmez. 64 KiB'den büyük tekil belge ayrı okunur.
Bu buffer sınırları çıktı belgesi veya büyük tekil allocation sınırı değildir.

Bu feature'da `search` gruplu slot yolunu seçer. Derin offset'lerde görünür/sıralı
ID listeleri, rakip run'ın sıradaki anahtarına kadar ikili aramayla atlanır.
Atlama payload/total/sequence sırasını değiştirmez. Büyük offset'lerin tam u32
listeleri hâlâ RAM'de tutulur. Açılış count'u aynı görünürlük maskeleriyle hesaplanır;
source/cache doğrulaması atlanmaz. `disk_index_bytes` sidecar'ı da içerir.

Bu aşama açılış/build JSON dizinlerini, token sözlüğünü veya WAL delta'sını
akışa dönüştürmez; sabit toplam bellek garantisi ve SQLite'tan düşük RAM iddiası
yoktur. Ölçümler ve varsayılan yapılmama gerekçesi
[doğrulama belgesinde](PAGED-METADATA-VALIDATION.md).

Motor bağımsızdır; SDB/Fundops yalnız veri modeli referansıdır. Hazır DB veya
arama motoru kullanılmaz. Serde/serde_json veri serileştirmesine hizmet eder.
Bir klasörde OS dosya kilidini tutan tek Database sahibi vardır.

## Yazma ve kurtarma

Anahtar (scope, collection, id) üçlüsüdür. Batch'teki bütün kayıtlar ve
guard'lar önceki sürümlerle doğrulanır; aynı anahtar iki kez değiştirilemez.
Geçerli işlem bir sequence alır, günlükte tek frame olarak yazılır ve
sync_all sonrası RAM delta/index güncellenir. Başarılı yanıt kalıcı yazma
sonrasındadır. Yayından önceki I/O hatası commit'i reddeder: dosyaları silinir,
motor açık kalır. Yalnız yayının taşıma adımı (hafif WAL'de günlüğün
sync'i ya da yarım eklemenin geri alınması) hata verirse motor poisoned olur; yeniden açıp sürümü sorgulayın
([rapor](DISK-FAULTS-20261219.md)).

Tam denetim (`engine/integrity.rs`) host isteyince başlar, bakım adımlarıyla
ilerler. Her kaynak yayındaki CRC'siyle karşılaştırılır; tutmazsa belgeleri tek
tek denetlenir ve bozuklar adıyla raporlanır. Bozuk indeksin mührü silinir,
sonraki açılış onu kaynaktan kurar ([rapor](INTEGRITY-CHECK-20261221.md)).

Yedek (`engine/backup.rs`) bir anlık görüntünün kaynaklarını, günlüğünü ve ana
indekslerini kopyalar; yayın en son yazılır. Kurtarma (`engine/recover.rs`) bozuk
klasörü yalnız okur; koşuların kimliği, sırası ve belge sürümleri korunur, bozuk
belgenin yerine silme kaydı konur. Hasara rastlayan birleştirme yayın yapmaz,
girdisini tutamak açık kaldıkça kenara ayırır
([rapor](BACKUP-RECOVERY-20261221.md)).

Arama, gövdesinin CRC'si tutmayan belgeyi dışarıda bırakır (`segment/skipped.rs`):
slot işaretlenir, arama yinelenir, sonuç `Page.damaged_skipped` ile kaç belgenin
atlandığını söyler. Yalnız okunan gövdeler denetlenir. G/Ç hatası ve bozuk
indeks verisi atlanmaz, hata olarak döner.

Commit'in yazdığı kaynak, dosya boşken açılmış tutamaktan okunur. Windows'ta
yazmayı engelleyen ikinci tutamak commit bitince arka iş parçacığında alınır
(`SourceLease::written`, `durable::after`); o ana kadar boyut ve değişme zamanı
her kullanımda denetlenir, CRC yeniden kullanılmaz ve dosya belleğe eşlenmez.

0.3 kaynak başlığı FDBLOG03; eski FDBLOG01 de okunur. Frame biçimi:
TXN1, little-endian u32 payload uzunluğu, u64 sequence, payload CRC32,
header CRC32, UTF-8 JSON batch, FDBDONE1. Payload en fazla 64 MiB.
CRC bozulma tespitidir, kriptografik doğrulama değildir.

Belge dosyalarının (run ve WAL) uzantısı 0.4.1'den beri `.swdb`, öncesinde
`.fdb`. Manifest 5 hangi kaynağın eski adla durduğunu yazar (`"fdb":true`);
manifest 3 ve 4'te hepsi eskidir. Eski dosya yerinde okunur, adı değiştirilmez;
birleştirme ve boşaltma yerine `.swdb` yazar.

Aktif WAL generation-<16hex>.swdb önce boş checkpoint taşır, ardından normal
işlemler gelir. Son eksik frame son tam sınırda kesilir; en az bir sektörü sıfır
kalmış son frame de kesilir (kesintide boyut içerikten önce yazılabilir). Başka
frame bozulması açılışı reddeder. Haricen sonradan kısaltılmış kabul edilmiş bir işlem ile
cevap verilmemiş yarım yazma ayırt edilemez. Kaynakların dışarıdan değiştirilmesi
desteklenmez. Yanıt kaybında işlem kalıcı olabilir; kör retry yerine guard kullanın.

## Çoklu kaynak ve yayımlama

flush delta anahtarlarını sıralı, değişmez run-<16hex>.swdb kaynağına yazar.
Put özgün kayıt sürümünü, delete kalıcı silme işaretini taşır. Yaklaşık 8 MiB
checkpoint batch'leri aynı sequence ile çerçevelenir. Eski kaynaklar değişmez.
Kaynak sync edilir, türetilmiş cache hazırlanır, yeni boş aktif WAL sync edilir.
Son olarak .ready manifest yayımlanır; ardından RAM delta boşaltılır.

Manifest biçimi FDBMAN03, u64 yayımlama nesli, u32 JSON uzunluğu, JSON, u32 CRC32.
CRC başlık ve payload'ın tamamını kapsar; nesil dosya adıyla eşleşmelidir.
JSON version:3, eski→yeni sıralı kaynak listesi ve aktif WAL tanımı taşır.
Kaynakta kind/id/end/checksum/sequence/keys; aktifte id/end/sequence vardır.
En fazla 16 MiB manifest kabul edilir. .pending create-new + sync ardından
yeni .ready adına rename edilir. Unix parent directory de sync edilir.
Windows elektrik kesintisinde dizin metadata kalıcılığı ayrıca doğrulanmadı.

En büyük yayımlanmış nesil seçilir. En yeni marker veya referans verilen kaynak
bozuksa eski nesle düşülmez; aksi son kabul edilen yazmalar kaybolabilir.
Yayımlanmamış dosyalar okunmaz, ID tahsisinde hesaba katılır. Marker'lar kayıpsa
mevcut kaynaklardan boş DB kurulmaz. Eski dosyalar otomatik silinmez; tarihsel
arşivler güncel backup değildir. Backup için motoru kapatıp klasörü bütünüyle kopyalayın.

Her referans kaynak uzunluk/CRC ve frame replay ile doğrulanır. Immutable run
tam dosyadır; eski kaynak yalnız checkpoint prefix'i olabilir. Prefix doğrulaması
kaynakta kesme yapmaz. Kaynak bozulması sağlam .idx ile gizlenmez.

## Arka plan birleştirme

Bir worker sıralı, art arda gelen benzer büyüklükte 2–4 segmenti işler.
Toplam giriş 100.000 anahtar ve 64 MiB kaynakla sınırlıdır; en büyük/küçük
anahtar sayısı oranı en fazla 4'tür. Birleştirme tüm DB'yi yeniden yazmaz.
Sıralı heap ile her anahtarda en yeni kaynak seçilir; tombstone korunur.
Worker yalnız yeni kaynak/cache üretir, manifest yayımlamaz. Bu sırada sahip
normal yazmaları aktif WAL/delta'da kabul eder ve yeni segment ekleyebilir.
Sahip iş bitince seçili pencerenin aynı kaldığını doğrular ve onu tek run ile
değiştiren manifest yayımlar; sonradan eklenen segment ve WAL korunur.

compact: flush + en fazla bir iş başlatma; sonucu beklemez.
start_compaction: uygun bir grup varsa iş başlatır; iş zaten varsa false.
poll_compaction: biten işi beklemeden yayımlar.
wait_for_compaction: mevcut işi bekler ve yayımlar.
Commit/flush da biten işi poll eder. Boşta duran motor sonuç yayımlamaz.
Drop worker'ı join eder, sonucu yayımlamaz; kullanılmayan dosya kalabilir.
Flush ve manifest yayımlama maliyeti yazma sahibindedir. Büyük segmentler
iş bütçesini aştığında tekrar birleştirilmez; eski sürümler/tombstone disk maliyeti kalır.

## Türetilmiş disk indeksi

FDBSEG03 başlığı sequence, kaynak bitişi ve kaynak CRC'sini taşır. Sıralı
JSON kayıt payload'ları, sıralı u32 ID posting'leri ve JSON dizin tablosu vardır.
Kayıt dizini key/offset/length/version/checksum/deleted alanlarını taşır.
Tombstone payload taşımaz. Posting dizini term/offset/count tutar. FDBEND03
footer dizin sınırlarını, tüm cache CRC'sini ve footer CRC'sini doğrular.
Dizin segment başına 256 MiB sınırındadır; yerleşim sınırları ayrıca doğrulanır.

Posting derlemesi yaklaşık 4 MiB tahmini bütçede grupları geçici dosyalara döker.
Her grubun header/term/IDs checksum'u vardır. Sıralı heap ve akışla birleştirme
posting'lerin tamamını RAM'de tutmayı önler. Bütçe toplam bellek limiti değildir:
kayıt/token dizinleri, tek kaydın trigram kümesi, payload, buffer ve allocator
kapasitesi ayrıca yer kaplar. Geçici dosyalar normal çıkışta temizlenir;
zorla sonlandırma kalıntıları otomatik GC ile temizlenmez.

Anahtar/konum tablosu ve token sözlüğü RAM'dedir. İçerik ve posting'ler
positional I/O ile okunur. Kayıt okuması ayrıca CRC kontrol eder.

**2 Aralık 2026 kullanıcı kararı — mmap:** sıcak okuyucular Windows'ta salt
okunur dosya görünümünden okur (`segment/mapped.rs`):

- kapsamı: sabitlenmiş kira altındaki kaynak gövdeleri, kelime sözlüğü, gram
  dosyası ve MET04 sayfaları;
- dosya başına 64 positional okumadan sonra eşlenir (açılıştan sonraki ilk
  sorguda sayfa hataları sistem çağrısından pahalı); boş dosyada, görünüm
  dışındaki aralıkta ve Windows dışında positional okumaya düşer;
- Windows, görünümü eşlenmiş dosyanın kısaltılmasını reddeder
  (`ERROR_USER_MAPPED_FILE`); yeniden adlandırma ve silme serbest kalır;
- baytlar ham kopyayla alınır, Rust dilimi olarak ödünç alınmaz; CRC
  kontrolleri aynıdır.

Gerekçe: Windows'ta konumlu okuma, cache'teki veri için bile ~4–5 µs'lik bir
sistem çağrısıdır; kelime aramasının ~%33'ü buydu
([SEARCH-REGRESSION-50K-20261202.md](SEARCH-REGRESSION-50K-20261202.md)). Linux'ta
eşlenmiş dosyanın kesilmesi süreci düşürdüğü için orada positional I/O kalmıştı.

**25 Aralık 2026 kullanıcı kararı — Linux'ta türetilmiş dosyalar da eşlenir:**
`words.idx`, `grams.idx` ve `records04.idx` 64-bit Unix'te de `mmap` ile okunur
(aynı 64 okuma eşiği, aynı ham kopya). Kaynak gövdeleri (`.swdb`) Linux'ta
positional okunur (`LazyView::of_source`). Kalan risk: başka bir program eşlenmiş
`.idx` dosyasını yerinde kısaltırsa ya da disk o sayfayı okuyamazsa süreç SIGBUS
ile kapanır. Motor bu dosyaları kısaltmaz, yeniden adlandırmayla değiştirir.
Kaynağın değişmediğini ve sonraki açılışın doğru yanıt verdiğini
`tests/word_dictionary.rs` (`a_cache_shortened_under_a_reader_costs_the_process_not_the_data`)
denetler. Eşlenen sayfalar RSS'te görünür ama özel bellek değildir; sistem
gerektiğinde geri alır.
Kayıp/bozuk/eski .idx sağlam kaynak replay'iyle yeniden üretilir; cache kaynak değildir.

0.3.1'de disk dizini açıldıktan sonra RAM'de paketlenir: scope/collection
çiftleri segmentte ortak tutulur, ID'ler tek UTF-8 havuzundadır. Sabit kayıt
metadata'sı ayrı kompakt vektördedir. Kayıt başına üç ayrı String tutulmaz.
Diskteki SEG03 dizin biçimi değişmez; eski cache'ler yeniden yazılmadan okunur.
Dizinin JSON açılışı ve builder geçici dizini hâlâ ek tepe bellek maliyeti taşır.

## Sorgular ve bellek

RAM delta: BTreeMap kayıtlar, scope/collection posting'leri, scalar eşitlik,
i64 range, Türkçe katlanmış Unicode trigramları ve ters bağlantı indeksi.
0.3.1 posting'leri tam anahtar kopyaları yerine aynı Arc<Key> referansını
paylaşır; güncelleme/silmede eski posting referansları kaldırılır.
Diskte aynı token türleri u32 listelerdir. AND filtreleri küçük adaydan yürür.
Metin adayları payload okunup alt-dize karşılaştırmasıyla doğrulanır; kısa
terimler de aday metninde kontrol edilir. Nested JSON saklanır fakat nested sorgu yoktur.

Delta ve yeni segment anahtarları eski sonuçları gölgeler. Her run'ın eşleşme
u32 listesi geçici olarak tutulur; ID başına 4 bayt artı kapasite maliyeti vardır.
0.3.1'de gizlenen ID'ler sorgu başında bit maskesine işaretlenir; her aday
için bütün yeni segmentlere tekrar anahtar araması yapılmaz. Kesişmeyen
segment anahtar aralıkları atlanır. Maske run başına yaklaşık N/8 bayttır.
Güncelleme yoğun, kesişen run'larda maske hazırlamak hâlâ anahtar taraması gerektirir.
Sonuçlar heap ile key sırasında birleşir, yalnız sayfadaki payload'lar get edilir.
Offset büyükse önceki eşleşmeler de dolaşılır; snapshot pagination/ilgi puanı yoktur.

Varsayılan delta eşiği 10.000 değişmiş anahtar veya 16 MiB serileştirilmiş kayıt.
Sonraki geçerli commit öncesi flush edilir; guard reddi bakım başlatmaz.
Tek batch eşiği aşabilir. resident_text_bytes yalnız delta'nın özgün+katlanmış
metin baytlarıdır; RAM/RSS değildir. source_bytes/disk_index_bytes yalnız
manifestin referans verdiği kaynak/cache'i içerir; toplam klasör boyutu değildir.

Sorgu terimleri Unicode whitespace ile ayrılır. 0.3.1 yeni indekslerde whitespace
içeren trigram üretmez; hiçbir sorgu terimi bunları istemez. Eski cache'lerde
bulunan ek trigramlar zararsızdır. Metin doğrulaması başlık ve içerikte ayrı
çalışır; terimler whitespace içermediğinden başlık+newline+içerik davranışını korur.
Sorgu içinde aynı içerik için folded metin tekrar kullanılır. Özgün+folded
metin bütçesi yaklaşık 256 KiB'dır; BTreeMap/allocator ek maliyeti vardır.
Çeşitli veya uzun içerikler bütçeyi aştığında normal doğrulama yapılır.
Delta indeksinde ve segment builder'da da içerik için folded metin/trigram
kümeleri tekrar kullanılır. Her önbelleğin yaklaşık 256 KiB tahmini bütçesi
vardır; metinler ve trigram metadata'sı hesaba katılır. Bütçeyi aşan içerik
önbelleğe alınmadan işlenir. Başlık trigramları içerik kümesiyle sıralı union
ile birleşir; aynı kaydın aynı token'a iki kez eklenmesi önlenir. Link'ler ayrıca
tekilleştirilir. Bunlar toplam proses bellek limiti değildir.
CRC32 IEEE hesabı slicing-by-8 kullanır; checksum ve kalıcı format değişmez.

## Uyumluluk ve kapsam

### Bellek geliştirmesi: aşama 1

Kalıcı/cache biçimleri değişmeden sınırlı sayfa yolu eklendi. `offset+limit <= 4096`
için her run tüm eşleşmelerin ID vektörünü oluşturmaz; en fazla `offset+limit` ID'lik max heap
en küçük slot'ları tutar ve sayfa ID'leri sıralanır. Driver grupları collection
veya tek scalar değer posting'lerinden oluşur; kaynak indeksinin yapısı gereği
bir grubun posting'leri birbirinden ayrık kayıt kümeleridir. Posting başına
sıralı blok taraması korunur; ilk aday heap'in maksimumunu aştıktan sonra o
posting'in sonraki ID'leri sayfa seçiminde işlenmez, fakat sayım/filtreleme sürer.

Metinsiz bir sorguda her filtre grubunda tüm canlı kayıtları kapsayan bir posting
varsa count için görünür canlı kayıt sayısı kullanılır. Maske popcount'unda
tombstone slot'ları sayılmaz. Metin doğrulaması bu kestirmeyi kullanmaz. Maskeler
delta ve daha yeni run anahtarlarını aynı şekilde gölgeler. İlk sayfa için
source/cache açılış doğrulaması ve dönen payload CRC kontrolü korunur.

`offset+limit > 4096` yolunda tüm ID listesi ve sort/dedup hâlâ vardır; geçici ID belleği
kayıt sayısıyla büyür. Maskeler, token sözlüğü, kaynak replay'i ve builder da
genel bir RAM bütçesine bağlanmadı. Dolayısıyla bu prototip sayfalı indeks
veya SQLite düzeyinde proses belleği hedefinin tamamlanması değildir.

ID havuzu, dizin doğrulaması sırasında hesaplanan toplam UTF-8 ID uzunluğuyla
tek seferde ayrılır. String'in geometrik büyümesinden kalan capacity fazlası ve
havuz büyütme kopyaları kaldırılır. Kayıt sayısıyla büyüyen tablonun kendisi
henüz diske taşınmamıştır.

`Database::index_memory_layout()` seçilmiş Vec/String capacity miktarlarını
döndürür. BTreeMap düğümleri, allocator metadata, transient işler ve RSS dahil
değildir. Allocation profilleri yalnız opt-in örnek binary'lerdedir; normal
motorun allocator'ına sayaç veya atomic işlem eklenmez.

Native SQLite ayrı `tools/native_sqlite` Cargo paketindedir; FDB manifesti ve
root lockfile'ında SQLite bağımlılığı bulunmaz. Ölçümler ve sınırlar için
[aşama 1 doğrulaması](MEMORY-STAGE1-VALIDATION.md).

`experimental-direct-slot` Cargo feature'ı ile açılan `search_direct_slots`,
görünürlük maskesiyle seçilmiş run/slot'u doğrudan kullanır. RAM delta sonucu
`docs` içinden alınır. Disk okumasında slot bounds, tombstone, payload CRC ve
metadata ile key/version identity kontrolleri geçerlidir. Varsayılan `search`
ve `get(key)` anahtar üzerinden okuma yolunu korur. Hız kabulü tamamlanmadan
deneysel yol varsayılan yapılmaz. Bu adım kayıt tablosunu diske taşımaz;
sayfalı metadata için gerekli doğrudan slot yolunu sağlar.

`experimental-grouped-read` feature'ı direct-slot feature'ını içerir ve
`search_grouped_slots` metodunu açar. `offset+limit <= 4096` için önce küresel
sayfanın görünür run/slot seçimleri toplanır. Seçimler run'a göre ayrılır; yakın
payload aralıkları en fazla 64 KiB bir pencerede okunur. Aradaki en büyük boşluk
4096 bayttır. Her seçilmiş belge kendi CRC ve key/version kontrolünden geçer;
aradaki seçilmemiş belgeler parse edilmez. Tek scratch Vec bütün run'larda
yeniden kullanılır. Büyük belgeler tekil direct-slot okumasına döner. Sonuçlar
kaydedilmiş sayfa pozisyonlarıyla eski küresel sıraya alınır. Derin offset veya
toplama taşması direct-slot yolunu kullanır; ilk koşulsuz prototip bu yolda
ölçülen gerileme nedeniyle sınırlanmıştır. Default sorgu yolu değişmez.

64 KiB sınırı batch okuma penceresidir; çıktı belgeleri, seçim listeleri,
maskeler veya bütün proses belleğinin sınırı değildir. Bu mekanizma payload
okumalarını birleştirir; RAM'deki kayıt/ID tablosunu veya SEG03 biçimini değiştirmez.

0.1/0.2'nin FDBLOG01 + 28 bayt FDBREADY marker'ı okunur. Eski checkpoint
bir legacy run olur; WAL kuyruğu delta'da replay edilir. İlk yeni flush 0.3
manifest yayımlar. Eski kaynak baytları korunur; fixture değiştirilmez.
SEG02 cache yeniden kurulur. Eski motorlar MAN03/LOG03 okuyamaz; yükseltme
sonrasında eski marker'a dönmek güncel veriyi kaybettirebilir.

Scope sorgu sınırıdır; kullanıcı yetkilendirmesi host sorumluluğundadır.

`experimental-streaming-open`, paged-metadata feature'ını içerir. SEG03 dizini
64 KiB giriş penceresiyle kayıt başına çözülüp paketlenir; bütün JSON blob'u ve
bütün owned Record nesneleri aynı anda tutulmaz. Kayıt scratch'i 256 KiB ile
sınırlıdır; büyük exact alan token'ları eski SEG03 directory sınırına kadar
okunur. Token sözlüğü hâlâ RAM'dedir ve eski bulk BTreeMap yerleşimi korunur.
Paketlenmiş kayıt/ID tabloları bir run açılırken geçici olarak hâlâ ayrılır ve
sidecar doğrulamasından sonra bırakılır. Açılış belleği sabit bütçeli değildir.

Değişmez `.fdb` checkpoint frame'inin CRC/footer'ı önce 64 KiB bloklarla tamamen
doğrulanır, ardından JSON changes kayıt kayıt okunur. Batch schema, key/version,
manifest identity ve source CRC kontrolleri korunur. JSON giriş buffer'ı 64 KiB;
tek Change scratch'i mevcut 64 MiB frame sınırına kadar büyüyebilir. Bu limit
toplam proses RAM garantisi değildir. Hata durumunda geçici derived builder
yayımlanmaz. WAL replay'i atomik Batch çözümlemesini kullanmaya devam eder;
serileştirilmiş payload, Batch uygulanmadan önce bırakılır.

Bütün build'lerde frame encode tek output Vec'e serileştirir; SEG03 builder
directory JSON'unu doğrudan bounded BufWriter'a yazar. Kalıcı/cache byte formatı
değişmez; kaynak sürümü ve 0.1 fixture'ı korunur. Builder'ın kayıt/token tabloları,
caller batch'i, WAL DOM'u ve büyük query çıktıları genel bellek bütçesine henüz
bağlanmamıştır. Ölçümler: [akışlı açılış doğrulaması](STREAMING-MEMORY-VALIDATION.md).
SDB için hacim+tam referans+parent+ad, Fundops için açık doğal anahtar örnekleri
adapters modülündedir. Dosya içerikleri çıkarılmış UTF-8 bölüm kayıtları olarak
metadata kayıtlarına links ile bağlanabilir. Extractor, canlı USN takibi,
HTTP servisi, SQL, MVCC, dağıtık replikasyon ve otomatik GC bu sürümde yoktur.

## İzole rkyv payload deneyi

`experimental-rkyv-payload` default kapalıdır. `rkyv_payload` modülü belgeyi
archive olarak kodlar; fields için kendi düz postorder değer grafını kullanır.
Contains doğrulaması güvenli bytecheck/graph kontrolünden sonra yalnız archived
title/text/key/version'ı okur, sonuç sayfasını tam belgeye dönüştürür. CRC ile
archive doğrulama maliyeti benchmark'ta ayrı ölçülür.

Default `Database`, WAL, manifest, SEG03 veya protokol rkyv arşiv codec'ini çağırmaz. Benchmark'ın
`PLOADB01` taşıyıcısı atılabilir export'tur, kalıcı `.fdb`/`.ready` kaynağı veya
`.idx` cache'i değildir. 0.1 fixture korunur. Üretimde codec kullanımı ayrı format
sürümü ve uyumluluk testi gerektirir. Ölçüm ve karar:
[rkyv payload doğrulaması](RKYV-PAYLOAD-VALIDATION.md).

Aynı deneysel modüldeki `TextMatcher`, eski fold, ASCII hızlandırılmış fold
ve iki tekrar kullanılan String tamponuyla fold seçeneklerini karşılaştırır.
Normalizasyon ve alt dize tarama süreleri ayrı profillenir. Bu payload deneyinde
motor sorgu yolu değiştirilmedi; normalleştirilmiş corpus/cache saklanmadı.
[Normalleştirme ölçümü](FOLD-VALIDATION-20261011.md).

## Disk sorgusunda tekrar kullanılan normalleştirme tamponları

Payload deneyinin ardından default disk contains doğrulamasındaki iki döngü
ortak `QueryTextScratch` kullanır. Paylaşılan `index::fold_into`, ASCII için
toplu lowercase ve UTF-8 için aynı Türkçe/Unicode eşlemelerini uygular. Başlık
ve gövde tamponları sorgu içinde tekrar kullanılır. Başlık bütün terimleri
karşılıyorsa gövdeye gerek kalmaz. Eski 256 KiB gövde cache'i korunur; başlık
cache'lenmez. Her scratch sonraki adayda 128 KiB üzeri kapasitesini bırakır;
büyük tek belge geçici olarak daha fazla alan ister. Bu bir proses RAM sınırı
değildir. Sorgu sonunda scratch ve cache bırakılır.

Yazma/gram üretimi/terim hazırlamasındaki `index::fold` ve delta yerleşimi aynı
kalır. JSON payload ve kaynak doğrulaması korunur; rkyv motor tarafından
çağrılmaz. [Gerçek API, sayfalama ve bellek ölçümü](ENGINE-FOLD-VALIDATION-20261011.md).

## Bağımsız offset payload deneyi

`experimental-rkyv-payload` mevcut deney altyapısında `binary` codec'ini de
açar; yeni feature eklenmedi. `rkyv_payload::binary` rkyv kodlamasını kullanmaz.
`OFF1` başlığı sürüm, beş UTF-8 metin başlangıcı, fields/links başlangıçları ve
son offset'i taşır. Fields null/bool/tamsayı/float/string/list/map etiketleriyle,
links uzunluklu UTF-8 anahtar parçalarıyla saklanır. Unsigned sayı etiketi JSON
u64 değerlerini yuvarlamadan korur; metinler sıkıştırılmaz.

`checked` tüm offset'leri, UTF-8'i, metadata gramerini, sıralı map anahtarlarını,
sonlu float'ları ve 128 derinlik sınırını kontrol eder. Metinler byte tamponundan
ödünç alınır; metadata doğrulamasında alan ağacı oluşturulmaz. Tam belge yalnız
ilk 50 sonuç için oluşturulur. Benchmark taşıyıcısı her okumada CRC ve
key/version kimliğini ayrıca doğrular; JSON da aynı taşıyıcıyı ve reusable fold'u
kullanır. Açılış tüm kayıtları doğrular. Dosya ayrı `binary.payload-bench`
çıktısıdır; `.fdb`, `.ready`, `.idx`, WAL/manifest/protokol ve default motor
yolları değişmez. [Ölçüm ve kabul kararı](BINARY-PAYLOAD-VALIDATION-20261011.md).

## Gerçek API üzerinde geçici payload bağlama

Aynı feature altında yalnız açık `Database::attach_payload_benchmark` çağrısı,
tek immutable segment ve boş delta koşulunda JSON veya binary benchmark
export'unu bağlayabilir. Normal `Database::open` dosyayı keşfetmez/bağlamaz.
Bağlama tüm 100k kaydı mevcut indeksin tam belgeleriyle karşılaştırır; kaynak
`.fdb` doğrulaması daha önce normal açılışta yapılır. Corpus'a özel ordinal
key/version sözleşmesi nedeniyle bu genel bir motor payload API'si değildir.
Paged metadata/tombstone/çok segment bu bağlama deneyinde desteklenmez.

Posting/adayı üretme, görünürlük maskeleri, filtreler, sıralama, toplam ve
sayfalama normal `Database::search` içindedir. Contains doğrulamasında borrowed
title/text ve aynı `QueryTextScratch` kullanılır; sonuç hidrasyonu aynı bağlı
codec'ten tam belge üretir. JSON kontrolü ve binary aynı positional I/O,
tekrar kullanılan byte tamponu ve her okumada CRC/identity kontrolünü kullanır.
Metadata/UTF-8 doğrulaması binary için de her adayda sürer. Mutex payload
tamponunu korur; eşzamanlı sorgu throughput'u bu deneyin kapsamı değildir.

Original SEG03 ve JSON kaynak dosyaları korunur. Geçici payload ek dosyadır;
disk büyümesi ve tam bağlama süresi gerçek maliyet olarak ölçülür, kaynak/cache
yerine geçmediği için kalıcı binary format tasarımı veya disk tasarrufu sonucu
çıkarılamaz. Motor stats bu ek export'u içermez; benchmark ayrıca
`overlay_bytes`, `attach_ms` ve `total_ready_ms` kaydeder. Bozuk overlay ve tam
belge uyuşmazlığı reddedilir, normal reopen otomatik olarak JSON yolunu kullanır.

[Gerçek motor sonuçları ve reddedilen geçici overlay kapısı](ENGINE-BINARY-VALIDATION-20261011.md).
### Yan yana okuma ve kayıt listeleri (0.4.0)

- **Yan yana okuma (`src/engine/ahead.rs`):** bir koşunun işi 1 ms'yi aşarsa
  (disk bekleniyor demektir) kalanları en çok 7 yardımcı iş parçacığı okur;
  bütün süreçte sınır 16. Mühürlü açılış, alaka aramasının sözlük ve liste
  okumaları ve sonuç belgeleri kullanır. Bellekteki veride yardımcı başlamaz.
- **Çok kelimenin kayıtları (`words.rs`, `sort_slots`):** kayıt numaraları koşunun
  1/32'sini bulunca sıralanmaz, bit kümesinde işaretlenir; küme listeden çok
  bellek tutmaz. Bir kelimenin tarih sırasındaki yürüyüşü, kelimenin olmadığı
  kayıtları tek döngüde geçer
  ([ölçüm](benchmarks/search-speed-20261224/summary.txt)).

### Eski dosyaların silinmesi (0.4.0)

Commit'in gereksiz bıraktığı dosyalar Windows'ta `fdb-after` iş parçacığında
silinir; commit beklemez. Veritabanı başına aynı anda tek silme çalışır, bekleyenin
yerine yenisi geçer, kapanış sonuncuyu bekler. Linux'ta commit içinde silinir.

### Commit'in yardımcı iş parçacıkları (0.4.0)

Commit'in kısa işleri (belge sıkıştırma, kelimeleri kesme ve yazma) `src/helpers.rs`
içindeki iş parçacıklarında çalışır. Veritabanı bunları açık kaldıkça tutar; sayıları
bir commit'in aynı anda gerektirdiği kadardır, kapanışta biterler. Her commit'te yeni
açılanlar Windows'ta büyük birleştirmenin yanında 0,2 s'ye kadar geç başlıyordu.
Öncelikleri diğer iş parçacıklarının önündedir; birleştirmelerinki değişmez.

Büyük birleştirmenin çıktısı Unix'te 4 MiB'da bir diske indirilir (`Paced`,
`words_build.rs`), yoksa ~45 MB bir commit'in sync'i içinde yazılıyordu. Sırası gelmiş
büyük birleştirme varken yeni küçük birleştirme ve sürüm temizliği başlamaz
(`merge_all_waits`); yoksa sürekli yazmada ona sıra gelmiyordu. Commit'i bekletecek
kadar çok run birikmişse kural uygulanmaz
([ölçüm](benchmarks/speed-20261227/README.md#uzun-commitin-nedeni-ve-düzeltmesi)).

## İsteğe bağlı okunabilir snapshot — 26 Ekim 2026

`Database::snapshot_reader()` kanalını açan yazıcı başarılı commit/flush/install
sınırlarında hazır bir immutable görünüm yayımlar. `SnapshotReader::acquire()`
yalnız hazır Arc pointer'ını kısa RwLock altında alır; sorgu bu kilidi tutmaz.
`Snapshot::get/search/search_into` sürüm boyunca aynı sequence ve görünürlük
kurallarını kullanır. API opt-in'dir; sıradan `Database` çağrıları için kanal
ve yayın kopyası kurulmaz. [Paylaşılan/kopyalanan yapılar ve sınırlar](SNAPSHOT-DESIGN-20261026.md).

Kaynak/indeks handle'ları Arc ile paylaşılır. Görünürlük bit maskeleri yayından
önce paged anahtar cursor'ıyla hazırlanır. Owned delta bir yayın için bir kez
kopyalanır; düşük RAM iddiası yalnız bu yolla kurulmaz. Snapshot aktif WAL
kimliğini de pinler. Son okuyucu bırakınca dosya/indeks lease'leri önce kapanır,
sonra son doğrulanmış manifest kimliği ve güncel writer/job/pin listesine göre
emekli dosyalar toplanır. GC ve manifest yayımı ayrı bir mutex ile sıralanır;
snapshot edinme bu mutex'e girmez. Açık snapshot'lar yazıcı kapanınca da DB
kilidini korur. Kalıcı codec, SEG/WAL/manifest sürümleri değişmez.

`acquire_timed`, `search_with_waits`, `release` ve yayın sayaçları admission,
cache mutex ve son okuyucu temizliğini ayrı gözlemlemek içindir. Writer-owned
cache bekleme sınıflaması, contention anında görülen mutex sahibini örnekler;
tüm OS scheduler/disk kuyruğunun nedeni bu sayaçlardan çıkarılamaz. Normal
Drop aynı temizliği yapar; explicit release hatayı ve maliyeti raporlar.
## Küçük streamed WAL katmanı — Adım3 /26 Ekim2026

> **0.4.0 (24 Aralık 2026):** katman varsayılan olarak açıktır; sınırlar artık commit
> başına 128 değişiklik ve 8 MiB, arka plan boşaltması 256 anahtar ya da 8 MiB'de.
> Dolu disk gibi bir ekleme hatası geri alınır, tutamak açık kalır. Eşit yazma
> hızında [bedeli](benchmarks/light-default-20261224/summary.txt). 0.4.1'de kapatma
> ayarı kaldırıldı: küçük commit her zaman bu katmana yazar. Aşağısı ilk tasarımın
> kaydıdır.

`set_streamed_wal_layer(true)` yeni küçük yazma yolunu açıkça etkinleştirir;
varsayılan kapalıdır. Küçük çağrı synced mevcut-codec WAL frame'i ve adresli
volatile satırlarla yayımlanır; önceki worker beklenmez.512-key/16MiB eşiği
ve büyük/owned-fallback'te foreground flush maliyeti vardır. Bu eşikte50ms
görünürlük kapısı tutulmadığı için global hızlı-commit garantisi verilmez.
`set_streamed_wal_layer(false)` mevcut delta'yı silmez; sonraki commit mevcut
segment yoluyla devam eder. Kalıcı biçim değişmez.

Dirty recovery WAL payload'ını doğrulayıp adres+CRC/version ve volatile arama
özetini kurar; özgün/folded gövde saklanmaz. Snapshot maskeleri değişmeyen
segment öneki ve WAL shadow için artımlı hazırlanır. Uzun ASCII terimlerin
gramları da exact kısa üyelik tablosuyla elenir; diğer byte gramları için
conservative filtre sonrası gerçek metin doğrulaması kullanılır. Kısa exact
üyelik sayımı RAM indeksi gibidir; dönen payload CRC/kimlik kontrolüyle okunur.
`commit_streamed_chunks` sonuçlarında atomic=false ve her ack sequence/chunk
boyutu vardır; geç hata önceki ack'leri geri almaz. Owned input/delta RAM'i ve
süresiz snapshot pinleri için toplam proses bütçesi iddiası yoktur.

[Tasarım/sınırlar](SMALL-COMMIT-DESIGN-20261026.md),
[ölçüm/kapılar](SMALL-COMMIT-DIRTY-OPEN-10K-20261026.md).
