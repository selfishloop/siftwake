# Yazma yolunda merge örtüşmesi — 50k ingest

21 Kasım. Varsayılan derleme değişti: büyük akışlı commit'ler artık arka
plandaki merge'i beklemiyor. Kaynak, indeks ve manifest biçimleri aynı.
Önceki adım: [türetilmiş önbellekler](DERIVED-INGEST-50K-20261120.md).

## Sonuç

İlk 50.000 cap200k belgesi, 500 belge/commit akışlı ingest, sonunda
`maintain_idle`. ABBA: A öncesi → şeritler → şeritler → A öncesi. Her kol boş
geçici klasöre yazdı, klasör koldan sonra silindi.

| Ölçüm | A öncesi | Şeritler |
| --- | ---: | ---: |
| Yazma, 100 commit | 33,10 / 31,62 s | **28,81 / 29,32 s** |
| Bakım (`maintain_idle`) | 5,39 / 5,27 s | 5,49 / 5,62 s |
| Toplam | 38,50 / 36,89 s | **34,29 / 34,94 s** |
| Süreç CPU | 38,11 / 36,98 s | 36,67 / 37,34 s |
| Commit p50 | 222 / 212 ms | 218 / 220 ms |
| **Commit p95** | 978 / 961 ms | **463 / 483 ms** |
| Commit max | 1.117 / 1.023 ms | 1.046 / 1.026 ms |
| Tepe private commit | 17,14 / 16,56 MiB | 16,82 / 16,41 MiB |
| Disk, run sayısı | 307,74 MB, 3 | 307,74 MB, 3 |
| `kendisine çıkacağını` ilk 50 | 71,6 / 80,2 ms | 69,9 / 69,9 ms |

- **Toplam ingest %7–11 kısaldı, commit p95 yarıya indi.**
- **RAM artmadı.** Kullanıcı sınırı +3–4 MiB'tı; ölçülen tepe aynı aralıkta.
- Disk ve sorgu sonuçları aynı. Commit max hâlâ ~1 s.

[Ham sonuçlar](benchmarks/ingest-lanes-50k-20261121/ingest.jsonl) ·
[Koşu kimliği](benchmarks/ingest-lanes-50k-20261121/status.json)

## Neden

İz, 100 commit'in 32,6 s'lik yazmasında commit'lerin 30 kez önceki merge'i
toplam 10,3 s beklediğini gösterdi. Büyük commit flush etmeden önce merge'i
bekliyordu. Ayrıca sistemde tek kaynak yazıcı ve tek kurucu yuvası vardı;
commit, merge'in kurucusunu da sırayla bekliyordu.

| İz aşaması | A öncesi | Yalnız bekleme kaldırma | Şeritler + sınır 12 |
| --- | ---: | ---: | ---: |
| `merge.join` beklemesi | 10.270 ms / 30 | 5.906 ms / 30 | **758 ms / 30** |
| `stream.run_write` | 8.977 ms | 11.019 ms | 9.170 ms |
| `stream.stage_frame` | 11.827 ms | 12.430 ms | 11.500 ms |
| İz toplamı | 32.575 ms | 34.319 ms | 29.955 ms |
| Commit p95 | 966 ms | — | 537 ms |

[İz verileri](benchmarks/write-trace-50k-20261120/)

## Değişiklik

- **Bekleme yalnız gerektiğinde.** Büyük commit, flush ve run yazımından önce
  WAL ön ek işçisini yine bekler (sıra güvenliği), bitmiş merge'i kurar.
  Çalışan merge'i yalnız run sayısı 12'ye ulaştıysa bekler; aksi halde merge
  commit'in yanında sürer.
- **İki şerit.** Yazıcı iş parçacığı ve bakım işçileri (merge, revizyon, WAL
  ön ek flush) ayrı birer kaynak yazıcı ve kurucu yuvası kullanır. Commit,
  merge'in kurucusunu beklemez. Her şerit içinde eski kural geçerli: aynı anda
  bir kaynak yazıcı ve bir kurucu.
