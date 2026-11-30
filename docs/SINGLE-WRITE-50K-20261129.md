# Büyük commit'te tek sıkıştırma, WAL'sız (C aşamasının ilk adımı) — 50k, 29 Kasım

Tasarım: [SOURCE-FORMAT-DESIGN-20261129.md](SOURCE-FORMAT-DESIGN-20261129.md), C aşaması.
Önceki: [MERGE-COPY-50K-20261129.md](MERGE-COPY-50K-20261129.md) (B, `1a9c9bd`).
Commit edildi (C1).

## Ne değişti

- Büyük (hafif WAL katmanına girmeyen) commit'te aşama dosyasındaki girdiler
  çözülmeden, saklanan baytlarıyla (OFF1 ya da OFZ1) run kaynağına
  kopyalanıyor (`Stage::copied`). Önce: her belge aşamadan çözülüp yeniden
  kodlanıyor ve ikinci kez sıkıştırılıyordu. Her girdinin CRC'si, sınırları
  ve etiketi kontrol ediliyor; put açılıp (`payload::checked`, belge
  kurulmadan) anahtarı satırla karşılaştırılıyor ve sürümü okunuyor.
- Büyük commit WAL'a çerçeve yazmıyor. Run kaynağı (çerçeve başına fsync) ve
  indeks yazılıp manifest yayımlanıyor; commit sınırı bu yayım. Yayımdan önce
  kesilen commit yok: run dosyaları yayımlanmamış kalıyor ve sonraki yayımda
  toplanıyor (var olan yetim toplama).
- Davranış değişikliği: önce büyük commit WAL çerçevesi yazıldıktan sonra bir
  hata dönerse (ör. kaynak geri okuma farkı) yeniden açılışta WAL'dan geri
  geliyordu — hata dönen commit sonradan görünüyordu. Şimdi hata dönen commit
  yazılmamış oluyor.
- Değişmeyen: aşama dosyası (sırasız giriş, anahtar sırası, sınır ve koruma
  kontrolleri onun üstünde), hafif WAL katmanı (≤128 girdi) ve küçük
  commit'ler, kaynak biçimi.
- `write_run_recorded` `Recorded` (kayıt yazarken bilinen girdi) üzerinden
  genel: `Change` ve aşama girdisi `Staged`.

## Testler

- Yeni `staged_copy_keeps_the_stored_bytes_and_checks_each_entry`: run'a giden
  baytlar aşamadaki baytlarla aynı (ikinci kodlama yok), sıkıştırılmış kalıyor,
  sürüm ve anahtar doğru; bozuk bayt `Corrupt`; başka anahtarın baytlarını
  gösteren satır kimlik hatası.
- Yeni `process_kill_before_publication_leaves_the_commit_out`: kelime sözlüğü
  yazılırken (kaynak yazılmış, yayım yok) öldürülen commit: WAL dosyaları
  değişmemiş, Strict açılışta commit yok, eski commit sağlam, sonraki commit
  ve bakımdan sonra yetim kaynak kalmıyor.
- Değişen iki test eski davranışı ölçüyordu:
  - `source_read_back_mismatch_fails_the_commit_and_leaves_nothing_committed`
    (önce: "reopen recovers it"): geri okuma farkıyla hata dönen commit
    yeniden açılışta yok; aynı commit sonra başarılı, yetim kaynak yok.
  - `streamed_process_kill_before_ack_during_publication_and_after_ack`
    (`wal` kipi → `source`): run kaynağının çerçevesi tamamlanınca öldürülen
    commit hep-ya-hiç (0 ya da 500), var olan WAL dosyaları çerçeve almamış.
- Tam paket (21 test ikilisi, `--no-fail-fast`), `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings` temiz.

## Ölçüm

B ve A raporlarıyla aynı düzenek: `trwiki-100k-cap200k` ilk 50.000 belge,
özgün gövdeler, 500 belgelik commit, sıcak cache, sıra her turda ters. Komut:
`single-write-20261129/run.ps1` (2 tur) ve `run2/run.ps1` (2 tur daha), özet:
`compressed-payload-20261129/summary.mjs`.

**Makine bu oturumda gürültülü:** Tantivy B raporundaki 10,4 s yerine
12,1–14,3 s; arka planda tarayıcı ve başka uygulamalar çalışıyordu. Mutlak
değerler B raporuyla karşılaştırılamaz; kollar aynı oturumda kıyaslanıyor.

