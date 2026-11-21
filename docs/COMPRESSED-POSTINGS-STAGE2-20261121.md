# Sıkıştırılmış posting (SEG06) — 2. aşama: yazma ve okuma yolları

21 Kasım. Opt-in özellik `experimental-compressed-postings`. Bayrak açıkken
yeni run'lar SEG06 yazıyor; SEG05 ve SEG04 indeksler okunmaya devam ediyor.
Bayrak kapalıyken davranış ve biçim değişmedi.
Önceki aşama: [kodlayıcı](COMPRESSED-POSTINGS-STAGE1-20261121.md).

## İlk sonuç (tek koşu, 50k akışlı ingest)

| | SEG05 | SEG06 |
| --- | ---: | ---: |
| **Disk** | 308,34 MB | **229,50 MB** (−%26) |
| İndeks (`.idx`) | 133,34 MB | **54,51 MB** (−%59) |
| Kaynak (`.fdb`) | 172,17 MB | aynı |
| Toplam / yazma / bakım | 19,49 / 15,43 / 4,06 s | 19,74 / 15,58 / 4,15 s |
| Commit p95 / max | 175 / 292 ms | 176 / 291 ms |
| Tepe private commit | 15,81 MiB | 16,51 MiB |
| Ingest sonrası açılış | 15,4 ms | 9,3 ms |
| `olduğu` ilk 50 | 3,1 ms | 3,6 ms |
| **Nadir AND ilk 50** | 84,1 ms | **172,7 ms** |
| Sorgu sonuçları | 50/17 | aynı |

**Okuma:** tek koşu, ABBA değil. Disk farkı biçimden geliyor ve
deterministik; süre farkları gürültü içerebilir.

**Nadir AND iki kat yavaş.** Sebep:

- SEG05'te 1.024 id'lik sayfa önbelleği "id var mı" sorgularını sayfa
  sayfa önbellekliyor.
- SEG06'da bu önbelleği kapattım. Her sorgu bloğun tablosunu ve bloğu yeniden
  okuyor; çağrı başına iki disk okuması oluyor.
- Çözüm, 3. aşamada çözülmüş blokları önbelleklemek. Varsayılana almadan önce
  gerekli.

Tantivy (16 Kasım kıyası): 137,8 MB. SEG06 ile fark 2,2× → 1,7×. Kalan fark
büyük ölçüde sıkıştırmasız kaynakta.

[Ham sonuç](benchmarks/compressed-postings-stage2-20261121/single-run.jsonl)

## Ek: blok önbelleği

"Id var mı" sorguları için SEG05 sayfa önbelleğinin SEG06 karşılığı.

- Posting başına blok tablosu bir kez okunuyor.
- Çözülmüş 128 id'lik bloklar sorgu boyunca tutuluyor.
- Aynı sorgu başı bayt bütçesi kullanılıyor (en çok 128 KiB), en az
  kullanılan dışarı atılıyor.
- Önbellek, posting'in id sayısının tutmasını kontrol ediyor; tablo ve blok
  okunurken tam doğrulama yapılıyor.

4 kol (ABBA), aynı koşu. Makine bu koşuda yavaştı; kolları kendi aralarında
karşılaştırın.

| | SEG05 | SEG06 + blok önbelleği |
| --- | ---: | ---: |
| Disk | 308,3 MB | **229,5 MB** |
| **Nadir AND ilk 50** | 106,4 / 106,0 ms | **112,8 / 111,9 ms** (+%5) |
| `olduğu` ilk 50 | 3,9 / 4,0 ms | 4,1 / 3,7 ms |
| Toplam ingest | 24,05 / 24,56 s | 24,87 / 24,67 s |
| Yazma | 18,55 / 19,34 s | 19,64 / 19,10 s |
| Bakım | 5,49 / 5,21 s | 5,22 / 5,57 s |
| Commit p95 | 216 / 219 ms | 231 / 233 ms |
| Tepe private commit | 17,81 / 15,59 MiB | 16,92 / 16,89 MiB |
| Sorgu sonuçları | 50/17 | aynı |

- **Nadir AND:** önbelleksiz SEG06'da 2× yavaştı; önbellekle SEG05'in %5
  üstünde.
- **Ingest ve commit p95:** küçük bir artış görünüyor (toplam ~+0,5 s, p95
  ~+14 ms). Kodlama maliyeti olabilir. 4 kol bunu ayırt etmeye yetmiyor;
  8 kollu ölçüm gerekiyor.

**Testler,** geçti / kaldı / ignored:

| Profil | Sonuç |
| --- | --- |
| Bayrak açık | **255 / 0 / 18** |
| Bayrak + sıralama | **271 / 0 / 21** |
| Varsayılan | **249 / 0 / 18** |

