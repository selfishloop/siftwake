# Büyük belge kıyası: Siftwake, Tantivy, SQLite — plan (onaylandı 28 Kasım)

28 Kasım. Yol netleştirme bitti ([PATHS.md](PATHS.md)). Kullanıcı planındaki
2. adım: büyük belgelerle üç motorun kıyası. Sonuç uygunsa sürüm.

## Bugün elimizde olan

- **Tantivy düzeneği** (`tools/native_tantivy`): 50k corpus, seed / açılış /
  boşta / 82 sorguluk tur / tekli güncelleme görünürlüğü. Tokenizer tüm
  trigram'lar (alt dize eşleşmesi). Büyük belge modu yok.
- **SQLite araçları** (`tools/native_sqlite`): FTS5 trigram, ama ana araç
  corpus değil sentetik üretici kullanıyor; büyük belge modu yok.
- **Siftwake büyük belge ölçümü** ([24 Kasım](LARGE-DOCUMENTS-50K-20261124.md)):
  yalnız Siftwake; 2/8/32 MiB'lık belgede commit 94 / 224 / 723 ms, tepe
  private commit 17,8 / 22,8 / 73,1 MiB.

## Tasarım

**Corpus:** yeni corpus yok. Mevcut 50k trwiki (`FDB_BENCH_CORPUS_PATH`,
`FDB_SCALE_DOCUMENTS=50000`, özgün gövdeler). Büyük belgeler bellekte,
corpus gövdeleri sırayla birleştirilerek kuruluyor: 2, 8 ve 32 MiB. Üç motor
aynı baytları alıyor.

**Kollar:**

| Kol | Ayar |
| --- | --- |
| Siftwake varsayılan | `commit`, Sealed açılış |
| Siftwake hafif WAL katmanı | `streamed_wal_layer = true` (karar 4 için yalnız küçük commit bölümünde) |
| Tantivy | 1 işçi, 32 MB arena; tokenizer karar 1'e göre |
| SQLite | WAL, `synchronous=FULL`, FTS5; tokenizer karar 1'e göre |

**Ölçülecekler** (her kol 2 tekrar, ABBA sırası):

1. **Taban:** 50k seed + bakım süresi, disk, tepe private commit.
2. **Büyük belge commit'i:** 2 / 8 / 32 MiB'lık belge, her biri ayrı commit:
   süre, tepe private commit (çağıranın belgesi ayrıca yazılır), disk artışı,
   bakım sonrası disk.
3. **Büyük belgede arama:** büyük belgeye düşen ve düşmeyen terimler; ilk
   sayfa ve tam sayım, p50 / p95; okuma tepe private commit.
4. **Büyük belge güncellemesi:** aynı anahtara yeni 8 MiB'lık sürüm;
   commit'ten ilk doğru sonuca kadar süre.
5. **Küçük commit (karar 4):** tek belgelik 200 commit, varsayılan ve hafif
   katman: p50 / p95 / max, disk, run sayısı; arada eşzamanlı okuyucuyla
   arama gecikmesi.

**Çalışma alanı:** yalnız `data/benchmark-work/fdb`, `sqlite` ve Tantivy
slotu; her koşudan önce sıfırlanıyor, kopya saklanmıyor. Loglar
`docs/benchmarks/large-comparison-20261128/` altında.

**Raporda açıkça yazılacak:** corpus SHA, sorgular, sıcak cache, RAM'in
süreç private commit'i olduğu, ölçülmeyenler (soğuk açılış, uzun churn).

## Kararlar (28 Kasım)

1. **Eşleşme:** iki tur, aynı 41 sorgu.
   - **Prefix (varsayılan):** Siftwake `Match::Prefix`; Tantivy kelime
     alanında tek terimli önek sorgusu.
   - **Word:** Siftwake `Match::Word`; Tantivy kelime alanında terim
     sorgusu.
   - Tantivy kelime alanı: Türkçe katlanmış metin, harf/rakam dışı her
     karakterde bölünüyor (Siftwake'in kelime tanımı), konum yok, uzunluk
     sınırı yok.
   - Substring: 21 Kasım ölçümü geçerli, tekrar edilmiyor.
   - Doğruluk: her sayfa, corpus'u kelime kelime tarayan bağımsız modele
     karşı kontrol ediliyor.
2. **SQLite:** bu turda yok; vakit kalırsa ayrı adım.
3. **Büyük belgeler:** 2 MiB, 8 MiB ve 32 MiB − 64 KiB'lık birer belge,
   corpus gövdeleri sırayla birleştirilerek. Her biri ayrı süreçte ve ayrı
   commit'te; tepe private commit belge kurulduktan sonra ve commit'ten sonra.
4. **Hafif WAL katmanı (karar 4):** Prefix turunda üçüncü kol `fdb-layer`:
   aynı seed, sonrası `streamed_wal_layer = true`.

**Her blok, ABBA sırası:** seed → doğrula → açılış ×6 → boşta → sorgu turu ×12
→ büyük belge ×3 → bakım → büyük belgeli sorgu turu ×12 → tekli güncelleme ×24.

## Kapsam dışı

- Motor kodu değişmiyor; bu bir ölçüm. Ölçümde hata çıkarsa ayrı adım.
- BM25 / sıralama yok; sayfalar anahtar sırasında.
