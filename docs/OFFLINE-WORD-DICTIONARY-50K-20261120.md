# Kelime sözlüğü aday yolu — 50k offline sayım

20 Kasım. Motor, biçim ve varsayılanlar değişmedi. Veritabanı açılmadı veya
oluşturulmadı. Mevcut cap200k payload'ın ilk 50.000 belgesi salt okunur tarandı.
Soru: trigram yerine katlanmış metnin boşlukla ayrılmış kelimelerinden kurulan
bir sözlük, aynı AND substring sonucunu gövde doğrulamasız verebilir mi, ve
kaç yanlış adayı ortadan kaldırır.

## Sonuç

- **41/41 sorguda kelime yolu kaba kuvvet taramasıyla birebir aynı belge
  kümesini verdi.** Sayılar 41 sorgu kataloğunun maskesiyle de eşit.
- Trigram ön filtresi uygun 37 sorguda toplam **211.722 aday, 117.583 gerçek
  eşleşme, 94.139 yanlış aday.** 17 sorguda aday sayısı gerçek sonucun en az 5 katı.
- `kendisine çıkacağını`: trigram yolu **2.519 aday** (motorun 29 Ekim sayacıyla
  aynı), gerçek **17**. Kelime yolunda `kendisine` 16 sözlük kelimesi / 2.353
  posting, `çıkacağını` 3 kelime / 64 posting. Kesişim 17. Bu sorguda gövde
  doğrulaması 2.519 belgeden yalnız dönen 17 belgeye iner.
- Kısa terimler (`ve`, `if`, `id`) sözlükte çok kelimeye çarpıyor. `ve` 25.263
  kelime ve 211.474 posting birleştirir. Bu sınıf mevcut yol ve erken çıkışta kalmalı.
- Ham posting sayısı açık bir disk kazancı göstermiyor. Belge trigram posting'i
  27,71 M. Kelime posting'i 11,96 M + sözlük üzerinde trigram posting'i 10,78 M =
  22,74 M (0,82×). Buna 14,15 MB sözlük metni eklenir. Kelimelerin %68'i tek
  belgede geçiyor. Kodlanmış disk boyutu ölçülmedi.

| Sorgu | Gerçek | Trigram adayı | Yanlış aday | Kelime yolu terimleri: sözlük kelimesi / posting |
| --- | ---: | ---: | ---: | --- |
| kendisine çıkacağını | 17 | 2.519 | 2.502 | 16 / 2.353 · 3 / 64 |
| yanıklarda | 4 | 5.013 | 5.009 | 4 / 4 |
| kısım dişli | 110 | 5.452 | 5.342 | 126 / 2.080 · 123 / 1.775 |
| ormanların | 194 | 8.310 | 8.116 | 15 / 238 |
| çalışmalarıyla | 249 | 5.417 | 5.168 | 3 / 250 |
| külliyatı | 27 | 3.180 | 3.153 | 10 / 30 |
| İnternetten hazinem | 1 | 646 | 645 | 3 / 55 · 4 / 5 |
| görenler | 3.379 | 10.852 | 7.473 | 16 / 3.384 |
| olduğu | 14.299 | 16.062 | 1.763 | 191 / 22.349 |
| ve | 47.523 | — | — | 25.263 / 211.474 |

[41 sorgunun tamamı ve terim ayrıntıları](benchmarks/offline-word-dictionary-50k-20261120/counts.jsonl)

## Neden eşdeğer

Sorgu terimi `split_whitespace` ile bölünür, terimde boşluk yoktur. Motorun
trigramları da boşluk içeren pencereleri atlar. Katlama karakter başına eşleme
ve `to_lowercase`. Boşluk karakteri boşluk olarak kalır, boşluk olmayan karakter
boşluğa dönmez. Taramada 100.000 alanın hiçbirinde katlama boşluk sayısını
değiştirmedi. Bu yüzden bir terim katlanmış alanda ancak tek bir kelimenin
içinde geçebilir. "Terim, başlık veya gövdedeki bir kelimenin alt dizisi" ile
"terim alanın alt dizisi" aynı küme. Ölçüm bunu 41 sorguda doğruladı, ispat
değil. Üretimde katlama fonksiyonu değişirse bu eşdeğerlik ayrıca test edilmeli.

## Yöntem ve sınırlar

- Okuyucu PLOADB01 başlığını, kayıt başlığı ve payload CRC'lerini ve sıra
  numarasını kontrol eder. Corpus SHA-256 `881756DA…A7CF12` koşu öncesi ve
  sonrası aynı. Katalog `trwiki-cap200k-20261029-v3-catalog.json`.
- Katlama ve trigram penceresi motorun `index::fold_into` ve `index::grams`
  mantığının kopyası. Motor fonksiyonu crate içi olduğu için doğrudan çağrılmadı.
- Başlık ve gövde ayrı katlanıp bölündü. Kelime posting'i belge başına tekil.
  Trigram aday sayısı belge düzeyinde, iki alanın birleşik trigram kümesiyle.
- Sözlük ve posting'ler bellekte, sıkıştırmasız. Süreler bu aracın tarama
  süresi, motor performansı değil. Sorgu p95, kodlanmış disk, ingest süresi,
  RAM, churn ve 500k ölçülmedi. Sözlük üzerinde substring aramasının maliyeti
  bu araçta tam tarama ile hesaplandı. Üretimde sözlük trigram indeksi gerekir.
  Sözlük trigram adayları gerçek kelime sayısına yakın (örn. 17 / 16).

[Araç kaynağı](benchmarks/offline-word-dictionary-50k-20261120/word-dict-count.rs) ·
[Koşu kimliği ve hash'ler](benchmarks/offline-word-dictionary-50k-20261120/status.json)

## Sonraki adım için öneri

Kelime yolu nadir ve orta seçicilikteki sorgularda yanlış aday sorununu
çözüyor. Yaygın kısa terimlerde mevcut yol korunmalı. Prototip, terim başına
tahmini posting birleştirme maliyetine göre iki yol arasında seçim yapmalı.
Türetilmiş indeks biçimi değişeceği için sürüm ve uyumluluk testi gerekir.
Kaynak `.fdb` biçimi değişmez. İlk motor ölçümü aynı 41 sorgu, 30 ms nadir
kapısı, kodlanmış disk ve ingest süresi ile yapılmalı.
