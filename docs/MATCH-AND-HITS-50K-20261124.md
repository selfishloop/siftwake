# Eşleşme biçimi ve metinsiz sonuç — testler ve 50k ölçümü

24 Kasım. Plan: [MATCH-AND-HITS-PLAN-20261124.md](MATCH-AND-HITS-PLAN-20261124.md).

## Sonuç

- **Eşleşme biçimi:** `q.matching` alanı geldi (`Prefix` varsayılan, `Word`,
  `Substring`).
- **Sonuç içeriği:** `q.hits` alanı geldi (`Full` varsayılan, `Keys`).
- **Sonuç tipi:** sonuçlar `Hit { key, version, document: Option<Document> }`
  oldu.
- **C ABI:** içeride `Substring` + `Keys` kullanıyor; C imzaları ve davranışı
  değişmedi.

**Normal 50k**, 8 kol, `b73db2a` ile. 41 ilk sayfa sorgusunun p95 toplamı
(4 kol medyanı):

| | p95 toplamı | En yavaş sorgu | Okuma tepe RAM |
| --- | ---: | ---: | ---: |
| Önce (`b73db2a`), alt dize + tam metin | 161,2 ms | 87,2 ms | 17,77 MiB |
| **Sonra, `Substring` + `Full`** (eski davranış) | **157,9 ms** (0,979) | 84,3 ms | 17,79 MiB |
| Sonra, `Prefix` + `Full` (yeni varsayılan) | 176,6 ms | 85,0 ms | 17,76 MiB |
| Sonra, `Prefix` + `Keys` | 155,7 ms | 86,6 ms | 17,79 MiB |

- **Gerileme yok:** eski davranış %5 içinde ve sayfalar eskisiyle bayt bayt
  aynı. Ingest de eşit: 19,4'e karşı 19,9 s, tepe RAM 19,3'e karşı 18,8 MiB.
- **`Prefix` + `Full`'ün %12 fazlası** sözlüğün kapsamadığı birkaç terimden
  geliyor; asıl fark iki harfli terimlerde ("if" 1,8 → 9,1 ms, "id" 1,2 →
  4,5 ms). Bu terimlerde kelime sınırı kontrolü için eşleşen belgelerin
  metni katlanıyor.
- **`Keys` ve `Full` aynı sayfaları veriyor.** Her biçimde anahtarlar ve
  sürümler aynı.

**En kötü durum:** 50k'nın üstüne 2, 8 ve 32 MiB'lık belgeler anahtar
sırasında en öne eklendi; 2 kol medyanı.

| | p95 toplamı | Okuma tepe RAM |
| --- | ---: | ---: |
| `Substring` + `Full` (önceki davranış) | 1.348,8 ms | 115,9 MiB |
| **`Substring` + `Keys`** | **427,1 ms** | **48,6 MiB** |
| `Prefix` + `Full` | 1.416,0 ms | 116,2 MiB |
| **`Prefix` + `Keys`** | **457,6 ms** | **49,1 MiB** |
| Normal 50k (karşılaştırma için) | 155–177 ms | 17,8 MiB |

- **`Hits::Keys` sorgu süresini 3,2 kat, RAM'i 2,4 kat düşürüyor.** Ana
  maliyet, sonuç sayfasına büyük belgelerin tam metninin okunmasıydı;
  ortadan kalktı.
- **Kalan fark** (yaklaşık 270 ms ve 31 MiB) sözlüğün kapsamadığı terimlerden
  geliyor ("if", "ölümü", "büyük", "zx"). Bu terimlerde aday büyük belge
  doğrulama için tamamen okunuyor. Bu, plandaki adım 3'ün (akıtarak
  doğrulama) hedefi; adım 3 bu işte yapılmadı (aşağıda).

[Özet](benchmarks/match-hits-20261124/summary.txt) ·
[Ham veriler](benchmarks/match-hits-20261124/) ·
[Koşu](benchmarks/match-hits-20261124/run.ps1)

## Uygulama sırasında bulunanlar

- **İlk ölçümde `Prefix` 2,3 kat yavaştı:** 388'e karşı 169 ms; "zx" sorgusu
  89 → 280 ms. Nedeni şuydu: kelime sınırı yolu her aday belgede metnin
  tamamını katlıyordu, alt dize yolunun hızlı negatif kontrollerini
  atlıyordu. Düzeltmeden sonra:
  - `Prefix` ve `Word` önce aynı alt dize kontrolünden geçiyor; alt dize
    bile yoksa belge hemen eleniyor;
  - sınır kontrolü yalnız alt dizenin bulunduğu belgelerde, parça parça
    katlanarak ve erken çıkışla yapılıyor.

  İlk koşunun verileri
  [first-run/](benchmarks/match-hits-20261124/first-run/) altında. O koşuda
  eski sürümün kolları bir PowerShell dizi hatası yüzünden "old/s+u"
  etiketiyle yazılmış, ama yine alt dize + tam metinle çalışmıştı.