Yeni kodlayıcı testi: tablo ve blok okuma bütün id'leri bir kez veriyor;
`block_for` var/yok cevabı listeyle aynı; sırası bozulmuş tablo reddediliyor.
Clippy dört profilde temiz.

[Kontrol koşusu](benchmarks/compressed-postings-stage2-20261121/block-cache-check.jsonl) ·
[Varsayılan yol gerileme kontrolü](benchmarks/compressed-postings-stage2-20261121/regression-check.jsonl)

## Biçim

- **Başlık / footer:** `FDBSEG06` / `FDBEND06`. Dizin SEG05 ile aynı; her
  posting girdisinde `count`'tan sonra bayt uzunluğu (u32) var.
- **Posting:** 128'lik bloklar. Her blok kendi ilk id'sini varint ile taşıyor,
  sonra boşlukları. Birden çok blok varsa listenin sonunda bir tablo var: blok
  başına ilk id ve bayt ofseti. ≤128 id'lik liste düz delta+varint.
- **Akışlı yazım:** yazıcı listenin uzunluğunu bilmeden id akıtabiliyor;
  yalnız tabloyu (ham boyutun 1/64'ü) tutuyor.
- **Mühür:** SWSEAL sürüm 2. Posting uzunluğunu ayrıca saklıyor. Sürüm 1
  mühürler strict açılışa düşüp yeniden yazılıyor.
- **SEG04 JSON dizinleri:** `{offset, count}` biçimi bayt bayt aynı.

[Kodlayıcı](../src/segment/packed_postings.rs) · [Dizin](../src/segment/compact.rs)

## Değişen yollar

| Yol | SEG06 davranışı |
| --- | --- |
| İlk kurulum (`spill`), akışlı commit'in delta kurulumu, merge çıktısı | Akışlı kodlayıcı |
| Merge girdisi | Aynı 64 KiB pencereden sıralı varint çözme; SEG05 ve SEG06 girdiler karışabilir |
| "Id var mı" (`contains`) | Kısa listede tek okuma; uzun listede tablo + tek blok |
| Tam liste, sıralı akış (iki sorgu döngüsü, ilk sayfa cursor'ı) | `Stream`: 4 KiB pencere, liste belleğe alınmıyor |
| Sayfa önbelleği | SEG06'da devre dışı (yavaşlamanın sebebi) |
| Repack | SEG06'yı çözüp SEG05/JSON'a ham yazıyor |

**Doğrulama:** her çözme şunları kontrol ediyor:

- varint;
- kesin artan id;
- slot sınırı;
- blok başları;
- tablo sırası;
- tam uzunluk.

Bozuk bayt `Corrupt` döndürüyor. Merge öncesi tam indeks CRC'si ve okuma
sırasındaki blok kontrolleri (VFY01) değişmedi.

## Testler

- **Paketler,** geçti / kaldı / ignored:
  - bayrak açık: **254 / 0 / 18**
  - bayrak + sıralama: **270 / 0 / 21**
  - varsayılan: **248 / 1 / 18**. Kalan test, aşağıda sağlamlaştırılan mühür
    reclaim testiydi; tek başına 3/3, sonra test paketi 3 kez 7/7 geçti.
- **Yeni testler:** diskten `contains` ve `Stream` eşitliği (1–5.000 id), yanlış
  uzunluk veya sayının reddi, akışlı ve toplu kodlamanın bayt eşitliği.
- **Güncellenen testler:**
  - Biçim magic'ini sabit SEG05 bekleyen testler bayrağa göre bekliyor.
  - Sıkıştırmayla küçülen indeks için blok hasarı testi 9.000 belgeye çıktı.
  - Mühür "bilinmeyen sürüm" testi 99 yazıyor.
  - Mühür reclaim testi `maintain_idle` kullanıyor.
- **Statik kontroller:** `cargo fmt --check`; Clippy `-D warnings` varsayılan,
  bayrak, bayrak + sıralama, `diagnostic-timing` + bayrak ve yalnız strict
  profillerinde geçti.

[Loglar](benchmarks/compressed-postings-stage2-20261121/)

## Sonraki aşamalar

1. **Çözülmüş blok önbelleği.** "Id var mı" sorgularının SEG05 sayfa önbelleği
   hızına dönmesi için. Nadir AND ve 41 sorgu p95 bunu gösterecek.
2. **Ölçüm.** 50k ingest ABBA (disk, yazma, bakım, RAM), 41 sorgu p95 (ilk
   sayfa ve exact), açılış. Sonra varsayılana alma kararı.
3. **Ek testler.** SEG05 → SEG06 karışık run'larla merge ve sonuç eşitliği;
   SEG06 dosyalarında kesme ve bit değişikliği.
