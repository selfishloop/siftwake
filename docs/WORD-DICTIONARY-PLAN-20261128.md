# Kelime sözlüğü (SWWRD003) planı — 28 Kasım

Kullanıcı kararı: sözlük kelime üzerine kurulacak.

## Neden

SWWRD002 katlanmış metni boşluktan böler; "(büyük", "büyük," ve "en-büyük" ayrı
tokenlardır. Prefix/Word sorgusunda terimi kelime içinde başlatan tokenlar
sözlüğe dağılır ve tek tek okunur. [Döküm](QUERY-BREAKDOWN-50K-20261128.md):
sorgu süresinin %70–85'i bu okumalar.

## Değişiklik

- Builder katlanmış metni `char::is_alphanumeric` olmayan her karakterden böler.
  Dosya yapısı aynı; magic `SWWRD003`, sürüm 3.
- Sözlük yalnız tamamı harf/rakam olan terimleri cevaplar. `term_in` ile
  denklik: böyle bir terim
  - Prefix: bir kelimenin başıdır ⇔ kelime terimle başlar,
  - Word: bir kelimeye eşittir,
  - Substring: tek bir kelimenin içindedir.
  Noktalama içeren terimler ("ka'", "a-b") trigram yoluna ve doğrulamaya
  düşer; sonuç aynı.
- Prefix: yalnız önek aralığı. Word: aralığın ilk tokenı terime eşitse o.
  Substring: kelimeler üzerindeki trigram planı (bugünkü gibi).
- Silinir: iki harfli terimler için kelime içi başlangıç listesi
  (`inner_starts`) ve Prefix/Word'deki trigram aday yolu.

## Uyumluluk

- `.words.idx` türetilmiş cache. SWWRD002 dosyası açılışta yok sayılır, run
  trigram yolunda kalır, arka plan bakımı SWWRD003'ü kurar. `.fdb`/`.ready`
  ve 0.1 fixture'ı değişmez.
- Test: eski (002) ve bilinmeyen (004) sürüm etiketli dosya yok sayılır,
  sonuçlar aynı, yeniden kurulum 003 yazar. Bozulma, kısaltma ve kurulum
  sırasında süreç sonlandırma testleri mevcut; yeni formatta da koşar.

## Doğrulama

- Kelime/önek/alt dize planları belge taramasıyla aynı slotları verir
  (mevcut ve yeni birim testleri), tam test paketi, fmt, clippy.
- 50k probe A/B (eski/yeni dönüşümlü): sorgu süresi, okuma sayısı; sözlük
  dosya boyutu ve kurulum süresi. Ölçülmeyen sınırlar raporda yazılır.
