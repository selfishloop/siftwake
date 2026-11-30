# Aşama dosyasına toplu yazma — 50k, 30 Kasım

Önceki: [COMMIT-WORDS-THREAD-50K-20261130.md](COMMIT-WORDS-THREAD-50K-20261130.md) (`6415535`).
Commit edildi.

## Prob: büyük commit nereye gidiyor

`6415535` üzerinde, bütün yazma profili aşamalarını stderr'e yazan geçici bir
yamayla 50k seed koşuldu (`probe/`; ortalamalar commit başına, 500 belge):

| Aşama | Süre |
| --- | --- |
| Giriş (`stream.stage_frame`) | 30–33 ms |
| ↳ belgeleri aşamaya koyma (`push`) | 18,5 ms |
| ↳↳ kodlama ve LZ4 | 6,3 ms |
| ↳↳ aşama dosyasına yazma (belge başına seek + write) | **4,9 ms** |
| ↳↳ indeksleme | 2,7 ms |
| ↳ sürüm sorgusu | 0,3 ms |
| Run yazımı (`stream.run_write`) | 33–34 ms |
| ↳ kaynak | 7,5 ms |
| ↳ `finish_delta` | 9,3–9,9 ms |
| ↳ kelime thread'ini bekleme | 1,2 ms |
| ↳ run'ı açma | 7,2–7,6 ms |
| Yayım, yeni aktif WAL, geri kazanım, boşaltmalar | ~8 ms |

Commit'ler ilk yarıda ~55 ms, ikinci yarıda ~80 ms sürüyor. Arka plan
merge'leri çekirdek paylaşıyor; bu ayrıca incelenmedi.

## Ne değişti

Aşama dosyasına her belge ayrı bir seek + write ile yazılıyordu: 500 belgede
1000 sistem çağrısı. Artık girişler 128 KiB'lık bir tamponda toplanıp tek
yazımla gidiyor.

- Tampon hiç büyümüyor: bir kez 128 KiB ayrılıyor, taşacak girişten önce
  boşaltılıyor. 128 KiB ve üstü girişler tamponsuz yazılıyor.
- Dosya okunmadan önce tampon boşaltılıyor. Bu iki yerde oluyor: küçük commit
  sınırı aşıldığında önceki girişler indekslenmek için okunurken, ve
  `finish`'te. `changes`/`copied` boş tampon bekliyor (debug kontrolü).
- Dosyanın içeriği bayt bayt aynı: aynı girişler, aynı ofsetler, aynı
  çerçeve. Aşama dosyası geçici bir dosya; kesilmede kalan dosya eskisi gibi
  açılışta siliniyor.

## Testler

- Yeni `batched_stage_writes_match_the_entries_written_one_by_one`:
  - 120 giriş: silmeler ve tampondan büyük iki giriş (biri 32. girişten
    önce) var; dosya tamponun 4 katından büyük.
  - Dosya, girişlerin tek tek kodlanıp art arda eklenmesiyle bayt bayt aynı.
  - Küçük commit sınırında geri okunan girişler dahil her Put indekste.
  - `changes` her girişi geri veriyor.
  - Sınırdaki boşaltma kaldırılınca test kırılıyor (denendi).
- Tam paket (21 test ikilisi, `--no-fail-fast`), `cargo fmt --check` ve
  `cargo clippy --all-targets -- -D warnings` temiz. 128 KiB'a
  sıkılaştırmadan sonra `streamed` testleri, fmt ve clippy yeniden
  çalıştırıldı; ardından tam paket yeniden geçti (312 test).

## Ölçüm

`trwiki-100k-cap200k` corpus'unun ilk 50.000 belgesi, özgün gövdeler, 500
belgelik commit, sıcak cache.

**4 turluk tam koşu (ilk sürüm, 256 KiB büyüyebilen tampon):** sonuçsuz.
Makine çok gürültülüydü (Tantivy 12,0–14,6 s). Beklenen ~0,4 s'lik fark bu
gürültünün altında kaldı; turların ikisinde yeni sürüm iyi, birinde kötüydü.
Arama sayfaları oracle'a karşı doğrulandı, disk aynı (169,6 MB). Sonuçlar
`0-…3-*` dosyalarında.

**Eşli seed'ler (`paired/`, son sürüm, 128 KiB sabit tampon):**

- Her turda iki sürüm art arda koşuldu, sıra her turda ters.
- Her iki ikilide de yalnız aşama süreleri stderr'e yazılıyor.

| 4 eş | `6415535` | toplu yazma |
| --- | --- | --- |
| Giriş aşaması (commit başına) | 30,33 / 30,17 / 31,24 / 30,73 ms | **27,45 / 26,74 / 26,83 / 26,65 ms** |
| Ön plan yazma | 8,81 / 8,78 / 8,71 / 8,67 s | **8,63 / 8,37 / 8,31 / 8,25 s** |
| Yükleme + bakım | 12,46 / 12,61 / 12,50 / 12,40 s | 12,54 / 12,36 / 12,06 / 12,00 s |
| CPU | 20,8 / 21,0 / 20,7 / 20,9 s | 20,8 / 20,7 / 19,7 / 19,5 s |
| Tepe private commit | 21,8 / 21,6 / 21,8 / 22,9 MiB | 22,7 / 21,2 / 20,8 / 21,6 MiB |

- **Giriş aşaması her eşte kısa:** medyan 30,5 → 26,8 ms (−3,7 ms/commit).
- **Ön plan yazma her eşte kısa:** medyan 8,74 → 8,34 s (−%5).
- **Yükleme + bakım:** medyan 12,48 → 12,21 s. Bir eşte uzun (+0,08 s);
  bakım arka planda olduğu için gürültülü.
- **RAM:** artış yok (medyan 21,8 → 21,4 MiB). İlk sürümün 256 KiB'tan
  büyüyebilen tamponu ~+0,5 MiB gösteriyordu (`paired-256k/`); sabit 128 KiB
  bunu kaldırdı.

Ölçülmeyenler:

- Bu sürümün 4 turluk tam koşusu (arama matrisi ve Tantivy ile): makine
  sakinken yapılmalı.
- Soğuk cache, eşzamanlı yük, 50k üstü, Linux. Dosya filtresi olmayan
  makinede sistem çağrısı ucuzsa kazanç küçük olur.
- WAL yolundaki küçük commit'ler (≤128 belge) aynı tamponu kullanıyor; ayrı
  ölçülmedi.

## Sırada

- `finish_delta` (commit başına ~9,5 ms): kayıt ve posting spool'larının JSON
  gidiş-dönüşü.
- Kaynak yazımı (~7,5 ms) ve run'ı açma (~7,4 ms; kelime sözlüğü yükleme
  ~2,5 ms).
- Kodlama ve LZ4 (~6,3 ms): ayrı thread'e alınabilir.
- Commit'lerin ikinci yarıda uzaması (merge'lerle çekirdek paylaşımı).