- **Bütçe.** Ortak çalışma havuzu 16 → 20 MiB. Akışlı commit dışındaki bir
  kurucu 8 MiB tercih eder, en az 4 MiB ile çalışır. Posting havuzu (2 MiB)
  değişmedi.

[Kaynak](../src/engine.rs) · [Akışlı commit](../src/engine/streamed.rs) ·
[Bütçe](../src/write_budget.rs)

## Denenip bırakılanlar

- **B: paralel gram çıkarma.** Belgeler 64 KiB'lık gruplarda toplanıp gövde
  gramları en çok 4 iş parçacığında önceden hesaplandı. Belge hazırlama
  11,8 → 11,6 s, ölçülebilir kazanç yok. Ayrıntılı zamanlama darboğazın gram
  çıkarma değil, seri posting ekleme (5,9 s) olduğunu gösterdi. B şeritlerle
  birlikte tepe RAM'i 22,25 MiB'a çıkardı. Geri alındı.
- **Geri basınç sınırı 8.** Merge'ler büyüdükçe 4 commit'lik süreye sığmadı;
  run sayısı 8'e dayanıp 30 bekleme sürdü (7,4 s). 12 ile 0,76 s.

## Kalan yazma maliyeti

Ayrıntılı zamanlama (iş parçacığı süreleri, örtüşür):

| Kalem | Süre |
| --- | ---: |
| Run indeksini yazma (`builder.finish_delta`, 100 commit) | 7,4 s |
| Yeni yazılan run'ı yeniden açma (`segment.open`, 260) | 6,5 s |
| Seri posting ekleme (`index.gram_posting_loop`) | 5,9 s |
| Kaynak kodlama ve yazma | 2,9 s |
| Merge işçisi (arka plan) | 16,9 s |

Yeniden açma, açılış hızıyla aynı kod yolu: dizin ve metadata her yazımdan
sonra diskten ayrıştırılıyor. Açılış iyileştirmesi ingest'i de kısaltacak.

[Ayrıntılı zamanlama](benchmarks/write-trace-50k-20261120/timing.jsonl)

## Doğrulama

Test paketleri: varsayılan **239 / 0 / 16**, sözlük **246 / 0 / 17**, sıralama
**255 / 0 / 19** (geçti / kaldı / ignored). Paketler merge, revizyon, WAL ön ek,
process-kill, snapshot ve yayın oracle testlerini içeriyor. `cargo fmt --check`
ve dört profilde (varsayılan, sözlük, sıralama, `diagnostic-timing`) Clippy
`-D warnings` geçti. [Loglar](benchmarks/ingest-lanes-50k-20261121/)

## Ölçüm sınırları

- Bu yük 500 belgelik büyük commit'ler. Küçük commit'li WAL katmanı, churn,
  4R eşzamanlı okuma ve soğuk cache bu turda ölçülmedi.
- Ingest sırasında run sayısı 12'ye kadar çıkabilir; ingest sırasındaki sorgu
  süresine etkisi ölçülmedi.
- RAM değerleri harness sürecinin Windows private commit sayacıdır.

## Ek: yeni yazılan run'ı ikinci kez açmamak

Kurucu, yazdığı indeksi zaten diskten açıp doğruluyordu (MET04 üretimi ve
doğrulaması dahil). Ardından run baştan bir kez daha açılıyordu. Artık flush,
akışlı commit, merge, WAL ön ek ve revizyon yazımları kurucunun açtığı handle'ı
kullanıyor. Kaynak doğrulaması değişmedi: CRC, replay veya native kontrol,
kimlik ve bağlama. Ek olarak indeks başlığının bu kaynağa bağlı olduğu kontrol
ediliyor. Kalan iş: MET04'ü kurucunun yazarken üretmesi (bir ayrıştırma daha).

