# Eşleşme biçimi, metinsiz sonuç ve akıtarak doğrulama — plan (onaylandı; adım 1–2 uygulandı, adım 3 yapılmadı)

24 Kasım. Kullanıcı kararları ve gözlemi:

1. Büyük belgeler aramayı yavaşlatıyor; bu düzeltilecek.
2. **Seçenek 2:** sorgu bir eşleşme biçimi taşısın: `Word`, `Prefix`,
   `Substring`.
3. "Bizde sözlük yok mu, neden bu kadar uzun sürüyor?" sorusu bu planın
   sırasını değiştirdi (aşağıda).

## Bulgu: maliyet nereden geliyor

Ölçüm: [LARGE-DOCUMENTS-50K-20261124.md](LARGE-DOCUMENTS-50K-20261124.md).
En kötü durum; 2, 8 ve 32 MiB'lık belgeler anahtar sırasında önde.

- **41 sorgunun 38'i yaklaşık +45 ms yavaşladı.** Miktar sabit, terim türüne
  bağlı değil:
  - sözlüğün kapsadığı uzun kelimelerde de ("olduğu" 1,9 → 54 ms);
  - sözlük dışı iki harfli terimlerde de ("ve" 0,8 → 45 ms).
- **Asıl maliyet doğrulama değil, sonuç sayfası.** Büyük belgeler sayfaya
  giriyor ve sayfa her seferinde tam metinlerini (toplam 42 MiB) okuyup
  döndürüyor. Okuma RAM'inin 18'den 116 MiB'a çıkması da buradan.
- **Sözlük doğrulamayı zaten atlıyor** ([src/segment/first.rs](../src/segment/first.rs),
  `Verifier`): sözlüğün kapsadığı terimler doğrulama listesinden çıkıyor.
  Ama iki durumda kapsamıyor:
  - tek terimli ilk sayfada terim 64'ten fazla kelimeye uyuyorsa
    (`FIRST_PAGE_SINGLE_TOKENS`);
  - iki harfli terimlerde.

  Bu durumlarda trigram + belgenin tamamını okuyan doğrulama kullanılıyor.

## Adımlar (önem sırasıyla)

### 1. Metinsiz sonuç

- **Sorgu alanı:** `q.hits: Hits`
  - `Hits::Full`: bugünkü gibi, belgenin tamamı.
  - `Hits::Keys`: yalnız anahtar ve sürüm.
- **`Hits::Keys` ile sonuç sayfası hiçbir belgeyi okumaz;** anahtar ve sürüm
  indeks kaydından gelir. Doğrulama gereken eşleşmelerde belge yalnız
  doğrulama için okunur, sayfada tutulmaz.
- **Sonuç tipi:** `Page.hits: Vec<Hit>` ve
  `Hit { key, version, document: Option<Document> }`.
  `Hits::Keys`'te `document` `None` olur. Boş metinli sahte bir belge
  döndürmek yerine bunu öneriyorum (karar 2).
- **C ABI:** zaten yalnız kimlik döndürüyor; içeride `Hits::Keys`
  kullanacak. C imzaları değişmiyor.
- **Alıntı (snippet):** bu işte yok, ayrı bir iş. Alıntı için belgeyi yine
  okumak gerekiyor; kayıt sağlama toplamı (CRC) bütün kayıt üzerinde.

### 2. Eşleşme biçimi

- **Sorgu alanı:** `q.matching: Match`
  - `Word`: terim bütün bir kelime.
  - `Prefix`: terim bir kelimenin başında.
  - `Substring`: bugünkü davranış, terim herhangi bir yerde.
- **Kelime tanımı:** katlanmış metinde harf ve rakam dizisi
  (`char::is_alphanumeric`). Sınır: metnin başı/sonu ya da harf veya rakam
  olmayan bir karakter.
  - "Ankara'nın" için `Prefix` "ankara" eşleşir; `Word` "ankara" de
    eşleşir, çünkü kesme işareti bir sınır.
  - "(kartal)" ve "kartal," içinde "kartal" kelimesi bulunur.
  - Türkçe harfler harf sayılır; katlama (İ/ı → i, ş → s …) bugünkü gibi.
- **Sözlükte (disk biçimi değişmeden):**
  - `term_slots` bugün kelime metninde terimi her yerde arıyor. `Word` ve
    `Prefix`'te aynı kelime metninde sınır kontrolü yapılır.
  - Sonuç kesin olduğu için **doğrulama gerekmez.** Bunun için
    `Word`/`Prefix`'te 64 kelime eşiği kaldırılır ya da yükseltilir; sınır
    kontrolü aday kelime sayısını zaten azaltıyor. Ölçümle seçilecek.
  - **İki harfli terimler:** sözlük, trigram listeleriyle aday kelime
    buluyor; iki harfte trigram yok.
    - `Prefix` ve `Word`'de, sözlüğün sıralı kelime listesinde ikili arama
      ile önek aralığı bulunur.
    - Yalnız sözlük kelimesinin başında duran önekler bu yoldan bulunur;
      "(ve" gibi noktalamayla başlayan kelimeler bulunamaz. Bunlar için
      küçük bir ek doğrulama gerekir. Uygulamada ölçülecek, gerekirse plan
      güncellenip sunulacak.
