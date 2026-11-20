# Motor içi mtime sıralaması — C ABI slotunda 50k ölçüm

20 Kasım. Opt-in `experimental-mtime-order` özelliği (kelime sözlüğünü de
açar). Varsayılan derleme, anahtar biçimi, kaynak `.fdb`, `.idx` ve manifest
değişmedi. Her immutable run için türetilmiş `run-….order.idx` (SWORD001)
eklendi. Tasarım: [sıralama ve disk](RANKING-DISK-DESIGN-20261120.md).

## Sonuç

`siftwake-cabi-disk/realistic` slotu: C ABI ile yazılmış, `frunner/files`,
`hex16(doc_id)` anahtar, 50.000 görünür belge, 30 gerçekçi churn turu, 11 run,
53.820 belge sürümü, 402 MB. Sıcak cache, tek snapshot okuyucu, yazıcı yok.
ABBA: önbelleksiz → sütun + sözlük → sütun + sözlük → önbelleksiz. Önbellekli
kollar 12, önbelleksiz kollar 3 tur. Önbellekli yol için sorgu başına 24,
önbelleksiz yol için 6 zamanlı örnek. p95 en yakın üst sıra.

- **Dört kolda sırasız ilk 50, sıralı ilk 50 ve sıralı ilk 200 özetleri
  birebir aynı.** Önbelleksiz kolda sıralı sayfa tam taramadan, önbellekli
  kolda sütun ve sözlükten geliyor. İki bağımsız yol aynı sırayı verdi.
  Özet; anahtar, sürüm, gövde CRC'si ve toplam türünü kapsar. Her örnekte
  N50'nin N200'ün öneki olduğu ve mtime'ın azaldığı da kontrol edildi.
- **30 ms kapısı:** Sıralı ilk 50 ve ilk 200'de 41 sorgunun 40'ı geçti.
  `kendisine çıkacağını` sıralı ilk 50 p95 **4,44 ms**, ilk 200 **4,06 ms**.
  Tek istisna 2 harfli `zx` (28 eşleşme): sıralı 377,65 ms, sırasız yol da
  99,12 ms.
- **Sırasız yola göre:** Sıralı ilk 50, 41 sorgunun 31'inde bugünkü önbelleksiz
  sırasız ilk sayfadan hızlı. 1,2× üstü yavaş 6 sorgu: `ayrıca`, `birlikte`,
  `millî`, `ikinci`, `joseph` ve `zx`. `zx` dışındakiler en çok 8,88 ms.
- **Yazma tarafı:** Anahtar değişmediği için mtime güncellemesi tek `put`.
  Bu slot zaten bu düzenle 30 churn turundan geçti. Retained diskin 1,3×
  kapısı [C ABI disk raporunda](C-ABI-DISK-50K-20261120.md) ayrıca izleniyor.
- **Disk:** Sütun 11 run için **0,71 MB**. Sözlük **98,92 MB**, slotun
  %24,6'sı. 39 run'lı slotta sözlük 183,98 MB'tı; run sayısı azaldıkça
  tekrar azalıyor.
- **Kurulum:** Sütun 0,38 s, sözlük 15,20 s. Harness sürecinin OS tepe
  private commit'i 175,3 MB.
- **Açılış ve RAM:** Strict open 222–238 ms, kollar arasında aynı aralıkta.
  Açılıştan sonraki ilk sıralı sorgu önbelleksiz 338–344 ms, önbellekli
  35,5–35,9 ms. İlk sorgudan sonra private commit önbelleksiz 7,5–7,7 MiB,
  önbellekli 6,1–6,2 MiB.

| Sorgu | Önbelleksiz sırasız ilk 50 | Önbellekli sırasız ilk 50 | Sıralı ilk 50 | Sıralı ilk 200 |
| --- | ---: | ---: | ---: | ---: |
| kendisine çıkacağını | 85,19 | 4,89 | **4,44** | 4,06 |
| ormanların | 93,61 | 5,13 | 4,78 | 7,58 |
| kısım dişli | 114,98 | 6,94 | 7,02 | 8,93 |
| yanıklarda | 108,82 | 2,42 | 2,32 | 2,17 |
| olduğu | 6,52 | 3,68 | 2,89 | 4,54 |
| arasında | 9,96 | 4,89 | 7,08 | 8,73 |
| birlikte | 3,81 | 4,00 | 8,88 | 10,44 |
| millî | 2,48 | 2,60 | 8,54 | 9,44 |
| ve | 1,35 | 1,28 | 1,38 | 2,78 |
| zx | 99,12 | 99,36 | 377,65 | 391,39 |

p95, ms. [41 sorgunun tamamı](benchmarks/mtime-order-bits-abi-50k-20261120/summary.json) ·
[Ham örnekler](benchmarks/mtime-order-bits-abi-50k-20261120/samples.jsonl) ·
[Kurulum](benchmarks/mtime-order-bits-abi-50k-20261120/prepare.jsonl) ·
[Koşu kimliği ve envanter](benchmarks/mtime-order-bits-abi-50k-20261120/status.json)

## Sözleşme ve API

- `Database::search_recent` ve `Snapshot::search_recent`, ayrıca iptal
  edilebilir sürümleri. Eşleşme ve görünürlük `search_first` ile aynı.
- Sıra `fields.mtime DESC, key ASC`. Tamsayı olmayan veya eksik mtime
  `i64::MIN` sayılır. Offset 0, limit 1–200. Pencere dolarsa `AtLeast(N)`,
  tükenirse `Exact(n)`.
- C ABI v1 değişmedi. ABI v2'de sıralı sayfa ayrı karar.

