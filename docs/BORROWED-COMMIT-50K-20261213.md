# Büyük belge commit'i: C ABI kopyası ve motorun kopyaları — 13 Aralık

Önceki durum ([MAINTAIN-STREAM-50K-20261213.md](MAINTAIN-STREAM-50K-20261213.md)):
32 MiB'lık belgenin commit'inde motor payı Rust API'de 33 MiB, C ABI'de
65–67 MiB'tı.

## Kaynaklar

Sayan bellek ayırıcıyla ([`tests/maintain_peak_probe.rs`](../tests/maintain_peak_probe.rs),
yok sayılan test) ve 4 MiB, sonra 1 MiB üstü ayırmaların yığın iziyle
bulundu. 32 MiB'lık belgede:

| Yer | Ne | Boyut |
| --- | --- | ---: |
| DLL `batch::put` | Paketteki metnin `to_owned` kopyası | 32 MiB |
| `Stage::push` | Girdinin tam kodlanması (`binary_batch::entry`) | 31 MiB |
| `Stage::changes` (küçük işlem, ≤32 satır) | Index için girdiyi dosyadan tam okuyup çözmek | 31 + 31 MiB |
| `Stage::copied` | Run'a kopya için tam okuma | 31 MiB |
| DLL `sw_content_doc_stat` | Yalnız mtime ve boyut için bütün belgeyi okuyup çözmek | ~64 MiB |

Ölçüm aracının kendi büyük belge kipi metni de iki kez tutuyordu (metin +
paket); kurulum tepesi commit tepesini gizleyecekti. Araç paketi doğrudan
kuracak şekilde düzeltildi; iki DLL aynı araçla ölçüldü.

Ayrıca sayıcı, gerçek metne yakın, çok sayıda farklı kelimeli metinle
koşuldu. Kelime tablosu 3 MiB bütçesine rağmen yalnız belgenin sonunda
taşıyordu: tek büyük belgede sınırsız büyüyordu. Neredeyse her kelimesi
farklı 32 MiB'lık belgede heap tepesi +239 MiB'tı.

## Değişiklik

- **Ödünç metinle commit:** yeni açık tipler `DocumentRef<'a>` ve
  `MutationRef<'a>` (başlık ve metin ödünç), `Database::commit_borrowed`.
  İçeride commit, sahip olunan ve ödünç belgeleri aynı görünümle (`DocView`)
  işliyor. C ABI `upsert_batch` ve `upsert` metni paketten ödünç veriyor;
  DLL kopya tutmuyor.
- **Stage'e parça yazma:** 256 KiB'tan büyük put (her zaman OFF1) baş +
  başlık + metin + kuyruk olarak, belgenin kendi tamponlarından dosyaya
  yazılıyor. Kayıt ve payload CRC'si akışla hesaplanıyor. Bayt bayt aynı
  kodlama: OFF1 tek kaynaktan (`payload::off1_parts`) üretiliyor.
- **Büyük belge push sırasında index'leniyor:** WAL katmanına giremeyecek
  büyük belge (WAL katmanı kapalı ya da > 8 MiB) hemen index'e ekleniyor;
  küçük işlem yeniden oynatması onu atlıyor, dosyadan geri okunmuyor.
- **Run'a parça kopya:** büyük staged girdi run'a 64 KiB parçalarla
  kopyalanıyor; CRC, UTF-8, yapı, anahtar ve sürüm kopya sırasında
  denetleniyor (`read_without_text`). Hata commit'i başarısız kılıyor; run
  yayımlanmıyor.
- **Kelime tablosu belge ortasında taşıyor:** bütçe aşıldığında hemen.
  Bir belgenin kelimesi iki taşma dosyasına düşebiliyor; birleştirme
  sıralanmış slotlarda tekrarı atıyor (`dedup`). Sözlüğün ofset tablosu
  ikinci bir kopya olmadan 64 KiB parçalarla yazılıyor.
- **`Database::get_fields` / `Snapshot::get_fields`:** belgenin alanları,
  büyük belgede metin tutulmadan (parçalı okuma, tam CRC). C ABI
  `sw_content_doc_stat` bunu kullanıyor.
- Disk biçimi değişmedi; C ABI yüzeyi değişmedi (`sw_abi_version` 2).

## Testler

- `large_staged_entries_are_written_indexed_and_copied_in_pieces`: parçalı
  yazılan stage baytları codec'in girdisiyle aynı; büyük belge push'ta
  index'leniyor ve yeniden oynatmada atlanıyor; parçalı kopya aynı baytları
  ≤64 KiB parçalarla veriyor, kaydın CRC'sini doğru yazıyor; metnin
  ortasında bir bayt değişince ve sürüm tutmayınca Corrupt.
- `batched_stage_writes_match_the_entries_written_one_by_one` güncellendi:
  büyük girdi (20) artık yeniden oynatılmıyor.
- `a_document_with_many_distinct_words_spills_its_word_table_midway`:
  6 MiB, neredeyse her kelimesi farklı belge; ilk ve son kelime ile ortak
  kelime commit, merge ve sıkı açılıştan sonra doğru.
