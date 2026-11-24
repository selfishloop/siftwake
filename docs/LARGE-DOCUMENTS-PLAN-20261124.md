# Büyük belge desteği (32 MiB) — plan (onaylandı, uygulandı)

24 Kasım. Kullanıcı kararları (23–24 Kasım):

1. 256 KiB belge sınırı geçici olarak kabul edildi; sonraki işlerde mutlaka
   kalkacak.
2. **Hedef: belge başına 32 MiB.**
3. **Sınır aşılınca:** `Error::Invalid` döner ve hiçbir şey yazılmaz. Mesaj
   sınırı ve boyutu söyler. Sistem sınırları belgelerde yazılı olur.

## Bugün: dört ayrı sınır

Kodu inceledim. "Belge boyutu" tek bir sınır değil; dört katman var ve
32 MiB'lık bir belge için hepsinin değişmesi gerekiyor.

| Katman | Yer | Bugün | Neden var |
| --- | --- | ---: | --- |
| Belge doğrulama (her yol) | `validate_doc`, [src/lib.rs:310](../src/lib.rs) | başlık + metin ≤ **2 MiB** | İlk sürümden kalan sabit |
| Kodlanmış belge (yazma **ve okuma**) | `validate_doc` [src/lib.rs:329](../src/lib.rs), `validate_document` [src/payload.rs:374](../src/payload.rs) | ≤ **4 MiB** | Payload biçiminin sağlamlık kontrolü |
| Akış girdisi | `INPUT_ENTRY_LIMIT`, [src/engine/streamed.rs:5](../src/engine/streamed.rs) | ≤ **256 KiB** | Akış yolunun bellek sınırı |
| Akış indeks kabulü | `builder_memory_bytes() > 4 MiB`, [src/engine/streamed.rs](../src/engine/streamed.rs) | ≤ **4 MiB** tahmini | Commit başına indeks belleği |
| WAL çerçevesi | `MAX_FRAME`, [src/format.rs:12](../src/format.rs) | ≤ **64 MiB** | Disk biçimi |

32 MiB, 64 MiB'lık çerçeveye sığıyor; **dosya düzeni değişmiyor.**

**Önemli bulgu: okuma tarafındaki 4 MiB kontrolü.**
- Bugünkü ve eski sürümler okudukları her belgeyi "kodlanmış hali 4 MiB'tan
  büyük olamaz" diye doğruluyor.
- Yeni sürüm 5 MiB'lık bir belge yazarsa, eski bir sürüm bu veritabanını
  açabilir. Ama o belgeye denk gelen her okuma ve arama "binary document
  exceeds 4 MiB" hatası verir.
- Yani dosya düzeni aynı kalsa da eski sürümler bu içeriği kabul etmiyor.
  Proje kuralına göre bu bir **uyumluluk değişikliği**; sürüm işareti ve
  uyumluluk testi gerekiyor. Karar 1.

## Tasarım

### 1. Tek sınır

- **Tek sabit:** `MAX_DOCUMENT_BYTES = 32 MiB`, kodlanmış belge için.
  Başlık + metin sınırı da 32 MiB olur.
- **Aynı sınır her yerde:** belge doğrulama, payload okuma doğrulaması ve
  akış girdi sınırı.
- **Kontrol yazmadan önce yapılır.** Aşılırsa `Invalid` döner ve commit'in
  hiçbir parçası yazılmaz. Örnek mesaj: `document shared/files/0042 is
  40.1 MiB encoded; the limit is 32 MiB`.
- Sınır içinde kalan ama çerçeveyi (64 MiB) aşan commit'ler de aynı biçimde
  sınırı ve toplamı söyleyen bir mesajla reddedilir.

### 2. Yazma belleği

Bugün akış yolu bir belgeyi şöyle işliyor:

1. Çağıranın `Document`'ı (metin `String` olarak).
2. Kodlanmış kopyası (`Vec<u8>`).
3. Geçici dosyaya yazma.
4. İndeks kurucusu.

32 MiB'lık bir belgede ilk iki kopya tek başına 64 MiB eder.

- **Kodlanmış kopyayı kaldırmak:** belge kodlanırken doğrudan geçici dosyaya
  akıtılır, CRC da yazılırken hesaplanır. Böylece çağıranın kendi
  `String`'i dışında belgenin ikinci bir tam kopyası oluşmaz.
