# Commit sözlüğü (1. adım), 50k — 29 Kasım

Loglar: [commit-dictionary-20261129](benchmarks/commit-dictionary-20261129/).
Kod commit edilmedi (çalışma ağacı, `771fcc3` üzerinde).

## Ne değişti

- **SWWRD004:** başlıkta "gram listeleri var" bayrağı. Gram listesiz bir
  sözlükte alt dize ve tek karakterli terimler trigram yolunda kalıyor;
  önek ve kelime aramaları sözlükten. Eski sürüm dosyaları yok sayılıp
  yeniden kuruluyor.
- **Commit, `flush` ve hafif WAL flush'ı** run'ın kelime kayıtlarını
  (gram listesiz) bellekten yazıyor: belge başına farklı kelimeler sınırlı
  sıralayıcıya, 1 MiB dolunca sıralı parça geçici dosyaya. Bu bellek
  commit'in indeks bütçesine sayılmıyor; commit sınırları değişmedi.
- **Merge** girdi sözlüklerini kelime sırasıyla birleştiriyor, slotları merge
  eşlemesiyle çeviriyor; belge okunmuyor, yeniden tokenlama yok.
- **Kurucu** kayıt/gram/birleştirme aşamalarını sıralı bir kelime akışından
  yazıyor; belgelerden kurulan sözlük önceki çıktıyla bayt bayt aynı.
- `Options::derived_indexes = false` sözlüğü tamamen kapatıyor (yalnız
  trigram yolu).
- Trigram hâlâ yazılıyor (2. adımda kalkacak).

## Sonuç

**Bu adım tek başına yazmayı yavaşlatıyor; beklenen.** Sözlük artık commit'te
kuruluyor, trigram da duruyor. Kazanç 2. adımda (trigram'ı commit'ten
çıkarmak) gelecek.

| | Önce (`771fcc3`) | Sonra | Fark |
| --- | ---: | ---: | ---: |
| Yükleme + bakım + türetilmiş | 20,96 / 20,45 s | 25,23 / 24,68 s | +4,3 s |
| Ön plan yazma | 13,90 / 13,48 s | 20,86 / 20,54 s | +7,0 s |
| Bakım | 3,78 / 3,62 s | 4,19 / 3,98 s | +0,4 s |
| Türetilmiş (sözlük + sıralama) | 3,28 / 3,35 s | 0,18 / 0,16 s | −3,1 s |
| Commit p50 / p95 | 135–138 / 155–161 ms | 204–211 / 236–239 ms | +70 ms |
| Süreç CPU | 33,1 / 32,7 s | 33,9 / 33,8 s | aynı |
| Tepe private commit | 18,4–18,6 MiB | 19,2 MiB | +0,7 MiB |
| Disk | 270,5 MB | 256,3 MB | −14,2 MB |
| `words.idx` (3 run) | 47,6 MB | 33,4 MB (gram listesiz) | |

Arama (41 sorgu, ilk sayfa + 50 / tam sayım + 50, medyanların toplamı, ms):

| | Önce | Sonra |
| --- | ---: | ---: |
| Önek | 21,7 / 24,8 — 21,5 / 24,4 | 21,7 / 24,2 — 21,9 / 24,6 |
| Kelime | 17,6 / 18,5 — 17,4 / 18,3 | 18,1 / 18,4 — 17,4 / 18,4 |

- Arama aynı; bütün sayfalar bağımsız modelle aynı (2 tur × 2 mod × 82).
- Commit başına sözlük ~70 ms: prototipteki toplama + yazma (~65 ms) ile
  aynı düzeyde. Dosya ayrıca fsync + rename + dizin fsync'i yapıyor; ölçülmedi.
- Toplam CPU değişmedi: bakımdaki sözlük işi commit'e taşındı.
- Gram listeleri bu adımda kurulmuyor: alt dize aramaları trigram yolunda.

## Testler

- Yeni: commit, `flush` (hafif WAL) ve merge'den çıkan her run'ın sözlüğü,
  belgelerden kurulan sözlükle kelime kelime aynı (Türkçe, noktalama, silme,
  değiştirme, sıralayıcının diske döküldüğü 2.500 belgelik commit); önek ve
  kelime aramaları taramayla aynı.
- Yeni: commit sözlüğü yazılırken süreç öldürme; yeniden açılışta commit ya
  tamamen var ya hiç yok, geçici dosya temizleniyor, sözlük doğru kuruluyor.
