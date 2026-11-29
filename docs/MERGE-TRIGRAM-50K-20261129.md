# Merge dökümü ve trigram'sız commit, 50k — 29 Kasım

Loglar, betikler: [merge-trigram-20261129](benchmarks/merge-trigram-20261129/).
Kod değişmedi: geçici sayaçlar ve `FDB_EXP_NO_GRAMS` anahtarı ölçümden sonra
`git checkout` ile geri alındı.

## Sonuç

**Metin trigram'ı kalkınca 50k yükleme + bakım 18,1 s'den 11,1 s'ye iniyor
(−%39), disk 270,5 MB'tan 229,7 MB'a.** Tantivy (10,0–10,2 s) ve SQLite
(10,7–10,8 s) düzeyine geliyor. Ama bu bir üst sınır: trigram'sız run'lar
sözlükleri kurulana kadar aranamıyor (aşağıda).

| | Normal | Trigram'sız | Fark |
| --- | ---: | ---: | ---: |
| Toplam (yükleme + bakım + türetilmiş) | 18,41 / 17,74 s | **11,24 / 10,92 s** | −%39 |
| Ön plan yazma | 12,09 / 11,67 s | **6,08 / 5,84 s** | −%50 |
| Bakım (son merge'ler) | 3,58 / 3,35 s | 2,40 / 2,37 s | −%31 |
| Türetilmiş (sözlük + sıralama, duvar saati) | 2,74 / 2,72 s | 2,75 / 2,71 s | aynı |
| Süreç CPU | 27,0 / 26,9 s | 16,8 / 16,6 s | −%38 |
| Tepe private commit | 20,1 / 18,8 MiB | 17,8 / 18,0 MiB | |
| Disk | 270,5 MB | **229,7 MB** | −40,8 MB |

Disk dökümü (iki kolda da 3 run):

| Dosya | Normal | Trigram'sız |
| --- | ---: | ---: |
| `.fdb` kaynak (sıkıştırmasız) | 171,3 MB | 171,3 MB |
| `.idx` (trigram + alan + bağlantı) | 48,3 MB | 7,7 MB |
| `words.idx` sözlük | 47,6 MB | 47,6 MB |
| `records04`, `order`, `seal` | 3,3 MB | 3,1 MB |

Diskin asıl kısmı kaynak: Tantivy belgeleri LZ4 ile saklıyor (128,4 MB toplam).

## Merge nereye gidiyor (34 merge, arka plan, toplam iş parçacığı süresi)

| Aşama | Normal | Trigram'sız |
| --- | ---: | ---: |
| Merge işi toplam | 9,59 / 9,30 s | 5,17 / 5,09 s |
| Posting birleştirme + indeks yazma | **5,61 / 5,51 s** | 1,37 / 1,36 s |
| Yeni kaynağı geri okuma (`reused_builder`) | 0,87 / 0,81 s | 0,82 / 0,80 s |
| Belgeleri okuma (148.000 okuma) | 0,90 / 0,86 s | 0,88 / 0,87 s |
| Kaynak yazma (belge okuma hariç, kalan) | ~1,9 s | ~1,9 s |
| Girdi doğrulama (CRC) | 0,23 / 0,22 s | 0,14 / 0,14 s |
| Eşleme | 0,09 s | 0,11 s |

- Merge'ün %60'ı posting birleştirme; bunun ~%75'i trigram posting'leri.
- Kaynağı geri okumak (0,8 s) ve belgeleri çözüp yeniden yazmak (~2,8 s)
  trigram'dan bağımsız kalan maliyet.
- Sözlük + sıralama kurulumu son 3 run'da toplam 7,6 s iş parçacığı süresi
  (paralel, duvar saati 2,7 s); trigram'dan bağımsız.
- Her iki kolda yeniden açılış ve 50.000 belgenin tam kontrolü geçti.

## Trigram'sız neden hemen kullanılamaz

- Bugün sözlük yalnız bakımdan sonra kuruluyor. Yükleme sırasında yeni
  run'larda sözlük yok; aramalar trigram'a düşüyor. Trigram yoksa bu run'lar
  doğru cevap veremez.
- Noktalama içeren terimler (`ankara'nın`, `3.5`) trigram yolunda.
  Sözlükten kelime parçalarıyla aday bulup metinde doğrulamak gerekir;
  yalnız noktalamadan oluşan terimler taramaya kalır.

Yani trigram'ı kaldırmak, sözlüğün her commit'te kurulan asıl indeks olmasını
gerektiriyor. Bunun maliyeti ölçülmedi: bugünkü sözlük kurucusu belgeleri
diskten okuyup sıralıyor (50k için 7,6 s iş parçacığı süresi). Her commit'te ve
her merge'de kurulursa kazancın bir kısmını yer; merge'de sözlük birleştirme
21 Kasım'da yavaştı (22,5 s).

## Yöntem ve sınırlar

- Motor `771fcc3` + geçici sayaçlar, düzenek `tools/native_tantivy` (seed ve
  verify). 50k trwiki (SHA `881756DA…CF12`), özgün gövdeler, 500 belge/commit,
  `maintain_idle` + `wait_for_derived_indexes`.
- 2 tur, sıra ikinci turda ters. Makine bu oturumda hızlıydı (normal kol
  17,7–18,4 s; 28 Kasım akşam 20,4–21,5 s).
- Sayaçlar iş parçacığı süresini topluyor; paralel aşamalar duvar saatinden
  büyük olabilir. Sayaç maliyeti ölçülmedi (148.000 belge okuma sayacı).
- Arama ölçülmedi; trigram'sız kolda trigram yolu boş olduğu için bazı
  aramalar yanlış sonuç verirdi.

## Ek: sözlük her commit'te ve her merge'de kurulursa

Loglar: [words](benchmarks/merge-trigram-20261129/words/). Geçici
`FDB_EXP_WORDS_IN_COMMIT`: her commit kendi run'ının sözlüğünü ve sıralama
önbelleğini dönmeden önce kuruyor; her merge işi çıktısınınkini arka planda,
kurmadan önce. Bugünkü kurucu kullanıldı (belgeleri diskten okuyor, ardından
run'ı yeniden açıyor). 3 kol, 2 tur, sıra ikinci turda ters. Kod geri alındı.

| | Normal | Sözlük commit'te | Sözlük commit'te, trigram'sız |
| --- | ---: | ---: | ---: |
| Toplam | 17,74 / 20,34 s | 39,90 / 40,16 s | 32,49 / 33,03 s |
| Ön plan yazma | 11,57 / 13,47 s | 25,35 / 25,46 s | 19,86 / 20,29 s |
| Bakım (son merge'ler) | 3,40 / 3,51 s | 14,55 / 14,70 s | 12,62 / 12,74 s |
| Türetilmiş (sonradan) | 2,78 / 3,37 s | 0 | 0 |
| Commit p50 / p95 | 114–137 / 128–158 ms | 246–249 / 275–280 ms | 189 / 220–225 ms |
| Süreç CPU | 27,1 / 32,6 s | 53,1 / 52,8 s | 41,9 / 42,0 s |
| Tepe private commit | 17,9 / 19,1 MiB | 21,9 / 22,7 MiB | 18,7 / 19,3 MiB |
| Disk | 270,5 MB | 270,5 MB | 229,7 MB |

Sözlük işi (134 kurulum, iki turda aynı):

| | Süre |
| --- | ---: |
| 100 commit'te (ön planda) | 13,3–13,5 s, commit başına ~133 ms |
| 34 merge'de (arka planda) | 22,1–22,5 s |
| Kurulum sonrası run'ı yeniden açma | 1,5–2,3 s |

- **Bugünkü kurucuyla trigram'ı sözlükle değiştirmek kayıp:** toplam 18–20 s
  yerine 32–33 s. Commit başına sözlük (~133 ms) trigram indeksinin
  (~60 ms) iki katından fazla.
- **Neden:** kurucu son 3 büyük run için tasarlandı (50k'da 7,7 s). Her
  commit'te belgeleri diskten okuyor, sıralayıcı ve geçici dosya kuruyor,
  kelimelerin kendi gram listelerini yazıyor ve run'ı yeniden açıyor. Her
  belge merge'lerde 3–4 kez yeniden tokenlanıyor.
- **Kazanç için gereken iki şey:** commit'te bellekteki belgelerden kurulan
  hızlı bir sözlük (Tantivy'nin terim sözlüğü gibi) ve merge'de sözlükleri
  yeniden tokenlamadan birleştirmek (21 Kasım denemesi 22,5 s'ydi, gram
  listeleri her seviyede yeniden kuruluyordu). İkisi de ölçülmedi.
- Bütün kollarda yeniden açılış ve 50.000 belgenin tam kontrolü geçti.

## Ek 2: prototip commit sözlüğü (bellekten, gram listesiz)

Loglar: [proto](benchmarks/merge-trigram-20261129/proto/), betik
[instr-proto.mjs](benchmarks/merge-trigram-20261129/instr-proto.mjs). Geçici
`FDB_EXP_PROTO_WORDS` (+ `FDB_EXP_NO_GRAMS`):

- **Commit:** katlanmış başlık ve metnin kelimeleri bellekte toplanıyor
  (kelime → slot listesi), run bitince sıralanıyor, run'ın kayıt
  numaralarına çevriliyor ve tek dosyaya yazılıyor (kelime + SEG06 paketli
  slot listesi), fsync ile.
- **Merge:** girdi dosyaları kelime sırasıyla birleştiriliyor, slotlar
  merge eşlemesiyle çevriliyor; yeniden tokenlama yok.
- Kelimelerin gram listeleri yok; büyük run'lar için bugünkü sözlük bakımda
  yine kuruluyor.

**Doğruluk:** her kolda son 3 run'ın dosyası, belgelerden bağımsız kurulan
modelle kelime kelime aynı (1.163.594 kelime, 11.431.839 posting). Tam belge
kontrolü geçti. Kod geri alındı.

| | Normal | Trigram'sız (üst sınır) | Trigram'sız + prototip sözlük |
| --- | ---: | ---: | ---: |
| Toplam | 24,84 / 25,47 s | 14,59 / 13,78 s | 19,86 / 15,97 s |
| Ön plan yazma | 15,89 / 16,89 s | 7,36 / 6,36 s | 13,94 / 10,29 s |
| Bakım | 4,78 / 4,41 s | 3,12 / 3,17 s | 3,18 / 2,93 s |
| Commit p50 / p95 | 164–169 / 199–201 ms | 57–72 / 88–93 ms | 101–145 / 113–177 ms |
| Süreç CPU | 38,5 / 40,0 s | 23,4 / 22,4 s | 29,7 / 24,6 s |
| Tepe private commit | 18,6–20,0 MiB | 17,8–18,7 MiB | 20,4–20,5 MiB |

Prototip sözlük işi (iki tur):

| | Süre |
| --- | ---: |
| Kelime toplama (50k belge, ön plan) | 3,62 / 2,63 s |
| Sıralama + numara çevirme + yazma + fsync (100 commit) | 2,56 / 1,80 s |
| Merge'de birleştirme (34 merge, arka plan) | 4,31 / 3,39 s |

- **Makine gürültülüydü:** aynı normal kol bu oturumda 24,8–25,5 s (1 saat
  önce 17,7–20,3 s); prototip kolun iki turu 19,9 ve 16,0 s. Oranlar
  yaklaşık: prototip normalden %22–37 kısa, üst sınırdan 2–6 s uzun.
- **Sözlük birleştirme ucuz:** 34 merge'de 3,4–4,3 s, 21 Kasım'daki
  yeniden tokenlayan denemede 22,5 s.
- **Commit tarafı en büyük kalan maliyet:** kelime toplama her kelime için
  hash tablosu + `String` tahsisi kullanıyor; yazma commit başına
  18–26 ms.
- **Disk:** prototip dosyaları 38,6 MB (3 run). Bu ölçümde bakımın kurduğu
  `words.idx` (47,6 MB) de duruyor; asıl tasarımda büyük run'larda ikisi tek
  dosya olur. Trigram'sız `.idx` 7,7 MB.
- **Ölçülmedi:** arama (prototip dosyalar aramaya bağlı değil), noktalama
  içeren terimler, kelime içi alt dize için küçük run taraması.
