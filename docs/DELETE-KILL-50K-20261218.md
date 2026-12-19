# Silme sırasında süreç sonlandırma, 50k — 18 Aralık

Soru: yazar süreç silme yaparken öldürülürse onaylanmış iş kaybolur mu,
yarım silme kalır mı, silinen belge geri gelir mi?

**Cevap: 420 öldürmede hiçbiri olmadı.**

## Yöntem

- Yazar ayrı bir süreç. C ABI üzerinden siliyor, ekliyor ve `tick` çağırıyor;
  her çağrının başını ve onayını günlüğe yazıyor.
- Üst süreç, rastgele sayıda çağrıdan sonra bir silme başlayınca 0–16 ms (50k:
  0–66 ms) bekleyip süreci öldürüyor.
- Klasör turlar arasında korunuyor; hasar varsa birikir.
- Yeniden açılışta belge listesi, bütün sorgular (üç eşleşme biçimi, ID ve
  mtime sırası) modelle karşılaştırılıyor. Üç turun ikisinde bakım bitince ve
  bir kez daha açılınca yine; üçüncüsünde sıradaki yazar, öldürmeden kalan
  klasörü bakımsız açıyor.
- Test: `process_kill_during_deletes` (`capi/src/tests.rs`, varsayılan 10 tur,
  `SW_KILL_ROUNDS`). 50k: `delete-kill` (`tools/native_capi`), betik ve loglar
  [benchmarks/delete-kill-50k-20261218/](benchmarks/delete-kill-50k-20261218/).
  DLL `FB2C5B30…` (motor `651764f`).

## Sonuç

| Koşu | Öldürme | Onaylı çağrı | Kesilen silme: tam / hiç | Yanlış |
| --- | ---: | ---: | ---: | ---: |
| Test, 200 belge | 300 | 6.158 | 82 / 88 | 0 |
| 50k ile başlayan (belge medyanı 3.181) | 60 | 900 | 3 / 30 | 0 |
| 50k, bakımdan sonra yeniden doldurulan (medyan 18.607) | 60 | 900 | 8 / 30 | 0 |

- Kalan öldürmeler veriyi değiştirmeyen bir silmeye, eklemeye ya da iki çağrı
  arasına denk geldi.
- İki 50k koşusunun sonunda bütün belgeler geri yazıldı ve `verify` temiz.
- Yeniden doldurulan koşuda açılış medyanı 373 ms (en çok 1,3 s), bakım medyanı
  9,3 s (en çok 25,7 s; makinede başka derlemeler de vardı).

## Yan bulgu: dağınık silmeden sonra alt dize 8–12 ms

Bazı turlarda bakım bittiği hâlde 37 alt dize sorgusu ~30 ms yerine 280–450 ms
sürdü; önek ve kelime normal, sonuçlar doğru.

| Tur | 0.3.2: alt dize ID / mtime | Yeni: alt dize ID / mtime |
| --- | ---: | ---: |
| 17 (hızlı, 50.000 belge) | 34 / 28 ms | 33 / 27 ms |
| 23 (38.782 belge) | 302 / 297 ms | 281 / 305 ms |
| 26 (49.676 belge) | 427 / 440 ms | 432 / 452 ms |
| 29 (40.000 belge) | 311 / 313 ms | 316 / 318 ms |

- İki DLL'de aynı turlarda, aynı büyüklükte: gerileme değil.
- Tekrarda ve yeniden açılışta sürüyor.
- Denenen açıklama: kurulamayan önbellek. Bakımın atladığı koşuların hepsi
  kelimesiz (yalnız silme kaydı) çıktı; bu yüzden neden değil.
- Nedeni bulunmadı. Loglar: `parts-old/`, `parts-new/`.

## Kapsam dışı

Güç kesintisi (süreç öldürmede işletim sistemi önbelleği yaşar), Linux, 50k
üstü.