- `get_fields_matches_get_without_the_text`: büyük, küçük, silinmiş, yok,
  WAL katmanı satırı; `get` ile aynı. `damage_inside_a_large_document_is_refused`
  artık `get_fields`'ın da Corrupt döndüğünü denetliyor.
- C ABI `large_batch_text_is_committed_from_the_packet`: ~1 MiB metin
  paketten; bozuk UTF-8 bütün partiyi reddediyor; arama, `get`, `doc_stat`
  ve yeniden açılış doğru.
- Mevcut kesilme ve süreç sonlandırma testleri (büyük commit, büyük WAL
  çerçevesi kesikleri, büyük merge) yeni yazma yolundan geçti.
- Mutasyonlar yakalandı: parçalı kopyada CRC kontrolü, sürüm kontrolü,
  yeniden oynatmada atlama, push'ta index ve kelime birleştirmede `dedup`
  kaldırılınca ilgili test düşüyor.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace --no-fail-fast`: 346 geçti, 0 düştü, 26 yok sayıldı.

## Ölçüm

- Betik: [`maintain-stream-20261213/run.ps1`](benchmarks/maintain-stream-20261213/run.ps1)
  (seed → 2/8/32 MiB commit → bakım, her adım kendi sürecinde), loglar:
  [`borrowed-commit-20261213/`](benchmarks/borrowed-commit-20261213/), özet
  `shares.mjs` → `shares.txt`.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi, özgün gövdeler; büyük
  belgeler corpus gövdelerinden. Sıcak cache.
- İkililer: önce `a3517ae` (DLL `A1278931…`, bench `364566EA…`), sonra bu
  değişiklik (DLL `689A91A4…`, bench `67278078…`). C ABI aracı her ikisinde
  aynı (`00685EB5…`). Sıra: önce, sonra, önce, sonra.
- Pay = commit'ten hemen sonraki OS lifetime peak private commit − belge
  kurulduktan sonraki private (kendi sürecinde). Private, toplam proses
  belleği değil. Rust API kolunda belge commit'e taşınıp push sonrası
  bırakıldığı için pay biraz düşük görünür; C ABI kolunda paket commit
  boyunca canlıdır, pay motorun tam maliyetidir.

| Commit payı (MiB) | Önce | Sonra |
| --- | ---: | ---: |
| C ABI, 32 MiB | 65,0–65,3 | **18,7–18,8** |
| C ABI, 8 MiB | 17,6–17,8 | **13,3–13,6** |
| Rust API, 32 MiB | 32,8–32,9 | **18,3–18,5** |
| Rust API, 8 MiB | 9,3–9,7 | 10,3–10,4 |

- C ABI'de `doc_stat` artık tepeyi büyütmüyor (önce bir ara derlemede
  commit 35 MiB, `doc_stat` ile 65 MiB görüldü).
- Rust API 8 MiB'ta +0,8 MiB: büyük belge artık push sırasında, belge daha
  canlıyken index'leniyor.
- 2 MiB satırı ölçülmedi: belge kurulumunun tepesi commit'inkinden büyük
  (her iki tarafta da).
- Süre: 32 MiB commit Rust API 535–547 → 555–581 ms, C ABI 585–639 →
  572–579 ms; 8 MiB 159–201 → 152–168 ms. 50k yükleme 5,3–5,6 s ve tepesi
  (21,6–22,2 / 29,8–30,2 MiB) aynı; bakım tepesi 5,9–7,4 MiB, süresi aynı;
  bakım sonrası disk bayt bayt aynı (223.409.100 / 219.911.207 B).
- Tantivy ve SQLite aynı 32 MiB commit'te 250,3 / 141,5 MiB
  ([üç motor ölçümü](THREE-ENGINE-RAM-50K-20261203.md)); bu koşuda yeniden
  ölçülmedi.

Sayan ayırıcı (heap), 32 MiB commit, metin canlı:

| Metin | Önce | Yalnız kopyalar giderilmiş | Sonra |
| --- | ---: | ---: | ---: |
| Sentetik, 25.000 farklı kelime | +32,0 MiB | +9,5 MiB | +9,5 MiB |
| Neredeyse her kelime farklı | ölçülmedi | +239,3 MiB | +16,4 MiB |

("Önce" sütunu belge commit'e taşınarak ölçüldü; diğerleri metin canlıyken.)

## Kalanlar ve ölçülmeyenler

- 32 MiB commit'in kalan ~18 MiB'ı: kelime iş parçacığı kuyruğu
  (`WORDS_IN_FLIGHT` 8 MiB), kelime tablosu (3 MiB bütçe), index builder ve
  sözlüğün ofset tablosu (farklı kelime başına 4 B). Kopya değil.
- Neredeyse her kelimesi farklı metinde bakım +17 MiB (sözlük merge'ü); ayrı
  iş.
- Light WAL kolu: küçük WAL işlemlerinde `LightFilter` başlık ve metni bir kez
  birleştiriyor (≤ 8 MiB); ölçülmedi.
- Soğuk cache, eşzamanlı yük, Linux, 50k'dan büyük corpus ölçülmedi.