- **Sözlük olmayan run'lar ve bellekteki delta:** aynı kurallarla
  doğrulama yapılır. Kural tek bir fonksiyonda tutulur; bütün yollar onu
  çağırır: ilk sayfa, tam yol, sıralı yol, light/WAL filtresi.
- **Varsayılan biçim:** karar 1.

### 3. Akıtarak doğrulama

- **Kapsam:** `Substring` ile sözlüğün kapsamadığı durumlar.
- **Yöntem:** belge sabit boyutlu bloklarla (örneğin 64 KiB) okunur ve
  katlanır. Bloklar arasında, en uzun terim kadar bir örtüşme bırakılır.
  Bütün terimler bulununca okuma durur.
- **Etkisi:** bellek belge boyutundan bağımsız; terim belgenin başındaysa
  doğrulama erken biter.
- **Bütünlük:** strict ve sealed açılışta doğrulama yolu zaten blok
  kontrolüne güveniyor. Erken durmak, okunmayan bölgenin bozuk olup
  olmadığını bilmemek demek; bugünkü sealed açılış da okunmayan bölgeyi
  doğrulamıyor. Belgenin tamamı istenince (`Hits::Full`, `get`) kayıt
  CRC'si eskisi gibi tam kontrol edilir.

## Uyumluluk

- **Disk biçimi değişmiyor;** `.fdb`, `.ready`, `.idx` ve `words.idx` aynı.
- **Sorgu JSON'u:** `matching` ve `hits` alanları varsayılanlı; eski sorgu
  JSON'ları okunur. CLI yanıtında `hits` biçimi değişiyor (karar 2).
- Ürün beta öncesi olduğu için API değişikliğine eski adlarla uyumluluk
  katmanı eklenmiyor.

## Testler

- **Eşleşme biçimi:** kaba kuvvet modeline karşı karşılaştırma. Model,
  kelime kuralını katlanmış metinde düz bir döngüyle uygular. Kapsam:
  - Türkçe katlama, noktalama, kesme işareti, rakamlar, başta/sonda terim;
  - çok terimli sorgular (VE);
  - iki harfli terimler;
  - sözlüklü run, sözlüksüz run, delta, merge sonrası, anlık görüntü;
  - ilk sayfa, tam sayım, sıralı yol.
- **Sonuç tipi:** `Hits::Keys` ile `Hits::Full` aynı anahtar ve sürümü
  veriyor; `Keys` belge okumuyor. Bu, okunan bayt sayacıyla
  (`diag`) gösterilecek.
- **Akıtarak doğrulama:** terimin blok sınırına denk geldiği durumlar
  (örtüşme); 32 MiB belgede baş, orta ve son konumlar; bozuk blokta
  `Corrupt`.
- **Profiller:** beş profil, `-p … --no-fail-fast`; fmt ve Clippy.
  Depolama yolu değişmediği için yeni kesilme veya süreç sonlandırma testi
  gerekmiyor; mevcutlar koşuyor.

## Ölçüm

- **En kötü durum:** 50k + 2, 8 ve 32 MiB, aynı düzenek.
  - Hedef: `Hits::Keys` ile 41 sorgunun p95 toplamı ve okuma RAM'i normal
    50k'ya yakın.
  - Bugün: 1.330 ms ve 116 MiB, karşı 156 ms ve 18 MiB.
- **Gerileme:** normal 50k, `b73db2a`'ya göre %5 içinde. Ölçülecek
  bileşimler:
  - `Substring` + `Full`: bugünkü davranış;
  - `Prefix` + `Full`;
  - `Prefix` + `Keys`.
- **Sonuçlar:** her biçimin sonuç özetleri kaba kuvvet modeliyle eşleşmeli.
- **Tantivy kıyası:** bu işte değil. Kıyas düzeneği kelime aramasıyla
  çalışıyor; `Word` biçimi ileride orada daha adil bir kıyas sağlar.

## Onay için kararlar

1. **Varsayılan eşleşme biçimi:**
   - **(öneri)** `Prefix`: Türkçe için doğal ve hızlı. Bugünkü
     `Substring` davranışı değişir; "tal" artık "kartal"ı bulmaz. C ABI
     kendi sorgularını bugünkü gibi `Substring` ile yapmaya devam eder.
   - Ya da `Substring`: bugünkü davranış korunur, hız için kullanıcı
     `Prefix` seçer.
2. **Sonuç tipi:**
   - **(öneri)** `Hit { key, version, document: Option<Document> }`.
     Testlerde mekanik değişiklik gerektirir.
   - Ya da `StoredDocument` kalır; `Hits::Keys`'te belgenin yalnız anahtarı
     dolu, diğer alanları boş olur. Daha az değişiklik ama yanıltıcı.
3. **`Hits` varsayılanı:**
   - **(öneri)** `Full`: sonuçta metin bekleyen uygulamalar şaşırmaz.
   - Ya da `Keys`: varsayılan en hızlı olur; metin isteyen `Full` seçer.
