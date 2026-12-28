# Kısa belgeyi küçültme (28 Aralık)

## Motorda sonuç

Yayındaki 0.4.0 ile yeni kod; Linux, 4 çekirdek, gerçek Vikipedi metni, tek
okuyucu, sıcak önbellek, her sorgunun üç turluk ortancasının dağılımı. "Kısa": 1
milyon parça (~311 bayt); "uzun": 50.000 tam makale. İkisi de `merge_all` sonrası.

| | 0.4.0 | Yeni |
| --- | ---: | ---: |
| Kısa, toplam disk | 416 MB | **306 MB** |
| Kısa, belgelerin payı | 285 MB | 176 MB |
| Uzun, toplam disk | 123 MB | 114 MB |
| Kısa, yükleme (1.000'lik commit) + birleştirme | 39,4 s | 39,3–40,2 s |
| Kısa, kelime araması, 10 belge getirerek | 0,042 ms | 0,049 ms |
| Kısa, kelime araması, yalnız numara | 0,031 ms | 0,031 ms |
| Kısa, kelime içi arama, belgeyle | 0,328 ms | 0,335 ms |
| Uzun, kelime araması, belgeyle | 0,062 ms | 0,072 ms |
| Uzun, kelime araması, yalnız numara | 0,018 ms | 0,018 ms |
| Uzun, kelime içi arama, belgeyle | 0,273 ms | 0,291 ms |

- Bütün sorgularda iki sürüm aynı belgeleri aynı sırayla döndürdü.
- Birleştirmenin bellek tepesi: kısa 210 → 212–219 MB, uzun 60 → 77 MB
  (`maxrss`, eşlenmiş dosyalar dahil).
- Tantivy aynı parçalarda 270 MB, belge anahtarıyla 291 (bugün yeniden ölçülmedi).
- **zstd sınırı.** Her belgeyi zstd ile yazmak uzun belgede diski 98 MB yaptı ama
  belge getiren aramaları yavaşlattı (kelime içi 0,274 → 0,464 ms). Bu yüzden
  2.048 bayta kadar zstd, üstünde aynı sözlükle LZ4. Denenen sınırlar: 4.096 →
  110 MB, 2.048 → 114, 1.024 → 117. 1 milyon kısa belge 4.096 sınırıyla ölçüldü;
  parçalar 2.048'in altında olduğu için sonuç 2.048'de de geçerli olmalı.
- Ölçülmedi: soğuk önbellek, eşzamanlı okuyucular (standart paketin işi).
- Betikler ve kayıtlar: `engine/` (`run` sınırsız zstd, `runb` sınırlar).

## Motor dışındaki ilk deneme

`bench.rs` yalnız belge kayıtlarını bellekte sıkıştırıp ölçer.
300.000 gerçek Vikipedi parçası (başlık + metin ortalama 311 bayt), Windows PC,
tek iş parçacığı, tek koşu, veri bellekte. Belge başına bayt; okuma rastgele
tek belge (yalnız açma, disk yok). Kelime ve diğer dizinler (~131 MB) dahil değil.

| Yol | Bayt | Karışık sırada | Okuma µs | Yazma µs |
| --- | ---: | ---: | ---: | ---: |
| Bugün | 283,9 | 284,0 | 0,56 | 4,8 |
| Sözlüğü 64 KB'a doldurmak (biçim aynı) | 264,5 | 265,0 | 0,59 | 4,1 |
| + küçük kayıt başlığı, LZ4 | 213,8 | 214,1 | 0,55 | 3,8 |
| Küçük başlık, 16 KB blok, LZ4 | 198,8 | 238,3 | 7,2 | 0,9 |
| Küçük başlık, belge tek başına, zstd 3, 64 KB sözlük | 170,0 | 169,8 | 1,07 | 2,6 |
| Küçük başlık, 16 KB blok, zstd 3 | 139,7 | 169,6 | 21 | 1,6 |

- Bugünkü satır motorun gerçek dosyasına uyuyor (1 milyonda 285,3 MB).
- Bloklamak şart değil. İki büyük israf: belge başına sabit boylu başlık (44
  bayt, 7 konum numarası) ve kısa belgelerde 64 KB yerine ~21 KB dolan sözlük.
- "Karışık sırada": aynı makalenin parçaları yan yana değil. Bloklar o
  yakınlıktan yararlanıyor; tek tek sıkıştırma etkilenmiyor.
- Toplam tahmini, 1 milyon belge (hesap, motorda ölçülmedi): 416 → ~396 (yalnız
  sözlük), ~345 (+ başlık), ~300 MB (+ zstd). Tantivy 270, anahtarla 291.
- ~2.000 baytlık parçada (`2000-bytes.txt`): bugün 1.157, küçük başlık 1.102,
  zstd 803 bayt; okuma 2,0 / 2,1 / 4,3 µs.
- C ABI'nin kaydı (`c-abi.txt`): 296,4 → 222,7 (LZ4), 181,5 (zstd).
- zstd denemesi C kütüphanesini kullandı; motorda yeni bir bağımlılık.