- **Kapsam kısayolları yalnız alt dizeyi kanıtlıyor.** Trigram kapsamı,
  kısa terim kapsamı ve WAL katmanının üyelik filtresi "terim metinde var"
  bilgisini kesin veriyor, kelime sınırını vermiyor.
  - Bunlar artık yalnız `Substring`'de doğrulamayı atlatıyor.
  - Sözlükte ise kelime metni üzerinde sınır kontrolü yapılıyor; bu yüzden
    sözlüğün kapsadığı terimler her biçimde doğrulamasız ve kesin.

## Planda olup yapılmayanlar

1. **Akıtarak doğrulama (adım 3).** Belgenin tamamını belleğe okumadan,
   bloklarla okuyup erken durmak.
   - Kalan en kötü durum farkının nedeni bu.
   - Yapılmamasının nedeni: payload düzeninde metnin yerini bulup kayıt
     sağlama toplamı olmadan kısmi okuma gerekiyor. Bütünlük gerekçesi
     ayrıca gözden geçirilmeli.
2. **İki harfli `Prefix` / `Word` terimleri için sözlükte önek aralığı.**
   Sözlük kelimeleri yalnız boşluktan bölüyor. "(ve" gibi noktalamayla
   başlayan kelimeler önek aralığında çıkmıyor. Kesin sonuç için sözlük
   biçimi değişikliği (SWWRD003) ya da ek doğrulama gerekiyor; ikisi de plan
   gerektiriyor.
3. **64 kelime eşiğinin `Prefix` / `Word` için değiştirilmesi.** Sınır
   kontrolü aday kelime sayısını azaltıyor; eşiği yükseltmek kalan farkın
   bir kısmını kapatabilir, ölçülmedi.

## Testler

| Profil (`-p … --no-fail-fast`) | Geçti / kaldı / ignored |
| --- | --- |
| Varsayılan | **306 / 0 / 24** |
| `bounded-engine` + `sealed-open` | **269 / 0 / 19** |
| Aynısı + SEG06 + sözlük | **287 / 0 / 20** |
| `--no-default-features` | **125 / 0 / 5** |
| C ABI | **8 / 0 / 1** |

**Statik kontroller:**

- `cargo fmt --check`.
- Clippy `-D warnings`: dört profil, workspace ve `tools/native_tantivy`.
- `tools/native_sqlite`: `cargo check --bins`.

**Yeni testler:** [tests/matching.rs](../tests/matching.rs)

- **Kaba kuvvet modeli:** her biçim × 16 sorgu.
  - Türkçe katlama, noktalama, kesme işareti, rakam, iki harfli terim, çok
    terimli sorgular.
  - Sözlüklü ve sözlüksüz; delta, run + delta, merge, yeniden açılış.
  - İlk sayfa, tam sayım, alana göre sıralama ve anlık görüntü.
- **`Keys`:** `Full` ile aynı anahtar ve sürüm, belge yok.
- **Kelime sınırları:**
  - "Ankara'nın" içinde "ankara" bulunuyor;
  - "(kartal)" içinde "kartal" bulunuyor;
  - "rapor2024" içinde "2024" `Prefix`'te bulunmuyor, `Substring`'de
    bulunuyor.
- **Belge okunmadığının kanıtı:** run'daki bir belgenin baytı bozuluyor.
  `Keys` araması başarılı oluyor, `Full` araması bozukluğu raporluyor.
- **Blok sınırları:** 4.096 ve 8.192 baytlık sınırların çevresinde 0–11
  bayt kaydırılmış altı yazım; üç biçimde de modelle aynı sonuç.

**Değişen testler:** kaba kuvvet modeli alt dize olan 12 test ve yedi test
dosyası `Match::Substring` ile çalışıyor; kapsadıkları yol değişmedi. Eski
ölçüm örnekleri ve `tools/bench_support` da `Substring` kullanıyor, çünkü
oracle'ları alt dize mantığıyla çalışıyor.

## Yöntem ve sınırlar

- **Kod:** `b73db2a` üzerine commit'lenmemiş değişiklikler. Eski sürüm
  `git archive b73db2a`, kendi `churn.rs`'iyle.
- **Corpus:** aynı 50k payload. Büyük belgeler bellekte birleştirildi;
  diske corpus yazılmadı.
- **Çalışma alanı:** geçici `fdb-ingest-tmp`; her koldan sonra silindi.
  Her okuma biçimi ayrı bir süreçte koştu.
- **Önbellek durumu:** OS önbelleği sıcak.
- **RAM:** Windows private commit.
- **Ölçülmedi:**
  - `Word` biçimi;
  - tam sayım ve alana göre sıralı yolun yeni biçimlerle hızı (yalnız
    testlerde doğrulandı);
  - churn ve eşzamanlı yük.
