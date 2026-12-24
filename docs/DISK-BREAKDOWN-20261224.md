# Disk dökümü — 24 Aralık 2026 (0.4.0-beta.2 hazırlığı)

Yalnız ölçüm; motor değişmedi. Araç ve çıktı:
[disk-breakdown-20261224](benchmarks/disk-breakdown-20261224/result.txt).

- **1 milyon:** yapay belge, ~1.000 bayt, beta 1 kodu, bakım sonrası, 15 run.
  Tantivy aynı belgelerle, 1 parça.
- **50 bin:** gerçek Vikipedi, PC'deki 0.3.6 veritabanı, 2 run (beta 1 buna
  yaklaşık %5 ekler). Tantivy aynı PC'deki dizin.
- İç dökümler birer run'dan (88.000 ve 23.500 kayıt); toplamlar bunlardan
  ölçeklendi. "Olası" sütunu **hesap**, yazılmış kod değil.

## Nereye gidiyor (MB)

| Dosya | Ne | 1M bugün | 1M olası | 50k bugün | 50k olası |
| --- | --- | ---: | ---: | ---: | ---: |
| `.fdb` | belgeler (asıl veri) | 659,0 | 659 | 87,1 | 87 |
| `.idx` | alan terimleri + kayıt tablosu | 308,8 | ~65 | 2,5 | ~0,7 |
| `words.idx` | kelimeler, listeler, sayılar | 247,8 | ~220 | 29,9 | ~27 |
| `grams.idx` | alt dize araması | 135,3 | ~68 | 11,9 | ~6,5 |
| `records04.idx` | kayıt sayfaları | 44,8 | ~15 | 2,2 | ~0,6 |
| `order`, `seal`, `vfy` | tarih sırası, mühür | 16,7 | 17 | 0,7 | 0,7 |
| **Toplam** | | **1.412** | **~1.043** | **134** | **~123** |
| Tantivy | | 1.035 | | 123 | |

Tantivy'nin belge deposu 1 milyonda 663 MB, bizim `.fdb` 659: **fark
belgelerde değil, bütünüyle arama dosyalarında.** Tantivy'nin dizininde alt
dize araması yok; 1 milyonluk dizininde kelime konumları da var (145 MB).

## Dört değişiklik (hepsi türetilmiş dosyada)

1. **`.idx`: ortak baş bir kez yazılsın** (~−244 MB). 88.000 kayıtlı run'da
   349.748 terim var, terim başına ~56 B: kapsam, koleksiyon ve alan adı her
   terimde yeniden yazılıyor. `size`, `owner`, `mtime` değerlerinin çoğu tek
   belgede. 16'lık bloklarda önek paylaşımı ve tek belgelik listenin satır içine
   yazılması: terimler 21,3 → 4,3 MB, kayıt tablosu 5,1 → 1,2 MB (run başına).
2. **`grams.idx`: kelime yerine 16'lık kelime bloğu** (~−67 MB). Listeler
   11,45 → 5,60 MB (gerçek metinde 4,12 → 1,47). Bedeli: aday blokta 16 kelime
   açılıp bakılır; **alt dize hızı ölçülmeden kabul edilmez**. 8'lik blok ara yol
   (6,38 / 1,80).
3. **`records04.idx`: anahtarlarda önek paylaşımı** (~−30 MB). `.idx`'teki kayıt
   tablosunun kopyası; sayfa içi önek paylaşımı 1. maddenin hesabından alındı,
   bu dosyada ayrıca denenmedi.
4. **`words.idx` listeleri: 128'lik paketleme** (~−28 MB). Tek belgelik
   kelimede adet yazılmaz, uzun listede bit paketi veya bit kümesi: 8,92 → 6,46
   MB (gerçekte 8,14 → 6,86).

Alanı az olan gerçek metinde 1. maddenin kazancı küçük (2,5 → 0,7 MB); büyük
kazanç, belge başına çok alanı olan verilerde.

## Asıl veri (`.fdb`)

Çerçeve ve sözlük payı run başına 0,5 MB; kazanç yalnız daha güçlü
sıkıştırmada. Gerçek metinde deflate (32 KiB sözlük) ham boyutun %44 / %37'si
(düzey 1 / 6), ama 50 belge açmak 1,4 ms (Python zlib). İlk sayfamız gerçek
metinde ~0,5 ms; bu değişiklik aramayı birkaç kat yavaşlatırdı. **Öneri:
dokunma.**

## Sınırsız tek commit

Manifest zaten run listesi tutuyor ve tek seferde yayımlanıyor; büyük commit
WAL yazmıyor. Commit'i birkaç run'a bölüp tek manifestle yayımlamak asıl veri
biçimi istemiyor gibi görünüyor. **Kodda denenmedi:** aynı sıra numaralı run'lar,
commit içinde aynı anahtarın iki kez gelmesi ve kesilme davranışı beta 2'nin ilk
denemesinde bakılacak.

## Sonuç

Tantivy düzeyine inmek için asıl veriye dokunmak gerekmiyor. 0.3.6 ve beta 1
veritabanları açılır, arama dosyaları yeniden kurulur; `.idx` motorun açılışta
istediği dosya olduğundan yeniden kurma süresi ölçülecek.

## Ölçülmeyenler

Arama, açılış ve yükleme hızına etki; bellek; soğuk cache; `words.idx` sayı
bölümünün (48,8 MB) küçülmesi; run sayısını azaltmanın etkisi.
