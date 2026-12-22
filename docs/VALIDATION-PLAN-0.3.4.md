# 0.3.4 kapsamlı doğrulama planı (Linux, Google Cloud)

21 Aralık 2026, commit `2a7604b`. Durum (22 Aralık): 13. aşamanın 30 dakikalık
koşularına kadar koşuldu. Koşulmayanlar: 2 ve 8 saatlik yük (kullanıcı kararı),
8 vCPU, 5M ve 10M. Aynı adımlar artık [standart pakette](../tools/validation/README.md).
Gece koşusunun bulduğu iki yavaşlık: [rapor](FILTER-VISIBILITY-1M-20261222.md).
Aşağısı 21 Aralık'taki plandır.

Amaç: [0.3.4 planının](DURABILITY-PLAN-0.3.4.md) kalan işleri (Linux, gerçekten
dolu disk, zorla kapatma) ile 50 bin belgenin üstü, soğuk önbellek ve uzun süreli
çalışma gibi ölçülmemiş başlıklar.

## Motorun desteği

| İstenen | Durum | Testte karşılığı |
| --- | --- | --- |
| Tam kelime, önek, alt dize, çok kelime (AND) | Var | Bağımsız modelle birebir |
| Sayı aralığı, alan eşitliği, koleksiyon | Var | Aynı |
| Sıralama | Anahtar ya da listelenen tam sayı alanı | Aynı |
| Sayfalama | Anahtar sırasında; alan sırasında yalnız ilk sayfa (en çok 200) | Desteklenen kısım |
| İfade (phrase), OR/NOT, sonek | **Yok** | UNSUPPORTED |
| Sync'siz (buffered) commit | **Yok**: her commit sync'li | UNSUPPORTED; varsayılan yol ve isteğe bağlı hafif WAL ayrı ölçülür |
| Birden çok yazar | **Yok**: tek süreç, tek yazar, çok okuyucu | 1 yazar + 1–64 okuyucu |
| Tembel sonuç akışı | **Yok**: arama bitmiş sayfa döner | "İlk sonuç süresi" = limit 1 sayfa |
| 10.000 belgelik commit | Sınırda: 10.000 işlem, 64 MiB, 4 MiB indeks tahmini | Reddedilirse UNSUPPORTED ve sınırı yazılır |
| Birleşik/ayrık Unicode | Belgede söz yok | Önce davranış tespit edilir, sonra beklenti yazılır |
| Eşlenmiş (mmap) okuma | Yalnız Windows; Linux normal okuma kullanır | Linux hızı Windows'la bir tutulmaz |

## Var olan testler

Son tam koşu: 431 geçti, 0 hata, 28 atlandı, **yalnız Windows'ta**. Süreç
öldürme, benzetilmiş kesinti, benzetilmiş disk hatası, bozulma, yedek ve kurtarma
kapsanıyor. Eksik: Linux koşusu, gerçek ENOSPC, işletim sistemi seviyesinde
kesinti, 100 bin üstü, soğuk dosya, saatler süren çalışma, 4'ten çok okuyucu.
`tools/native_capi` Windows API'sine bağlı, Linux'ta derlenmez; bu yüzden yeni,
taşınabilir bir araç gerekir: `tools/validation` (motorun bağımlılığı değildir).

## Matris

Sıra önemlidir: P0 geçmeden hız ölçülmez. Süreler VM saatidir ve tahmindir.

| # | Aşama | İçerik | Saat |
| --- | --- | --- | ---: |
| 1 | Kurulum, Linux testleri | Tam test paketi, C ABI dahil; dosya sistemi ve sync bilgisi | 1 |
| 2 | Arama doğruluğu (P0) | 10k ve 100k; sıralı tarayan bağımsız model; Türkçe özel liste | 1,5 |
| 3 | Dolu disk (P0) | 10 GB ayrı disk, %80/95/99 ve gerçek ENOSPC; yazma, birleştirme, kurtarma | 1 |
| 4 | Süreç öldürme (P0) | En az 100 tekrar, 8 hata noktası | 1 |
| 5 | Zorla VM reset (P0) | 5, temizse 20'ye kadar; onaylı commit listesi VM dışında | 1,5 |
| 6 | Commit ve yükleme | Parti 1–10.000; p50–p99,9; sync sayısı; 0.3.3 ile kıyas (yeni klasör sync'inin bedeli) | 2 |
| 7 | Arama hızı, SQLite FTS5 | Sonuç sayısına göre; soğuk (`drop_caches`) ve sıcak; A/B ve B/A | 3 |
| 8 | Ölçek | 10k, 100k, 500k, 1M; belge boyları temsilî eşlenir | 3 |
| 9 | Eşzamanlılık | 1–64 okuyucu; yazar, silme, güncelleme ile | 1,5 |
| 10 | Aşınma | 1M ile 3 döngü, her aşamada kimlik ve içerik kontrolü | 3 |
| 11 | Bellek | glibc arena ayarları; jemalloc ve mimalloc `LD_PRELOAD` ile, motora eklenmeden | 2 |
| 12 | CPU | 4 ve 8 vCPU | 1 |
| 13 | Uzun çalışma | 30 dk + 30 dk + 2 saat | 3 |
| 14 | Gece koşusu | 8 saat; yalnız 13 temizse | 8 |
| | **Toplam** | | **32,5** |
| 15 | İsteğe bağlı: 5M ve 10M | Küçük belgeyle; önce 1M'deki RAM ve diskten sığacağı hesaplanır | +6 |

24 saatlik koşu hazırlanır, ayrıca onay ister.

## Kurallar

- **Veri:** Türkçe metinde eldeki 100 bin belgelik Vikipedi corpus'u kullanılır.
  100 bin üstü ve diğer dağılımlar için sabit tohumlu yapay veri VM'de üretilir.
  Bu, `AGENTS.md`'deki "yeni corpus üretme" ve "testleri repo dışına taşıma"
  kurallarına **istisnadır**; kullanıcı onayı gerekir.
- Durumlar: PASS, FAIL, UNSUPPORTED, INCOMPLETE, NOT RUN. Koşulmayan PASS yazılmaz.
- Hata bulununca: tekrar üret, nedenini bul, en küçük düzeltme, regresyon testi,
  önce/sonra ölçümü. Motor düzeltmesi C ABI'ye de taşınır.
- Raporlar tek klasörde: `docs/validation-0.3.4/`; ham CSV/JSON
  `docs/benchmarks/validation-0.3.4/`. İndirilenler SHA-256 ile doğrulanır.
- Push, tag ve sürüm yok.
- **Sınır:** zorla reset misafir işletim sisteminin belleğini siler; fiziksel
  diskin kendi önbelleğinin kaybını göstermez.
