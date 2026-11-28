# Prefix sorgu dökümü: Siftwake ve Tantivy farkı nereden geliyor — 28 Kasım

[Büyük belge kıyasında](LARGE-COMPARISON-50K-20261128.md) Tantivy Prefix ve
Word aramada ~2 kat öndeydi. Bu ölçüm farkın hangi aşamadan geldiğini, motoru
değiştirmeden, sorgu ayarlarını değiştirerek ayırıyor. Loglar:
[query-breakdown-20261128](benchmarks/query-breakdown-20261128/).

## Sonuç

**Fark belge okumadan ve sayfa boyutundan gelmiyor. Siftwake her sorguda, tek
bir sonuç istense bile, eşleşen belge sayısıyla büyüyen sabit bir iş yapıyor.**

Prefix, medyan ms, 40 tekrar (Siftwake: iki ölçümün ilki; ikincisi ±0,1 ms):

| Sorgu | Eşleşme | Siftwake ilk sayfa, limit 1, yalnız anahtar | Tantivy aynı | Siftwake tam sayım, 50 tam belge | Tantivy aynı |
| --- | ---: | ---: | ---: | ---: | ---: |
| furlong | 4 | 0,12 | 0,02 | 0,17 | 0,06 |
| joseph | 1.027 | 0,71 | 0,03 | 1,36 | 0,76 |
| sanat | 6.157 | 1,67 | 0,16 | 2,19 | 1,35 |
| olduğu | 14.255 | 1,62 | 0,09 | 2,25 | 1,51 |
| büyük | 15.293 | 1,85 | 0,24 | 2,77 | 1,90 |
| ilçesine köyleri | 1.313 | 1,82 | 0,06 | 2,26 | 0,43 |
| kısım dişli | 16 | 2,07 | 0,08 | 2,27 | 0,53 |
| kendisine çıkacağını | 17 | 2,15 | 0,04 | 2,49 | 0,53 |
| id | 9.260 | 3,49 | 0,41 | 3,91 | 1,58 |
| ve | 45.914 | **0,56** | 1,98 | 9,77 | 3,72 |

- **Tek sonuç bile ~0,7–2,2 ms.** Tantivy aynı işi 0,03–0,4 ms'de yapıyor.
  Siftwake'te limit 1 ile 50 arasında ve ilk sayfa ile tam sayım arasında
  fark çok küçük; yani iş, sayfa dolduğunda durmuyor. Tantivy posting
  listelerini tembel yürüyor ve sayfa dolunca duruyor.
- **Maliyet, terimin eşleştiği belge sayısıyla büyüyor:** furlong (4 belge)
  0,12 ms, joseph (1.027) 0,71 ms, büyük (15.293) 1,85 ms. İki kelimeli
  sorgularda sonuç az olsa da (16–17) her terim tek başına binlerce belgeye
  uyduğu için ~2 ms.
- **Belge okumada Siftwake daha hızlı:** 50 tam belge Siftwake'te +0,4–0,7 ms,
  Tantivy'de +1,0–1,5 ms (sıkıştırılmış doküman deposu).