- Trigram yolunu veya bakımda sözlük kurmayı test eden 7 test
  `derived_indexes: false` ile açılıyor; sürüm testleri SWWRD004.
- `cargo fmt --check`, `cargo clippy --all-targets -D warnings` temiz;
  307 geçti, 0 kaldı, 22 yok sayıldı.

## Sonraki

1. Commit sözlüğünü ucuzlatmak: fsync/rename/dizin fsync'i, sıralama.
2. Trigram'ı commit'ten çıkarmak (`Options::substring_index`, varsayılan
   kapalı; açıksa bakımda), noktalamalı terimler için aday + doğrulama.
3. Gram listelerini bakımda ayrı dosya olarak kurmak.

## Yöntem ve sınırlar

- 50k trwiki (SHA `881756DA…CF12`), özgün gövdeler, 500 belge/commit,
  `maintain_idle` + `wait_for_derived_indexes`. Düzenek `tools/native_tantivy`
  (seed, verify, prefix/word matrix 6 örnek). 2 tur, sıra ikinci turda ters.
- İlk deneme yeni kolda reddedildi (sözlük belleği indeks bütçesine
  sayılmıştı); loglar [rejected-first-try](benchmarks/commit-dictionary-20261129/rejected-first-try/).
- Ölçülmedi: soğuk cache, eşzamanlı yük, commit sözlüğünün iç dökümü.

## Ek: commit sözlüğünün dökümü

Geçici sayaçlarla, 2 seed ([breakdown](benchmarks/commit-dictionary-20261129/breakdown/));
sayaçlar geri alındı. Makine bu iki koşuda daha yavaştı (toplam 29–33 s),
oranlar geçerli. 100 commit toplamı:

| Aşama | Süre | Pay |
| --- | ---: | ---: |
| Kelime toplama (belge başına bölme, sıralama, tekilleştirme, sıralayıcıya ekleme) | 4,04–4,15 s | %54 |
| Slot eşleme + sıralama (`into_groups`) | 1,07–1,18 s | %15 |
| Kayıtları yazma (gruplama, varint) | 1,60–1,74 s | %22 |
| Dosya: kopyalama, fsync, rename, geçici dosya silme | 0,47–0,58 s | %7 |

- **Maliyet dosya işlemlerinde değil, CPU'da:** en büyük kalem belge başına
  bütün kelime geçişlerini (~450/belge) string olarak sıralayıp
  tekilleştirmek.
- Merge'lerde sözlük birleştirme 34 merge'de 3,5–3,7 s (arka plan), dosya
  işleri 0,3–0,4 s.
- Düşürme adayları (ölçülmedi): belge içinde 8 baytlık önek anahtarıyla
  sıralama (karşılaştırmaların çoğu tamsayıda biter), belge başına tamponu
  yeniden kullanma, trigram çıkarmayla aynı geçişte kelime bölme.

## Ek: kelime toplamayı hızlandırma denemesi

Değişiklik: ASCII hızlı yollu kelime bölme (`word_spans`, `words_of` ile aynı
kelimeler; 507 metinlik test), belge içinde 8 baytlık önekle sıralama,
yeniden kullanılan tampon. 3 kol, 2 tur, aynı oturum
([fast](benchmarks/commit-dictionary-20261129/fast/)):

| | Toplam | Yazma | Commit p50 | CPU |
| --- | ---: | ---: | ---: | ---: |
| base (`771fcc3`) | 25,87 / 18,51 s | 16,53 / 11,77 s | 168 / 114 ms | 38,9 / 28,8 s |
| 1. adım | 30,95 / 31,17 s | 25,27 / 26,20 s | 256 / 265 ms | 40,7 / 41,6 s |
| 1. adım + hızlandırma | 30,79 / 30,83 s | 25,15 / 24,95 s | 254 / 253 ms | 40,7 / 40,9 s |

- **Kazanç gürültü içinde** (yazma −0,1 ila −1,3 s, commit p50 −2 ila −12 ms).
  Belge içi sıralama asıl maliyet değilmiş; toplamanın 4 s'sinin nereye
  gittiği (sıralayıcıya kopyalama, dökme, bölme) ayrı ölçülmedi.
- Makine gürültülüydü: base kolunun iki turu 25,9 ve 18,5 s.
- Arama ve sonuçlar aynı; bütün sayfalar modelle aynı, tam kontrol geçti.
