# Run yazımındaki dosya işlemleri ve okuma penceresi — 50k, 30 Kasım

Önceki: [MEMORY-SPOOL-50K-20261130.md](MEMORY-SPOOL-50K-20261130.md) (`0a30077`).
Kod değişikliği yok: denenen okuma penceresi kazanç vermedi, geri alındı.
Bu belge probu ve olumsuz sonucu kaydediyor.

## Prob: commit başına run yazımı

`0a30077` üzerinde geçici yamalarla 50k seed (`file-ops-probe.stderr`,
`copy-probe.stderr`). Yalnız commit'lere düşenler, ortalama; kaynak ~1,45 MB:

| Adım | Süre |
| --- | --- |
| Kaynak: dosya oluşturma | 0,32 ms |
| Kaynak: aşama girişlerini kopyalama ve yazma | ~5,2 ms |
| ↳ girişleri okuma (giriş başına bir `read_at`) | 1,7 ms |
| ↳ LZ4 açma ve anahtar/sürüm kontrolü | 1,5 ms |
| ↳ giriş CRC'si | 0,2 ms |
| Kaynak: çerçeveyi geri okuma | 0,25 ms |
| Kaynak: fsync | 1,1 ms |
| Kaynak: tam CRC (`prefix_crc`) | 0,27 ms |
| İndeks: dosya oluşturma | 0,33 ms |
| İndeks: MET04 yan dosyasını bitirme | 2,8 ms |
| ↳ fsync | 0,46 ms |
| ↳ yeniden adlandırma | 0,76 ms |
| İndeks: fsync | 0,61 ms |
| İndeks: yeniden adlandırma | 0,70 ms |
| Manifest yayımı | 1,9 ms |
| Yeni aktif WAL | 1,1 ms |

Commit başına fsync'ler: kaynak 1,1 ms, indeks 0,6 ms, MET04 0,5 ms, kelime
sözlüğü ~1–1,6 ms, manifest ve yeni WAL. Bunların üçü (indeks, MET04, kelime
sözlüğü) türetilmiş dosyalar.

## Denenen: aşama okuma penceresi (geri alındı)

Bir giriş bir öncekinin bittiği yerden başlıyorsa aşama dosyasının sonraki
128 KiB'ı tek seferde okunuyor, değilse giriş eskisi gibi tek başına
okunuyordu. Kontrollerin hiçbiri değişmiyordu. Testi yazıldı (her okuma
sırası, pencereden büyük girişler, sondan taşan giriş; mutasyonla kırıldı)
ve tam paket geçti (314 test).

Eşli 4 seed (`paired/`; makine bu turda öncekilerden belirgin hızlıydı,
ön plan yazma ~6,8 s):

| 4 eş | `0a30077` | okuma penceresi |
| --- | --- | --- |
| Run yazımı (commit başına) | 24,16 / 23,69 / 25,00 / 23,88 ms | 23,78 / 24,74 / 25,16 / 22,68 ms |
| Ön plan yazma | 6,92 / 6,75 / 6,84 / 6,73 s | 6,81 / 6,74 / 6,94 / 6,58 s |
| Tepe private commit | 20,2–21,3 MiB | 20,8–23,0 MiB |

- Fark yok: run yazımı medyanı 24,0 → 24,3 ms, eşlerin ikisinde iyi,
  ikisinde kötü.
- Ön plan yazma medyanı 6,79 → 6,78 s.
- Kod ve 128 KiB'lık tampon kazanç vermediği için değişiklik tutulmadı
  (denenen dosya: `streamed-window.rs.txt`).

## Kalanlar ve karar gerektirenler

Commit'in kalan kalemleri tek tek küçük (her biri ≤ 2 ms). Daha büyük
adımlar karar gerektiriyor:

- **Türetilmiş dosyaların fsync'i (indeks, MET04, kelime sözlüğü;
  ~2–2,7 ms/commit):**
  - Bunlar türetilmiş; kaynak ve manifest senkron kalır.
  - Ama çökme sonrası bozuk bir indeksin açılışta yakalanıp kaynaktan
    yeniden kurulması gerekir. Varsayılan (mühürlü) açılış tam CRC
    okumuyor, bu yüzden tasarım ve kesilme testleri gerekiyor.
- **Anahtar/sürüm kontrolü için LZ4 açma (~1,5 ms):** kontrolü kaldırmak onu
  zayıflatır. Anahtar ve sürüm satırda tutulup açma atlanabilir; ama bu, ait
  olduğu satırın baytlarını gösteren iç tutarlılık kontrolünü kaldırır.
- **Commit'lerin ikinci yarıda uzaması:** arka plan merge'leriyle çekirdek
  paylaşımı; ayrı inceleme.
