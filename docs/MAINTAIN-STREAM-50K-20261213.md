# Bakım tepesi: büyük belgeleri parça parça okumak — 13 Aralık

Önceki durum: [MAINTAIN-PEAK-50K-20261203.md](MAINTAIN-PEAK-50K-20261203.md).
2/8/32 MiB belgelerden sonra bakım ~34,8 MiB private commit tepesi yapıyordu
(Tantivy 3,5, SQLite 3,4–3,5).

## Kaynak

Tepe, sayan bir bellek ayırıcıyla ([`tests/maintain_peak_probe.rs`](../tests/maintain_peak_probe.rs),
varsayılan olarak yok sayılıyor) ve 4 MiB üstü ayırmaların yığın iziyle
bulundu. Her biri 32 MiB'lık belgenin saklanan baytlarını tek bir bufferda
tutuyordu:

| Yol | Yer | Ne için |
| --- | --- | --- |
| Merge ve revizyon kopyası | `DiskIndex::read_stored_payload` | Saklanan baytları CRC'yle kopyalamak |
| Mühürleme (sıkı kontrol) ve büyük commit öncesi açılış | `format::check_native_prefix` | Kaydın CRC'si, UTF-8 ve yapı kontrolü |
| mtime sıra önbelleği | `DiskIndex::read_fields` | Yalnız alanlar |

Açılış (sealed) tepesi yoktu (+0,2 MiB).

## Değişiklik

256 KiB'tan büyük saklanan gövdeler her zaman OFF1 (sıkıştırma 256 KiB
altında). Bu gövdeler artık 64 KiB parçalarla okunuyor:

- **`payload::read_without_text`:** gövdeyi parça parça okur. CRC'yi her
  parçayla akışla hesaplar. Başlık ve metni UTF-8 olarak parça parça kontrol
  eder (bir karakter parça sınırını aşabilir; başlık ile metin ayrı ayrı
  geçerli olmalı) ve bırakır. Geriye başlık ve metni boş bir OFF1 döner;
  anahtar, sürüm, alanlar ve bağlantılar `checked` ile aynen kontrol edilir.
- **`read_fields`:** büyük gövdelerde bunu kullanıyor; CRC kayıttaki değerle,
  anahtar ve sürüm kayıtla karşılaştırılıyor.
- **`check_native_prefix`:** ziyaretçisiz kontrol, büyük girdilerde bunu
  kullanıyor. Çerçeve CRC'si, sürüm ve belge sınırları aynı. Belge baytlarını
  isteyen yeniden kurma yolları (`visit_native_prefix` ziyaretçileri) aynı
  kaldı.
- **Merge ve revizyon kopyası:** `Copied::Stored`, gövdeyi kaynak run'dan
  yeni run'a parça parça yazıyor; kayıt CRC'si son parçadan sonra kontrol
  ediliyor. Hata kopyayı başarısız kılıyor; merge çıktısı tamamlanmadan
  yayımlanmıyor. Merge ayrıca kaynak run'ın dosya CRC'sini kopyadan önce
  doğruluyor (eskisi gibi).
- Disk biçimi değişmedi: sonuç dosyaları önce ve sonra bayt bayt aynı boyutta
  (motor 223.409.100 B, C ABI 219.911.207 B).

## Testler

- Birim:
  - `utf8_pieces_match_std_for_every_cut`: her iki kesim noktasıyla parçalı
    UTF-8 kontrolü `std::str::from_utf8` ile aynı karar.
  - `read_without_text_matches_the_whole_payload`: çok baytlı karakterler
    parça sınırlarının her konumunda; CRC, anahtar, sürüm, alanlar ve
    bağlantılar tam okumayla aynı.
  - `read_without_text_refuses_bad_utf8_and_offsets`: başlık ile metin
    arasında bölünmüş karakter, metinde bozuk UTF-8, bozuk ofset, kısa gövde
    reddediliyor; diğer bayt bozulmaları CRC'yi değiştiriyor.
  - `piece_copy_and_field_read_check_the_record_crc`: parçalı kopya baytları
    aynı; kayıt CRC'si değişince kopya ve alan okuması Corrupt.