Ölçüm 8 kol: ABBA + BAAB, kol başına aynı temiz ingest. Makine en temiz
koşudan yavaştı (aynı şerit ikilisi önceki temiz koşuda 34 s, burada 48–50,5 s);
karşılaştırma aynı koşudaki kollar arasındadır. Dört yan yana çiftin dördünde
yeni ikili önde: −3,82, −1,21, −3,71, −3,51 s.

| Medyan, 4 kol | Şeritler | + kurucu handle'ı |
| --- | ---: | ---: |
| Toplam ingest | 50,04 s | **46,68 s** (−%6,7) |
| Yazma | 42,85 s | **39,23 s** (−%8,4) |
| Bakım | 7,00 s | 7,49 s |
| Commit p95 | 724 ms | **675 ms** |
| Commit max | 1.578–1.645 ms | 1.379–1.491 ms |
| Süreç CPU | 54,32 s | 51,96 s |
| Tepe private commit | 17,56 MiB | 16,86 MiB |
| Disk, sorgu sonuçları | 307,74 MB | aynı |

Önceki iki koşu makine çok yüklüyken alındı ve ayrı dosyalarda saklandı.
[Sonuçlar](benchmarks/reopen-built-50k-20261121/ingest.jsonl) ·
[Yüklü koşu 1](benchmarks/reopen-built-50k-20261121/ingest-loaded-machine.jsonl) ·
[Yüklü koşu 2](benchmarks/reopen-built-50k-20261121/ingest-loaded-machine-2.jsonl)

Testler: varsayılan **239 / 0 / 16**, sözlük **246 / 0 / 17**, sıralama
**255 / 0 / 19**. Sıralama paketinin ilk koşusunda
`local_worker_pause_does_not_block_another_database_streamed_builder` yüklü
makinede 10 s zaman aşımıyla kaldı; tek başına üç kez ve tam paket tekrarında
geçti. Zamanlamaya duyarlı bir test olarak izlenmeli.
[Loglar](benchmarks/reopen-built-50k-20261121/)

## Ek: MET04 sayfalarını kurucu yazıyor

Kurucu, dizini yazarken akıttığı kayıtları sayfalı kayıt metadata'sına
(`records04.idx`, MET04) da veriyor. Bağlama (indeks boyutu, footer CRC'si,
sequence) footer yazılınca dosyaya işleniyor. İlk açılış artık MET04'ü üretmek
için dizini ayrıca ayrıştırmıyor; yalnız tam doğrulama geçişini yapıyor.
Herhangi bir adım başarısız olursa açılış dosyayı eskisi gibi kendisi üretir.
Çıktı açılışın ürettiği dosyayla bayt bayt aynı (0, 1, 63, 64, 65, 2047, 2048
ve 2049 kayıt). Yeni test, kurucudan sonraki açılışın MET04 yazmadığını ve
dosya silinince açılışın onu yeniden ürettiğini kontrol ediyor.

8 kollu ölçüm (ABBA + BAAB) gürültülü: makine koşu içinde dalgalandı. Yan yana
farklar −1,84, −1,48, +1,72, −9,86 s.

| Medyan, 4 kol | Kurucu handle'ı | + MET04 kurucuda |
| --- | ---: | ---: |
| Toplam ingest | 50,41 s | 48,75 s (−%3,3) |
| Yazma | 43,24 s | 41,90 s |
| Bakım | 7,19 s | 6,86 s |
| Commit p95 | 854 ms | 713 ms |
| Süreç CPU | 53,53 s | 52,54 s |
| Tepe private commit | 17,83 MiB | 16,54 MiB |

Kazanç küçük ve bu koşunun gürültüsüyle aynı büyüklükte; yön ve CPU süresi
beklenen etkiyle uyumlu. Disk ve sorgu sonuçları aynı.
[Sonuçlar](benchmarks/met04-builder-50k-20261121/ingest.jsonl)

Testler: varsayılan **240 / 0 / 16**, sözlük **247 / 0 / 17**, sıralama
**256 / 0 / 19**. `cargo fmt --check` ve dört profilde Clippy geçti.
[Loglar](benchmarks/met04-builder-50k-20261121/)
