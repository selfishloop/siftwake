# Alaka aramasının hızı, 27 Aralık 2026

600 rastgele arama (`mq.tsv`), alaka sırası, ilk 10, sıcak, tek okuyucu, 3 tur;
her aramanın 5'er koşudan ortancası, sonra 3 turun ortancası. Tantivy 0.27.0.
Özet: `results.txt` (`ana.cjs`), program: `relq.rs`.

- **Corpus:** gerçek Türkçe Vikipedi. `full`: 50 bin belge. `1m`: aynı metinler
  300 baytı geçince kelime arasından kesildi, 1 milyon kısa belge; her biri
  belgesinin başlığını taşıyor. Uzun belgelerle 1 milyon ölçülmedi.
- **Makineler:** Google VM (Linux, 4 çekirdek) ve Azure VM (Windows).
- `sift`: bakım sonrası (1 milyonda 13 parça). `sift1`: `merge_all` sonrası.
  `tan1`: tek parçaya birleştirilmiş. `tan`: Tantivy'nin kendi birleştirmesinin
  bıraktığı hâl (20 parça). İlk Linux turunda ve Windows'ta yalnız birleştirilmişi
  ölçüldü, dosyalarda adı `tan`.
- `keys`: Siftwake belgenin anahtarını okur; Tantivy yalnız iç numarasını verir.
- `pfx`: Tantivy'de kelime başı araması; sorguyu biz kurduk, daha hızlısı olabilir.
- `linux-1m-changed`: gizli belgesi olmayan parçada maske kurulmuyor
  (`hides_nothing`), sayfa bitleri parçadan parçaya yeniden kullanılıyor. Aynı
  600 aramada ilk 10 sonuç eskisiyle aynı (`ab-mask.sh`).

Ölçülmedi: soğuk disk, Windows'ta birleştirilmemiş Tantivy, birden çok okuyucu.

## Otomatik büyük birleştirme (`linux-1m-automatic`, `run-1m-automatic.sh`)

Aynı 1 milyon kısa belge ve 600 arama, Linux, 1000'lik commit'ler. `sift0`:
`large_merges` kapalı, `sift`: varsayılan (açık), `sift1`: ayrıca `merge_all`.
Yükleme ikişer kez; süreler ortanca / ortalama / p95, µs.

| | kapalı | otomatik | `merge_all` |
| --- | ---: | ---: | ---: |
| dosya | 14–15 | 7–8 | 1 |
| yükleme, s | 40,7–40,9 | 42,1–42,2 | 49,7 |
| yazılan, GB | 3,00–3,03 | 3,25–3,27 | 3,79 |
| kendi belleği, tepe, MB | 51–54 | 72–76 | ölçülmedi |
| commit ortancası, ms | 29,6–29,7 | 30,8–31,4 | 30,1 |
| belgelerle, tam kelime | 167 / 219 / 591 | 106 / 151 / 416 | 56 / 97 / 312 |
| belgelerle, kelime başı | 277 / 410 / 1233 | 193 / 327 / 1082 | 123 / 258 / 976 |
| anahtar, tam kelime | 141 / 186 / 544 | 87 / 127 / 387 | 41 / 78 / 282 |
| anahtar, kelime başı | 245 / 377 / 1192 | 175 / 300 / 1045 | 108 / 239 / 941 |

## Windows: 1 milyon belge yükleme, beta 3 ve otomatik birleştirme

Azure D4s_v5, sentetik kısa belgeler, 1.000'lik commit, varsayılan WAL, `run-windows-load.ps1`. Üç dakika sakinlikten sonra sırayla beta 3, yeni, yeni, beta 3, beta 3, yeni (`windows-load`):

| | Beta 3 | Yeni |
|---|---|---|
| Yükleme sn | 157,5 / 158,3 / 158,4 | 158,0 / 164,3 / 167,4 |
| Commit p50 ms | 136–137 | 131–134 |
| Commit p99 ms | 346–378 | 387–511 |
| En uzun commit ms | 393 / 420 / 481 | 744 / 816 / 984 |
| Yazılan GB | 12,2–12,4 | 14,0–15,6 |
| Özel bellek tepesi MB | 49–50 | 91–146 |
| Çalışma kümesi tepesi MB (eşlenmiş dosyalar dahil) | 140–147 | 672–1.437 |

Önceki tur (`windows-load-1`): 312 / 162 / 163 / 170 sn (yeni, beta 3, beta 3, yeni). İlki, 03:00 UTC'de başlayan Windows güncellemesinden sonraki ilk açılışın hemen ardındandı; en uzun commit'i 11,2 sn. Güncellemenin sebep olduğu güçlü olasılık, ayrıca kanıtlanmadı. Uzun commit'in hangi adımda beklediği ölçülmedi.

## Uzun commit'in nedeni ve düzeltmesi

Windows, 1 milyon sentetik belge, 1.000'lik commit. Adımlar `*.steps.txt`, diskin o
saniyesi `*.disk.txt`; özet `node long.cjs KLASÖR`. Disk uzun commit'lerde boştaydı:
commit'in açtığı yardımcı iş parçacıkları (belge sıkıştırma, kelime kesme ve yazma)
büyük birleştirme sürerken 0,2 s'ye kadar geç başlıyordu.

| Deneme | Klasör | Sonuç |
| --- | --- | --- |
| Birleştirme düşük öncelikli | `windows-prio`, `windows-starve` | En uzun commit 0,47–0,49 s, ama 8 dolu okuyucunun yanında birleştirme 48–50 → 328–349 s. Bırakıldı |
| Yardımcı, başlayınca öne geçiyor | `windows-first`, `windows-starve2` | En uzun commit yine 0,8–1,0 s. Bırakıldı |
| Yardımcı baştan öncelikli açılıyor | `windows-spawn`, `windows-starve3` | En uzun commit 0,62–0,86 s. Bırakıldı |
| **Yardımcılar açık kaldıkça tutuluyor** (`src/helpers.rs`) | `windows-kept` | En uzun 0,41–0,52 s (beta 3 0,47), p99 0,31–0,34 (0,40), yükleme 148–152 s (162). Kaldı |

- **Aç kalan birleştirme:** son hâlde 8 okuyucunun yanında büyük birleştirme 20 dakikada
  bitmedi (`windows-starve4`); küçük birleştirmeler sürekli öne geçiyordu. Artık sırası
  gelmiş büyük birleştirmeyi bekliyorlar (`merge_all_waits`): 300 bin belgede 28–31 s,
  yanındaki commit ortancası 0,3–0,6 s, en uzunu 1,5–1,7 s, saniyede arama 19–22 bin
  (değişiklikten önce 45–99 s; 1,7–1,8 s; 4,6–5,3 s; 30 bin) (`windows-starve5`).
- **Son kod** (`windows-turn`): en uzun commit 0,40 / 0,51 / 0,70 s, p99 0,32 / 0,34 /
  0,37 s, yükleme 149–155 s. Aynı turda beta 3: 0,43 / 0,48 s, 0,36 / 0,38 s, 161–164 s. 0,70 s'lik
  commit belge dosyasını yazarken bekledi (`run.source`); nedeni bilinmiyor.
- **Linux'ta neden başka:** birleştirme sonunda ayrı dosyalardaki bölümler çıktıya bir
  anda kopyalanıyor, ~45 MB commit'in sync'i içinde yazılıyordu. `Paced` 4 MiB'da bir
  kendisi sync ediyor. En uzun commit 0,33–0,41 → 0,25–0,28 s (beta 3 0,22–0,23)
  (`linux-paced`, `linux-kept`).