- Bütünleşik (`tests/large_documents.rs`):
  - `a_merge_refuses_a_damaged_large_document_copied_in_pieces`: mühürlü bir
    run'da 3 MiB'lık belgenin içindeki bayt bozuluyor; merge Corrupt ile
    duruyor, onarılınca aynı veriye birleşiyor, sıkı açılış temiz.
  - `process_kill_during_a_large_merge_keeps_every_document`: 8/8/4 MiB
    belgelerle bakım yapan süreç 0–1000 ms arasında 7 noktada öldürülüyor;
    her yeniden açılışta (sıkı) bütün belgeler tam ve aranabilir.
  - Mevcut `damage_inside_a_large_document_is_refused` (sıkı açılış artık
    parçalı yoldan) ve diğer büyük belge testleri geçti.
- Mutasyonlar: sınırda UTF-8 bitişini kaldırmak, parçalı kopyada ve alan
  okumasında CRC karşılaştırmasını kapatmak; üçü de yakalandı.
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test --workspace --no-fail-fast`: 342 geçti, 0 düştü, 26 yok sayıldı.

## Ölçüm

- Betik: [`maintain-stream-20261213/run.ps1`](benchmarks/maintain-stream-20261213/run.ps1),
  özet: `peaks.mjs` → `peaks.txt`.
- Corpus: cap200k Türkçe corpus'un ilk 50.000 belgesi, özgün gövdeler, sıcak
  cache. 2/8/32 MiB belgeler corpus gövdelerinden.
- İki kol, her adım ayrı süreç:
  - motor: bench aracı (`maintain_idle` + `wait_for_derived_indexes`);
  - C ABI: `tools/native_capi`, DLL üzerinden `sw_tick` ile IDLE'a kadar.
- İkililer: önce `871012b` (DLL `3C37ABB6…`, bench `1FF9A6A7…`), sonra bu
  değişiklik (DLL `A1278931…`, bench `364566EA…`). Aynı C ABI aracı
  (`20F6AC25…`) iki DLL'i de yüklüyor. Sıra: önce, sonra, önce, sonra.
- Private = bench sürecinin işletim sistemi private commit'i (toplam proses
  belleği değil). Bakım adımı kendi sürecinde: tepe = açılış + bakım.

| Bakım, tepe private | Önce | Sonra |
| --- | ---: | ---: |
| Motor | 34,5–34,6 MiB | **6,2–6,3 MiB** |
| C ABI (`tick`) | 34,2–34,3 MiB | **7,4 MiB** |
| Süre, motor | 1.462–1.520 ms | 1.454–1.459 ms |
| Süre, C ABI | 989–1.062 ms | 1.035–1.065 ms |

- Tantivy ve SQLite aynı adımda 3,5 / 3,4–3,5 MiB
  ([üç motor ölçümü](THREE-ENGINE-RAM-50K-20261203.md)); fark 34 MiB'tan
  ~3 MiB'a indi. Tantivy kolunun bu adımda iş yapmadığı not edilmeli.
- Süre değişmedi (gürültü içinde).
- Yükleme tepesi ve büyük commit payları değişmedi (bu iş onlara dokunmadı).

## Yeni bulgu: C ABI'de büyük commit

32 MiB'lık belgenin commit'inde motor payı Rust API'de 33,1 MiB, C ABI'de
66,5–66,9 MiB; 8 MiB'ta 9,4–10,8'e karşı 17,7–18,8 MiB. DLL, paketteki
metni motora vermeden önce bir kez daha kopyalıyor (`String`); motor kendi
payını ayrıca alıyor. Bu değişiklikten önce de aynıydı. Açık iş olarak
eklendi.

## Ölçülmeyenler

Soğuk cache, eşzamanlı yük, Linux, light WAL kolu, `sorted_fields` ile ek
alan önbellekleri (aynı `read_fields` yolu, ayrı ölçülmedi), 50k'dan büyük
corpus. Kalan ~6 MiB'ın dağılımı ayrıca incelenmedi.
