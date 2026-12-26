# Kısa parçalı aramalar, 26 Aralık 2026

Google VM (Linux, x86-64), 50 bin gerçek Vikipedi belgesi, 2 parça, sıcak, tek
okuyucu, alaka sırası, ilk 10. Tantivy 0.27.0, 1 parça. Değerler mikrosaniye.

- `fragments-old.txt`, `fragments-new.txt`: `fragments.tsv` içindeki 130 rastgele
  parça araması (sabit tohum; gerçek aramalardaki kelimelerden 2–4 harf, iki ya
  da üç parça), kelime içi, yalnız anahtar. Sütunlar: arama, süre, sonuç sayısı.
  `old`: aynı günün önceki kodu (standart paketi geçen); `new`: iki harfli
  parçalar üç harfli listelerden, geniş parçalarda önce yüksek puanlılar.
- `pairs-*.txt`: elle seçilen kısa aramalar, belgelerle.
- `compare.txt` (`compare.sh`, `prof-main.rs`): önceki turların aramaları
  (`mq-*.tsv`, 440). Grup başına ortalama: önce her aramanın 3 koşudaki
  ortancası alınır.
  - `both`: Tantivy yalnız tam kelime arar; Siftwake'te karşılığı `word`.
  - `pfx`: Tantivy kelime başını da arar (`FuzzyTermQuery::new_prefix`,
    uzaklık 0); karşılığı `prefix`. Bu sorguyu biz kurduk, Tantivy'de daha
    hızlı bir yolu olabilir. Eşleşen kelime başları orada sabit puan alır.
  - `keys`: Siftwake belgenin anahtarını okuyup verir; Tantivy yalnız kendi
    iç belge numarasını verir.

İki kodun ilk 10 sonucu aynı: 330 arama (130 parça + 200), kelime içi ve kelime
başı. Ölçülmedi: Windows, soğuk disk, 1 milyon belge.