- **İndeks kabulü:** bugünkü 4 MiB kural bütün commit için geçerli.
  - Bizim indeks belge başına **farklı** trigram ve kelimeleri tutuyor,
    pozisyon tutmuyor. Bu yüzden büyük bir belgenin indeks maliyeti
    metin boyutuyla doğrusal büyümüyor; sınırlı sayıda farklı terim var.
  - **Önce ölçeceğiz:** 2, 8 ve 32 MiB'lık Türkçe metinde kurucu belleği ne
    kadar? Kural bu sayıya göre seçilir:
    - (a) Ölçüm 16 MiB'ın altındaysa: büyük belge içeren commit'in kabul
      sınırı o belgenin ölçülen maliyetine kadar yükselir; bellek hâlâ
      sınırlıdır.
    - (b) Üstündeyse: büyük belgenin indeksi parça parça kurulur ve diske
      döken (spill) kurucuya yazılır. Bu daha büyük bir iş; ölçüm (b)'yi
      gösterirse plan güncellenip onaya sunulur.
- **Hedef tepe RAM:** 32 MiB'lık tek bir belgeyi yazarken, çağıranın
  belgesi hariç süreç private commit'i en çok yaklaşık 64 MiB. Bugünkü
  50k ingest'te 19 MiB; normal belgelerle bu değişmemeli.

### 3. Bakım

- **Flush ve merge** payload'ları run'dan run'a kopyalıyor. Büyük belge
  kopyalanırken tamamı bellekte tutulmamalı.
  - Kopyalama yolu incelenecek; belgeyi tek seferde okuyorsa sabit boyutlu
    tamponla akıtılacak.
  - Ölçüm: büyük belge içeren iki run'ın merge'ünde tepe RAM.
- **Türetilmiş önbellekler** (sözlük, sıralama) belgeyi tek tek okuyor.
  Bellek belge başına geçici olarak büyür; ölçülecek, gerekirse akıtılacak.

### 4. Okuma ve arama: bu işte ölçülecek, değiştirilmeyecek

- **Doğrulama:** aday bir belgede metin gerçekten geçiyor mu diye bakmak
  için belgenin tamamı okunuyor. 32 MiB'lık bir belge aday olduğunda sorgu
  başına 32 MiB okunur.
  - Normal sorguların p95'i ölçülecek.
  - Büyük belgeye denk gelen sorgular da ayrıca ölçülecek.
