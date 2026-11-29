# Yeni kaynak biçimi: tasarım — 29 Kasım

Kararlar (kullanıcı, 29 Kasım): belge başına LZ4 (`lz4_flex`), en iyi oran
gerekmiyor, hızdan ödün yok; indeksler sıkıştırılmıyor; commit ve merge'in
yazdığı run dosyaları tek dosyada, bakımın kurduğu önbellekler ayrı;
geriye dönük uyumluluk yok. Ölçüm: [COMPRESSION-PROBE-50K-20261129.md](COMPRESSION-PROBE-50K-20261129.md).

## Bugün (motor `1b263c5`)

| Dosya (run başına) | Yazan | İçerik |
| --- | --- | --- |
| `run-N.fdb` | commit, merge | FDBLOG04: magic + ≤8 MiB TXN2 çerçeveleri; girdi `[etiket 0/1][u32 uzunluk][yük]`, anahtar sırasında |
| `run-N.idx` | commit, merge | SEG06: alan/kapsam/bağlantı posting'leri, kayıtlar (ofset, uzunluk, CRC, sürüm), dizin, altlık |
| `run-N.records04.idx` | commit, merge | MET04 kayıt sayfaları (açılışta kayıtları okumadan) |
| `run-N.words.idx` | commit, merge | SWWRD004 kelime kayıtları |
| `run-N.grams.idx`, `order.idx`, `sort-*.idx`, `seal.idx` | bakım | türetilmiş önbellekler |

Bir commit'te belge: aşama dosyasına kodlanır → WAL'a kopyalanır, fsync →
aşamadan çözülüp yeniden kodlanarak `.fdb`'ye yazılır, fsync. Merge'de
belge: girdiden çözülür (`read_selected_document`) → yeniden kodlanıp yeni
`.fdb`'ye yazılır → yeni kaynak geri okunur (`reused_builder`). Belge okuma
yolu: kayıt → `read_payload_at(ofset, uzunluk)` → CRC → `payload::checked`.

## Hedef

1. **Belge başına sıkıştırma.** Put girdisi `[etiket 2][u32 sıkıştırılmış
   uzunluk][u32 ham uzunluk][LZ4 blok]`. Kayıt, sıkıştırılmış baytların
   ofset/uzunluk/CRC'sini ve ham uzunluğu tutar. Kısa yükler (< 128 bayt)
   ve sıkışmayanlar etiket 0 ile ham kalır.
