# Kurucu spool'larını bellekte tutmak — 50k, 30 Kasım

Önceki: [STAGE-BATCH-50K-20261130.md](STAGE-BATCH-50K-20261130.md) (`c5bde95`).
Commit edildi.

## Prob: `finish_delta`

`c5bde95` üzerinde geçici bir yamayla bir 50k seed koşuldu (commit başına
ortalama; arka plan merge'leriyle iç içe ölçüldüğü için yaklaşık):

| Adım | Süre |
| --- | --- |
| Terimleri gezip posting'leri yazma | 1,5 ms (~1400 terim) |
| Kayıt dizini (spool'dan) | 1,3 ms |
| Posting dizini (spool'dan) | 1,7 ms |
| İndeks CRC'si | 0,04 ms |
| fsync | 0,6 ms |
| Kurucunun durumundan açılış | 0,02 ms |

- Bu adımların toplamı ~5 ms; aşama probunda `finish_delta` 9,3–9,9 ms.
- Kalan ~4 ms ölçülmedi. Adaylar: geçici dosyaların oluşturulması, silinmesi
  ve yeniden adlandırılması (spool'lar, MET04 yan dosyası, indeksin geçici
  adı).
- Commit indeksi küçük: ~138 KB, ~1400 terim. Metin terimleri kaynak
  referanslı olduğundan buraya girmiyor.

## Ne değişti

Kurucunun iki spool'u (kayıtlar ve posting dizini) her commit'te geçici bir
dosya oluşturup okuyup siliyordu, oysa içerikleri küçük: 500 kayıt ~75 KB,
~1400 terim ~85 KB.

- Spool baytları artık 128 KiB'a kadar bellekte (`spool_buffer::Spool`);
  aşınca dosya oluşturulup baytlar oraya geçiyor.
- Merge'ler ve büyük kurulumlar eskisi gibi dosya kullanıyor. Commit'te
  spool dosyası oluşmuyor.
- Giriş biçimi (uzunluk, CRC, JSON) ve okuma sırasındaki kontroller aynı.
  Bellekteki baytlar da aynı CRC ve sınır kontrollerinden geçiyor.
- Tavan: kurucu başına 2 × 128 KiB.

## Testler

- Yeni `small_spools_stay_in_memory_and_large_ones_spill_once`:
  - Sınır altında dosya oluşmuyor.
  - Sınırı aşan spool bir kez dosyaya geçiyor, bütün baytlar sırasıyla geri
    okunuyor.
  - Dosya düşürülünce siliniyor; boşaltılmış spool yazım kabul etmiyor.
- Kayıt ve posting spool testleri her kesim noktasında iki biçimde kırılmayı
  bekliyor:
  - dosya kesilince ve bozulunca (eskisi gibi);
  - aynı kesim ve bozulma bellekteki baytlarda (yeni).
- Kayıt spool testi 2000 kayıtla dosyaya taşan yolu da sınıyor.
- Tam paket (313 test, `--no-fail-fast`), `cargo fmt --check` ve
  `cargo clippy --all-targets -- -D warnings` temiz.

## Ölçüm

Eşli seed'ler (`paired/`): `trwiki-100k-cap200k` corpus'unun ilk 50.000
belgesi, özgün gövdeler, 500 belgelik commit, sıcak cache. Her turda iki
sürüm art arda koşuldu, sıra her turda ters. Her iki ikilide de yalnız aşama
süreleri stderr'e yazılıyor.

| 4 eş | `c5bde95` | bellekte spool |
| --- | --- | --- |
| Run yazımı (commit başına) | 29,76 / 30,31 / 30,24 / 28,96 ms | **28,28 / 29,14 / 28,63 / 28,22 ms** |
| Ön plan yazma | 8,38 / 8,20 / 8,10 / 8,10 s | 7,95 / 8,14 / 8,16 / 7,96 s |
| Yükleme + bakım | 12,17 / 11,96 / 11,86 / 11,95 s | 11,85 / 11,92 / 12,03 / 11,69 s |
| CPU | 20,0 / 20,0 / 19,7 / 19,5 s | 19,5 / 19,3 / 19,6 / 19,0 s |
| Tepe private commit | 21,4 / 22,7 / 22,0 / 22,0 MiB | 21,8 / 22,3 / 21,3 / 23,5 MiB |

- **Run yazımı her eşte kısa:** medyan 30,0 → 28,5 ms (−1,5 ms/commit).
- **Ön plan yazma:** medyan 8,15 → 8,05 s (−%1). Bir eşte uzun; fark
  gürültü düzeyinde.
- **CPU:** her eşte biraz düşük (medyan 19,85 → 19,4 s).
- **RAM:** aynı (medyan 22,0 MiB).

Sonuç: kazanç küçük. Açıklanmayan ~4 ms'nin çoğu spool dosyalarından
gelmiyor.

Ölçülmeyenler:

- arama matrisiyle 4 turluk tam koşu (arama yolu değişmedi);
- soğuk cache, eşzamanlı yük, 50k üstü, Linux;
- merge'lerdeki etki (merge spool'ları çoğunlukla sınırı aşıyor).

## Sırada

- `finish_delta`'nın kalan ~4 ms'si: indeksin geçici dosyası, yeniden
  adlandırma ve MET04 yan dosyası. Önce prob.
- Kaynak yazımı (~7,5 ms) ve run'ı açma (~7,4 ms).
- Kodlama ve LZ4'ü (~6,3 ms) ayrı thread'e almak.