- **Sonuç sayfası belgelerin tamamını döndürüyor.** 50 büyük belgelik bir
  sayfa yüzlerce MB eder.
  - Bu işte ölçülür ve [Limits](ENGINE.md#limits) tablosuna yazılır.
  - Metni dönmeyen ya da kısaltılmış sonuç seçeneği ayrı bir iş (karar 3).

### 5. C ABI

C tarafındaki upsert paket sınırları incelenecek; 32 MiB'lık belge C ABI'den
de yazılabilmeli. Yeni C fonksiyonu eklenmiyor; yalnız sınırlar.

## Testler

- **Sınırlar:**
  - 1 KB, 255 KiB, 256 KiB + 1, 2 MiB, 8 MiB ve tam 32 MiB kabul edilir;
  - 32 MiB + 1 bayt `Invalid` döner, mesaj sınırı söyler, hiçbir şey
    yazılmaz;
  - sınırı aşan belge bir commit'in ortasındaysa commit'in tamamı
    reddedilir;
  - `commit_chunked`'ta önceki parçalar korunur.
- **Doğruluk:** büyük belgeler aramada, `get`'te, silmede, üzerine yazmada,
  merge sonrasında, sealed / strict / deferred açılışta ve anlık
  görüntülerde kaba kuvvet modeliyle aynı sonucu verir.
- **Kesilme ve bozulma:**
  - 32 MiB'lık çerçevenin her bölgesinde kesilme (seçilmiş noktalar);
  - tek bayt bozma;
  - yeniden açılışta önceki commit'e dönüş.
- **Süreç sonlandırma:**
  - büyük commit'in WAL'a yazılması sırasında;
  - run yazımı sırasında;
  - büyük belge içeren merge sırasında.

  Onaylanmış veri korunmalı, yarım belge görünmemeli.
- **Uyumluluk:**
  - yeni sürüm eski veritabanlarını açar; 0.1 fixture'ları değişmez;
  - eski sürüm (`14a8b5a`), büyük belge içeren bir veritabanında karar 1'e
    göre davranır;
  - büyük belge içermeyen veritabanı iki yönde de uyumlu kalır.
- **Profiller:** beş profil `-p … --no-fail-fast`; fmt ve Clippy.

## Ölçüm

- **Veri:** mevcut 50k corpus. Büyük belgeler, ardışık corpus gövdelerinin
  ölçüm programı içinde bellekte birleştirilmesiyle oluşturulur: 2, 8 ve
  32 MiB. Yeni corpus dosyası yazılmaz, indirilmez (karar 2).
- **Çalışma alanı:** yalnız geçici `data/benchmark-work/fdb-ingest-tmp`;
  her koldan sonra silinir.
- **Ölçülecekler:**
  - tek büyük belgenin commit süresi ve tepe private commit'i;
  - kurucu belleği (tasarım 2'deki karar için);
  - 50k + büyük belgeler ingest'i: RAM ve süre;
  - merge tepe RAM'i;
  - normal 41 sorgunun p95'i (gerileme kontrolü);
  - büyük belgeye denk gelen sorgu süresi;
  - açılış süreleri.
- **Kabul:** normal belgelerle ingest RAM'i, yazma süresi ve sorgu p95'i
  `14a8b5a`'ya göre %5 içinde. Büyük belge değerleri raporlanır ve
  sınırlar tablosuna yazılır.

## Uygulama adımları

1. **Ölçüm önce:** büyük belge için kurucu belleği ve bugünkü yolların
   (flush, merge, okuma) belgeyi kaç kez kopyaladığı. Sonuç tasarım 2'deki
   (a) / (b) seçimini belirler.
2. Tek sınır sabiti, sınırı ve boyutu söyleyen hata mesajları, uyumluluk
   işareti (karar 1).
3. Akış yolunda kodlanmış kopyasız yazma ve indeks kabulü.
4. Flush, merge ve türetilmiş önbelleklerde akıtma; gerekirse.
5. C ABI sınırları.
6. Testler, ölçüm, belgeler: Limits tablosu, API, CLI, açık işler.

## Onay için kararlar

1. **Eski sürümlerle uyumluluk:**
   - **(öneri)** Veritabanı ilk 4 MiB'tan büyük belgeyi aldığında manifest
     sürümü 3 → 4 olur. Eski sürümler sürüm 3 dışını zaten reddediyor;
     açılışta hata verirler. Ara sıra okuma hatası almazlar. Büyük belge
     içermeyen veritabanları sürüm 3'te kalır, iki yönde uyumlu.
   - Ya da işaret yok: eski sürüm açar ama büyük belgeye denk gelen her
     okumada hata alır.
2. **Ölçüm verisi:**
   - **(öneri)** Büyük belgeler, mevcut corpus gövdelerinin ölçüm programı
     içinde birleştirilmesiyle üretilir; diske corpus yazılmaz. AGENTS'taki
     "yeni corpus üretme" kuralının bunu kapsamadığını varsayıyorum.
     Onayını istiyorum.
   - Ya da yalnız testlerde, küçük sentetik metinlerle.
3. **Sonuç sayfasında büyük belgelerin tam metni:**
   - **(öneri)** Bu işte ölçülür ve sınırlar tablosuna yazılır; metinsiz
     sonuç seçeneği ayrı iş olur.
   - Ya da bu işe dahil edilir.

## Uygulama notları (24 Kasım)

- **Ölçüm, tasarım 2'de (a) yolunu seçtirdi:** kurucu belleği 32 MiB'lık
  metinde 6,7 MiB. Kabul kuralı:
  - normal belgeler 4 MiB'ı paylaşıyor;
  - 256 KiB'tan büyük belgeler kendi maliyetini getiriyor;
  - commit tavanı 24 MiB.
- **Kodlanmış kopyayı kaldırma adımı yapılmadı.** Commit'te motorun payı
  32 MiB'lık belgede yaklaşık 36 MiB; hedefin (≤ 64) içinde.
- **Okuma tarafında ek sabitler çıktı:** planda sayılmayan beş yer vardı;
  rapordaki tabloda listeleniyor. Hepsi aynı sabite bağlandı.
- **Uyumluluk işaretinin eşiği** kodlanmış 4 MiB değil, 2 MiB. Eski sürümler
  başlık + metni okumada da 2 MiB ile sınırlıyordu.
- **Türetilmiş önbelleklerde** sözlük kurucusunun belge başına kelime listesi
  sınırlandı; tepe 167 → 95 MiB.