- **Çok sık kelimede tam sayım:** "ve" (45.914 belge) 9,3'e karşı 3,0 ms;
  eşleşme başına ~200'e karşı ~65 ns. İlk sayfada ise Siftwake önde
  (0,56'ya karşı 1,98 ms): çok yaygın terimde ilk sayfa belge kontrolüyle
  erken duruyor.
- **Run sayısı ölçülemedi:** sınırlı merge 3 run'da durdu; birleştirmeden
  sonraki ölçüm aynı (±0,1 ms).

## Aşama ölçümü ve düzeltme (aynı gün)

Geçici aşama sayaçlarıyla (ölçümden sonra silindi,
[loglar](benchmarks/query-breakdown-20261128/batched-reads/)) asıl maliyet
bulundu: **sözlük dosyasındaki küçük konumsal okumalar.** Sorgu başına
500–1.300 okuma çağrısı, her biri ~2,3 µs; sürenin %70–85'i. Kesişim
(≤ 0,02 ms) ve `word_matches` kontrolü (≤ 0,15 ms, "ve" hariç) önemsiz. Yani
"tembel kesişim" ve "trigram kontrolünü atlamak" asıl kaldıraç değildi.

Okumaların kaynağı:
- Önek aralığında olmayan, terimi kelime içinde başlatan tokenlar
  ("(büyük", "en-büyük"): her biri 2 okuma (sınır + kayıt). Sözlüğe dağınık.
- Önek aralığı ikili araması: her adım 2 okuma.

Değişiklik (`src/segment/words.rs`, format aynı):
- Yakın dağınık tokenlar tek ofset okuması ve tek kayıt okumasını paylaşıyor
  (id aralığı ≤ 1024, kayıt boşluğu ≤ 4 KiB).
- Önek araması ≤ 1024 token kalınca 32 KiB'lık pencerelerle bellekte
  bitiyor; aralığın sonu pencere + dörtnala yoklamayla bulunuyor.
- Okuma sayısı sorgu başına 140–550'ye indi.

Eski (`d8bd499`) ve yeni ikili dönüşümlü, aynı DB, 30 tekrar, iki turun
medyan ortalaması; bütün varyantlarda toplam ve hit sayısı aynı:

| Sorgu | İlk sayfa, limit 1, anahtar | Tam sayım, 50 tam belge |
| --- | ---: | ---: |
| furlong | 0,11 → 0,12 | 0,15 → 0,15 |
| joseph | 0,74 → 0,57 | 1,33 → 1,29 |
| sanat | 1,80 → 1,32 | 2,40 → 2,05 |
| olduğu | 1,65 → 1,12 | 2,42 → 1,92 |
| büyük | 1,93 → 1,31 | 2,87 → 2,10 |
| ilçesine köyleri | 1,92 → 0,88 | 2,40 → 1,35 |
| kısım dişli | 2,14 → 1,19 | 2,34 → 1,42 |
| kendisine çıkacağını | 2,25 → 1,25 | 2,66 → 1,54 |
| id | 3,55 → 2,19 | 4,22 → 2,78 |
| ve | 0,57 → 0,51 | 10,05 → 7,23 |

Varyant başına %20–55 hızlanma (furlong ve "ve" ilk sayfa aynı);
ilk sayfa + 50 tam belge medyan toplamı 53,2 → 38,2 ms. Tantivy hâlâ önde
(limit 1 anahtar 0,02–0,4 ms): kalan 140–550 okuma sistem çağrısı, Tantivy
mmap kullanıyor.

Denenip geri alınan: 3+ harfli terimlerde iki harfli "kelime içi başlangıç"
listesiyle aday eleme. Dağınık tokenların çoğu gerçek kelime içi başlangıç
çıktı; ek okumalar kazancı yedi (büyük 1,39 → 1,80 ms).

Kalan seçenekler (kullanıcı kararı): sözlüğü boşluk tokenları yerine
kelime (harf/rakam dizisi) üzerine kurmak — dağınık tokenlar tamamen kalkar,
yeni sözlük sürümü ister; ya da sözlük için sınırlı blok önbelleği / mmap
(RAM ve Windows'ta eşlenmiş dosya silme kısıtı).

Sınırlar: sıcak cache, tek süreç, Prefix modu, yalnız probe sorguları;
50k gerilemesi (büyük belge kıyası) yeniden koşulmadı.

## Koddaki karşılığı (okuma, ölçülmedi)

`segment.rs` `word_filter` her kapsanan terim için sözlükten **bütün slot
listesini** (`term_slots`) çıkarıp kesiştiriyor. Ardından `word_matches` her
slot için trigram posting gruplarında üyelik kontrolü yapıyor. İkisi de
sayfa boyutundan bağımsız; yukarıdaki "eşleşme sayısıyla büyüyen sabit iş"
ile örtüşüyor. Tek eligible terimli ilk sayfa sözlüğü yalnız az aday kalınca
kullanıyor (`fits_first_page`); "ve" bu yüzden ilk sayfada hızlı.

## Yapılacaklar (ilk öneri; aşama ölçümü bunları düzeltti, yukarıya bak)

1. **Tembel kesişim:** sözlük slot listelerini sırayla yürüyüp sayfa dolunca
   durmak; tam sayımda yalnız sayım. Beklenen etki: tek sonuçluk sorgularda
   ~2 ms'den Tantivy düzeyine yakın, ilk sayfa medyan toplamında en büyük kalem.
2. **Sözlükle kapsanan terimlerde trigram üyelik kontrolünü atlamak**
   (gerekmiyorsa): iki kelimeli sorgularda doğrudan kazanç.
3. **Sayım hızı:** sık terimlerde slot başına maliyeti düşürmek ("ve").

Her biri arama yolu değişikliği; paths testi ve 50k gerilemesiyle ölçülür.

## Yöntem ve sınırlar

- Motor `d8bd499`; araç `tools/native_tantivy` `probe` modu. Aynı corpus ve
  50k seed (SHA `881756DA…CF12`), Prefix modu.
- Sıra: Siftwake → Tantivy → Siftwake → Siftwake (merge denemesi sonrası).
  Siftwake ölçümleri arasında fark ±0,1 ms.
- Sıcak cache; tek süreç; her varyant 1 ısınma + 40 çağrı, medyan.
- Sonuçların doğruluğu bu turda ayrıca kontrol edilmedi; aynı seed ve aynı
  sorgular büyük belge kıyasında bağımsız modelle doğrulanmıştı. Probe her
  tekrarda ilk çağrıyla aynı toplam ve hit sayısını doğruluyor.
- Aşama süreleri doğrudan ölçülmedi (eski aşama sayaçları kod temizliğinde
  silindi); döküm varyasyonlardan çıkarıldı.