## Tasarım

- **Sütun dosyası:** Slot başına i64 mtime, ayrıca canlı slotların
  `mtime DESC, slot ASC` sırası. Run içinde slot sırası anahtar sırasıdır.
  Başlık run kimliğine bağlı. Sütunlar ilk sıralı sorguda okunur; CRC, sıra ve
  slot benzersizliği kontrol edilir. Canlı slot sayısı tutmayan dosya bağlanmaz.
- **Run başına iki yol:**
  - Sözlük kesin küme veriyorsa küme tüketilir, mtime sütundan okunur ve
    sıralanır. Gövde okunmaz.
  - Vermiyorsa run'ın mtime sırası gezilir. Her slot silinmişlik, görünürlük
    maskesi ve posting gruplarıyla süzülür, sonra gövdesi doğrulanır. En
    seçici grup bit kümesine çevrilir, böylece reddedilen slotların çoğu
    posting sayfası okumadan elenir.
- **Birleştirme:** Run akışları ve delta satırları bir heap ile birleştirilir.
  N sonuç dolunca durulur. Sütunu olmayan run (legacy kaynak dahil) tüm
  eşleşmelerini tam doğrulamayla sıralar; yavaş ama kesin.
- **Karar:** Sözlük kararı ilk sayfayla aynıdır. Aday üretimi, yoklama ve
  doğrulama aynı handle, sorgu ve limitle aynı seçimi görür.
- **Temizlik ve bozulma:** `order.idx` reclaim listesinde. Kesilen kurulumun
  `.build-…` dosyasını strict open temizler. Başlığı bozuk, bayat veya kısa
  dosya yok sayılır. Sütunu bozuk dosyada sıralı sorgu `Corrupt` döner, yanlış
  sıra dönmez.

[Sütun kaynağı](../src/segment/order.rs) · [Sıralı arama](../src/engine/first.rs)

## Doğrulama

| Kontrol | Sonuç |
| --- | --- |
| Model | 3 tohum, 5 tur (4 run + delta), mtime eski→yeni→eski, eşitlikler, negatif ve eksik/yanlış tipli mtime, silmeler. 11 sorgu × 1/7/50/199/200 limit. Önbelleksiz, yalnız sütun, sütun + sözlük ve snapshot yollarının sıra ve toplamı kaba kuvvet sıralamasıyla aynı. Limit 201 reddedildi. |
| Snapshot | Eski snapshot yazıcının mtime değişikliğinden sonra eski sırayı, yazıcı yeni sırayı verdi. |
| Bozulma | Başlık bozulması, başka run'ın dosyası, yarım dosya: yok sayıldı, sıra doğru. Sütun bozulması: `Corrupt`. Silinip yeniden kurulunca aynı boyut ve sıra. |
| Süreç sonlandırma | Geçici dosya yazıldıktan sonra, rename'den önce süreç öldürüldü. Açılış scratch'i sildi, sütun yoktu, sıra doğruydu. Yeniden kurulum çalıştı. |
| Merge | Compact ve `maintain_idle` sonrası sıra aynı. Sütun sayısı canlı run sayısını aşmadı. |
| Test paketleri | Varsayılan **239 geçti, 0 kaldı, 16 ignored**. Sözlük **245 / 0 / 17**. Sıralama **250 / 0 / 18**. |
| Araçlar | `cargo fmt --check` ve üç profilde `cargo clippy --all-targets -- -D warnings` geçti. |

[Test kaynağı](../tests/mtime_order.rs) ·
[Varsayılan](benchmarks/mtime-order-bits-abi-50k-20261120/tests-default.log) ·
[Sözlük](benchmarks/mtime-order-bits-abi-50k-20261120/tests-word.log) ·
[Sıralama](benchmarks/mtime-order-bits-abi-50k-20261120/tests-order.log)

## Ölçüm sınırları

- Slot dosyalarına yalnız okumak için erişildi. Önbellekler önbelleksiz
  kollarda yeniden adlandırılarak gizlendi, sonunda silindi. Slotun 40 dosyalık
  ad, boyut ve SHA-256 envanteri başlangıçla aynı.
- Corpus, sorgu kataloğu ve yeni DB üretilmedi. Harness release, ThinLTO,
  CGU1, sıralama özelliği açık. İkili SHA status'ta.
- Bit kümesi öncesi aynı düzenle bir koşu daha yapıldı: sonuç özetleri aynı,
  sıralı ilk 50 her sorguda biraz daha yavaştı.
  [Önceki koşu](benchmarks/mtime-order-abi-50k-20261120/summary.json)
- mtime değerleri C ABI disk koşusunun sentetik dağılımı, gerçek dosya
  metadata'sı değil. Gün içi alaka puanı, 4R kapısı, yazıcıyla eşzamanlı
  yük, gerçek soğuk cache, 500k ve flush/merge sırasında sütun üretimi
  ölçülmedi.
- RAM değerleri harness sürecinin Windows private commit sayacıdır.

## Sonraki adımlar

1. **Kısa terim.** `zx` gibi trigramsız terimler hem sırasız hem sıralı yolda
   yavaş. Sözlükte kısa terim araması ayrı ölçülmeli.
2. **Yazma yolu.** Sütun ve sözlüğü flush/merge sırasında üret. Merge çıktısında
   tek sözlük, disk payını küçültür.
3. **Disk.** Temiz yerleşimde `.idx` bileşenlerini ve sözlük boyutunu ayrı ölç.
   Belge trigram posting'lerinin kaldırılması ayrı karar.
4. **ABI v2.** Sıralı sayfa ve gerçek sıra.