2. **Merge'de ham kopya.** Girdi kaydının sıkıştırılmış baytları CRC
   kontrolüyle doğrudan yeni kaynağa kopyalanır; çözme yok. Yeni kaynağın
   kayıtları yazarken toplanır (commit'teki `write_run_recorded` gibi);
   büyük merge'lerde kayıt listesi diske dökülebilir.
3. **Tek yazım, WAL'sız büyük commit.** Belgeler geliş sırasıyla doğrudan
   yeni run kaynağına; anahtar sırası yalnız kayıt tablosunda. Kalıcılık
   sınırı manifest yayımı (kaynak + indeks fsync, sonra atomik manifest).
   Hafif WAL katmanı ve küçük commit'ler WAL'da kalır.
4. **Run başına tek dosya.** `.fdb` + `.idx` + `records04` + `words` tek
   dosyada (bölüm tablosu altlıkta); önbellekler ayrı.

## Aşamalar

Her aşama tek başına commit edilebilir, testli ve ölçülü.

**A. Sıkıştırılmış yük (1, 2'nin yarısı).**
- Yük bugün `OFF1` ile başlıyor. Sıkıştırılmış yük `OFZ1` + u32 ham
  uzunluk + LZ4 blok: girdi etiketi, kayıt (SEG06), MET04 sayfaları ve
  mühür değişmez; kaydın uzunluk ve CRC'si saklanan baytlarındır.
- Sıkıştırılan yük: 128 bayt ile 256 KiB arası ve sıkışanlar. Daha büyük
  belgeler ham kalır: motor büyük belgede metnin yalnız gereken penceresini
  okuyor (`paged::text_document`, `first.rs`, `segment.rs` pencere
  okumaları), sıkıştırma bunu bozardı.
- Yazma: `binary_batch::entry_len` bugün kodlamadan önce tam uzunluğu
  hesaplıyor ve çerçeve paketleme (`append_checkpoint_changes_with`), aşama
  sınırları buna dayanıyor. Sıkıştırılmış uzunluk önceden bilinmediği için
  girdiler önce kodlanıp sonra yerleştirilecek.
- Okuma: `read_payload_at` sonuçlarını yorumlayan yerler (~8 çağrı,
  `segment.rs`, `first.rs`, `compact.rs`) `payload::load` ile açar;
  `payload::checked` açılmış yükte çalışır.
- Doğrulama: CRC saklanan baytlarda; açılan uzunluk başlıktaki ham
  uzunlukla eşleşmeli. Katı açılış ve yerel kontrol (`check_native_prefix`,
  `visit_native_prefix`), WAL tekrar oynatma ve `decode_entry` `OFZ1`'i
  tanır.
- Ölçüm: disk, yükleme, 41 sorgu ilk sayfa (beklenen +~3 ms), büyük belge.

**B. Merge'de ham kopya + kayıtları yazarken toplamak.** Yapıldı ([rapor](MERGE-COPY-50K-20261129.md)).
- `write_source` ham girdi kopyası; `Builder::from_written` merge için.
- Revizyon geri kazanımı (`revisions.rs`) aynı yolu kullanır.

**C. Geliş sıralı kaynak, WAL'sız büyük commit.**
- İlk adım yapıldı ([rapor](SINGLE-WRITE-50K-20261129.md)): aşama baytlarının
  ham kopyası ve WAL'sız büyük commit; aşama dosyası duruyor.
- Kaynak girdileri sırasız; kurucu ve kayıt tablosu anahtar sırasını
  kendisi kurar (bugün sırasız girdi reddediliyor).
- Commit: aşama dosyası ve WAL çerçevesi yok (eşik üstü), doğrulama ve
  koruma kontrolü yazarken; hata → yayımlanmamış run silinir.
- Kurtarma: yayımlanmamış run'lar toplanır; WAL yalnız küçük commit'ler.
- En riskli aşama: kesilme, süreç öldürme ve model testleri genişler.

**D. Run başına tek dosya.**
- Bölüm tablosu; açılış bir dosya, bir fsync.

## Değişmeyenler

- Commit dönünce kalıcı ve görünür; atomik; sınırlar (10.000 mutasyon,
  belge ≤ 32 MiB, çerçeve ≤ 64 MiB) aynı.
- Kaynak, gerçeğin kaynağı; indeks ve önbellekler türetilmiş.
- Arama sonuçları aynı; `paths.rs`, `matching.rs` modelleri geçer.

## Testler (her aşama)

- Model: bütün yazma/açılış/okuma yolları (`paths.rs`), eşleşme modları.
- Bozulma: sıkıştırılmış yükte bayt değişikliği → `Corrupt`; ham uzunluk
  uyuşmazlığı; kesik girdi.
- Kesilme ve süreç öldürme: commit sırasında, merge sırasında, (C'de)
  yayımdan önce ve sonra.
- 50k ölçüm: Siftwake önce/sonra + Tantivy aynı oturumda.

## Açık sorular

- Sıkıştırma eşiği (128 bayt) ve sıkışmayan yük kuralı: ölçülecek.
- `lz4_flex` güvenli çözücü mü, hızlı (unsafe) çözücü mü: ölçüldü, unsafe %1–3 hızlı; güvenli kalındı ([rapor](COMPRESSED-PAYLOAD-50K-20261129.md)).
- C'de "büyük commit" eşiği: hafif WAL katmanının eşiğiyle birlikte karar.
- Yazılan indeksi yeniden açmayı kaldırmak (ayrı karar, ~1 s + 0,6 s).