| 4 tur | B (`1a9c9bd`) | C1 (tek sıkıştırma, WAL'sız) | Tantivy |
| --- | --- | --- | --- |
| Yükleme + bakım | 15,56 / 14,70 / 14,20 / 14,23 s | 10,90 / 14,12 / 12,88 / 14,02 s | 12,10 / 12,63 / 12,57 / 14,34 s |
| ↳ ön plan yazma | 12,15 / 10,73 / 10,12 / 10,09 s | **7,91 / 9,72 / 9,61 / 9,85 s** | 12,01 / 12,51 / 12,49 / 14,26 s |
| CPU | 22,4 / 21,8 / 21,5 / 21,1 s | **15,1 / 21,0 / 19,5 / 20,2 s** | 21,3 / 22,8 / 22,0 / 24,3 s |
| Tepe private commit | 23,3–24,0 MiB | 21,4–24,8 MiB | 43,4–45,8 MiB |
| Disk | 169,6 MB | 169,6 MB | 127,6–128,4 MB |
| Önek ilk sayfa (41 toplam) | 27,4–29,3 ms | 27,4–29,1 ms | 36,3–40,6 ms |
| Kelime ilk sayfa | 23,3–25,5 ms | 23,9–25,3 ms | 30,9–34,3 ms |
| Alt dize ilk sayfa | 197–212 ms | 197–210 ms | — |

- **Ön plan yazma her turda B'den kısa** (medyan 10,4 → 9,7 s, −%7), CPU her
  turda az (medyan 21,7 → 19,9 s). Yükleme + bakım medyanı 14,5 → 13,5 s;
  Tantivy'ye oran (medyan) 1,15 → 1,07. Dağılım geniş (C1 10,9–14,1 s): kaç
  saniyesinin gürültü olduğu bu oturumda ayrılamıyor.
- Arama, disk ve RAM aynı (okuma yolu ve biçim değişmedi).

Ölçülmeyenler: sessiz makinede tekrar, merge başına süre dökümü, soğuk cache,
eşzamanlı yük, büyük belge matrisi, hafif WAL katmanı açıkken (o yol
değişmedi), 50k üstü.

## Sırada

- C'nin kalanı: aşama dosyası olmadan geliş sırasıyla doğrudan run kaynağına
  yazmak (belge bir kez yazılır; kurucu sırasız girdiyi kabul etmeli). Bugün
  aşama dosyası yazılıp tekrar okunuyor.
- Revizyon geri kazanımında yeni kaynağın geri okunması.
- Alt dize ilk sayfa +%55 (A'dan beri).

## Ek: büyük commit'in dökümü (C'nin kalanından önce)

Geçici izleme yamasıyla (commit edilmedi, `single-write-20261129/phase-probe/`)
`6970e8c` üstünde 50k bir kez, iki koşu. İzleme ek yük getiriyor (ön plan
yazma 13,3–13,5 s, izlemesiz 9,7 s); oranlar yol gösterici, mutlak değerler değil.

| 100 commit toplamı | süre | pay |
| --- | --- | --- |
| Aşama: kodlama + sıkıştırma | 0,69 s | %5 |
| Aşama: bellek içi indeks | 0,60 s | %4 |
| Aşama dosyasına yazma + kontrol | 0,76 s | %6 |
| Çağıranın belge üretimi (corpus okuma) ve sürüm kontrolü | ~1,6 s | %12 |
| Run kaynağına kopya (çerçeve başına fsync) | 0,83 s | %6 |
| İndeks yazma (`finish_delta`; posting 0,23 s) | ~0,3 s | %2 |
| **Yazılan indeksi yeniden açma** (`DiskIndex::open` + `open_source_built`) | **~1,8–2,6 s** | **%14–19** |
| Kelime sözlüğü yazma (`write_commit_words`) | 1,70 s | %13 |
| Manifest, yeni WAL, geri kazanım, merge yoklama | ~1,3 s | %10 |

- Aşama dosyasını kaldırmak (C'nin kalanı) en çok ~0,76 s (%6) kazandırır;
  karşılığında kaynak biçimi sırasız olur ve sırayı varsayan okuyucular
  (`from_native`, Strict açılış kontrolü, repack eşleştirmesi) değişir.
- En büyük kalem yazılan indeksin yeniden açılması (açık soru "yazılan indeksi
  yeniden açmayı kaldırmak"), sonra kelime sözlüğü yazımı.
