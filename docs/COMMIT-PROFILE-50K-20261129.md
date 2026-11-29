# Commit'in aşama dökümü (trigram'sız motor), 50k — 29 Kasım

Loglar ve sayaç betiği: [commit-profile-20261129](benchmarks/commit-profile-20261129/).
Geçici sayaçlar (çağıran iş parçacığının duvar saati; iç içe aşamalar
toplanmaz); ölçümden sonra kod yedekten aynen geri yüklendi.

Motor: `771fcc3` + 1. adım (commit/merge sözlüğü) + 2. adım (metin trigram'ı
yok, alt dize sözlük taraması). 50k trwiki, 500 belge/commit, 3 seed.
Toplam 19,7 / 20,3 / 21,6 s; ön plan yazma 16,0 / 16,1 / 17,5 s.

## 100 commit'in ön plan süresi

| Aşama | Süre (3 tur) | |
| --- | ---: | --- |
| **Commit toplam** | 16,03 / 16,14 / 17,46 s | düzeneğin belge okuması dahil |
| Belgeyi indekse ekleme (`add_builder`) | 4,94 / 5,00 / 5,23 s | |
| ├ metni katlama | 0,53 / 0,54 / 0,56 s | |
| └ **sözlük: kelime toplama** | **4,13 / 4,18 / 4,35 s** | |
| &nbsp;&nbsp;├ kelimelere bölme | 0,65 / 0,65 / 0,69 s | |
| &nbsp;&nbsp;├ belge içinde sıralama + tekilleştirme | **2,09 / 2,10 / 2,15 s** | |
| &nbsp;&nbsp;└ sıralayıcıya ekleme | 1,38 / 1,41 / 1,48 s | |
| Run indeksini hazırlama (`prepare`) | 5,42 / 5,51 / 5,90 s | |
| ├ alan/bağlantı posting'leri, dizin, kayıtlar (`finish_delta`) | 1,92 / 1,96 / 2,11 s | |
| ├ **sözlük: slot eşleme + sıralama** | **1,11 / 1,15 / 1,23 s** | |
| └ **sözlük: dosyayı yazma** | **2,27 / 2,27 / 2,42 s** | |
| Kaynak dosyası (`.fdb`) | 0,94 / 0,93 / 1,03 s | |
| Run'ı açma | 0,70 / 0,72 / 0,78 s | |
| Geçici kayıt dosyası yazma | 0,46 / 0,48 / 0,53 s | |
| Manifest yayımlama ve sonrası | 0,37 / 0,38 / 0,41 s | |
| WAL ekleme + fsync | 0,33 / 0,32 / 0,34 s | |
| Kayıt listesi kurma, kodlama, sürüm kontrolü | 0,22 / 0,24 / 0,25 s | |
| Kalan (düzeneğin corpus okuması, diğer) | ~2,4 s | ölçülmedi |

**Sözlük commit'in %47'si: 7,5 / 7,6 / 8,0 s.** En büyük kalemler belge
içinde bütün kelime geçişlerini sıralamak (2,1 s), sözlük dosyasını yazmak
(2,3 s), sıralayıcıya eklemek (1,4 s) ve run sonunda tekrar sıralamak
(1,1 s). Kelime çiftleri iki kez sıralanıyor: önce belge içinde, sonra run
genelinde.

## Ne anlama geliyor

- Sözlüğün dışında kalan commit işi ~8,5 s (belge okuma dahil); Tantivy'nin
  bütün yüklemesi ~10 s.
- Önceki hızlandırma denemesi (belge içinde önek anahtarıyla sıralama)
  gürültülü bir oturumda ölçüldü ve 0,1–1,3 s gösterdi. Bu dökümde belge içi
  sıralama 2,1 s, yani o kazanç gerçek olabilir ama tek başına küçük.
- Asıl tasarım değişikliği: kelime çiftlerini sıralamak yerine commit başına
  bir kelime tablosu (kelime → slot listesi, aynı belgede tekrar eklenmez).
  Sıralama yalnız farklı kelimelerde (commit başına ~42 bin), çiftlerde
  (~114 bin) ve belge içi geçişlerde (~450/belge) değil. Tantivy de terim
  tablosuyla çalışıyor. Ölçülmedi.

## Sınırlar

- 3 seed, aynı oturum; başka kol yok. Arka plan merge'leri ön planla aynı
  anda çalıştı (CPU paylaşımı).
- Sayaç maliyeti ölçülmedi (commit başına ~2.000 `Instant`).

## Ek: kelime tablosu

Kelime çiftlerini sıralamak yerine commit başına bir kelime tablosu
(açık adresli; her farklı kelime bir kez, yanında belge slotları; aynı
belgede tekrar eklenmez). Sıralama yalnız farklı kelimelerde, commit sonunda.
Tablo 2 MiB'ı aşınca kelime sırasıyla geçici dosyaya dökülüyor. Eşitlik
testleri (dökme yolu dahil) geçti; 299 test, fmt, clippy temiz.

50k, aynı oturum, 2 tur ([word-table-20261129](benchmarks/word-table-20261129/)):

| | base (`771fcc3`) | 2. adım + tarama | + kelime tablosu |
| --- | ---: | ---: | ---: |
| Yükleme + bakım | 25,56 / 25,01 s | 20,36 / 20,37 s | **19,13 / 19,55 s** |
| Ön plan yazma | 16,95 / 16,25 s | 16,61 / 16,47 s | 15,43 / 15,68 s |
| Commit p50 / p95 | 168–173 / 197–199 ms | 167–171 / 192–196 ms | 158–160 / 184–188 ms |
| Süreç CPU | 39,6 / 39,4 s | 25,2 / 25,3 s | 23,9 / 24,7 s |
| Tepe private commit | 18,4–19,3 MiB | 17,8 MiB | 17,8–17,9 MiB |
| Disk | 270,5 MB | 215,5 MB | 215,5 MB |

Arama aynı (önek 22–23 ms, kelime 18–19 ms ilk sayfa; bütün sayfalar
modelle aynı, 6 kolda tam kontrol geçti).

**Kazanç ~1 s, beklenen ~3 s.** Sayaçlarla 2 seed ([table](benchmarks/commit-profile-20261129/table/)):

| Sözlük aşaması | Çiftleri sıralama | Kelime tablosu |
| --- | ---: | ---: |
| Kelime toplama | 4,13–4,35 s | 3,35–3,47 s |
| └ tabloyu dökme (190 kez) | — | 0,82–0,85 s |
| Slot eşleme + sıralama | 1,11–1,23 s | 1,06–1,08 s |
| Sözlük dosyasını yazma | 2,27–2,42 s | 2,36–2,40 s |
| **Toplam** | 7,5–8,0 s | **6,8–6,9 s** |

- 2 MiB sınırı 500 belgelik commit'e yetmiyor: commit başına ~2 dökme
  (0,8 s), sonunda dosyalardan birleştirme.
- Dökme olmadan toplama ~2,5 s: ~22,5 milyon kelime geçişi, geçiş başına
  ~110 ns (bölme, hash, tablo erişimi; tablo 2 MB'lık rastgele erişim).
- Sözlük dosyasını yazma 2,4 s: commit başına 42 bin kelime, kelime başına
  ~570 ns (slot eşleme + kelime içi sıralama + kayıt + 4 geçici dosya ve
  kopya + fsync). Hiç dokunulmadı; en büyük kalan kalem.

## Ek: sözlüğü doğrudan yazma

Commit ve merge'in gram listesiz sözlüğü artık doğrudan son dosyaya
yazılıyor: geçici bölüm dosyaları, kopya, yeniden adlandırma ve dizin fsync'i
yok; kayıt ofsetleri bellekte (kelime başına 4 bayt), blok CRC'leri yazarken.
İçerik fsync'i duruyor. Run yayımlanmadan çökülürse yarım dosya yayımlanmamış
run'ın dosyası olarak kalır, bakım onu toplar (süreç öldürme testi bunu
kontrol ediyor). Bakımın gram listeli sözlüğü eski yoldan. 299 test, fmt,
clippy temiz.

50k, aynı oturum, 2 tur ([direct-words-20261129](benchmarks/direct-words-20261129/)):

| | base (`771fcc3`) | kelime tablosu | + doğrudan yazma |
| --- | ---: | ---: | ---: |
| Yükleme + bakım | 25,10 / 24,91 s | 19,44 / 18,68 s | **17,82 / 18,36 s** |
| Ön plan yazma | 16,48 / 16,08 s | 15,58 / 14,99 s | 14,29 / 14,77 s |
| Bakım | 4,48 / 4,67 s | 3,64 / 3,48 s | 3,32 / 3,38 s |
| Commit p50 / p95 | 164–170 / 196–202 ms | 155–158 / 174–185 ms | 142–152 / 172–183 ms |
| Süreç CPU | 39,0 / 38,6 s | 24,1 / 24,0 s | 21,6 / 23,3 s |
| Tepe private commit | 18,1–20,5 MiB | 17,8 MiB | 18,1–18,8 MiB |
| Disk | 270,5 MB | 215,5 MB | 215,5 MB |

- Doğrudan yazma −0,9 s toplam, commit p50 −6 ila −13 ms.
- Bugünkü başlangıca (base) göre: yükleme + bakım **−%28**, CPU −%42, disk
  −55 MB. Arama önek/kelime aynı; alt dize hâlâ yavaş (1,8 / 2,5 s; base
  0,12 / 1,17 s).
- Bütün sayfalar modelle aynı, 6 kolda tam kontrol geçti.

## Ek: bakımda gram dosyası (alt dize)

Commit ve merge'in gram listesiz sözlüğü için bakım, arka planda ayrı bir
gram dosyası (`<run>.grams.idx`, SWGRM001) kuruyor: sözlükteki kelimelerden,
belge okumadan. Dosya run'a, kelime sayısına ve sözlüğün blok tablosuna
bağlı; açılışta takılıyor, yoksa veya başlığı bozuksa kelime taramasına
dönülüyor; run'la birlikte siliniyor. Yeni test: bakımdan sonra her run'da
gram dosyası, alt dize sonuçları kaba kuvvetle aynı; bozuk başlık yok
sayılıyor, bozuk veri bloğu okuyan sorguda bildiriliyor; silinen dosya bayt
bayt aynı yeniden kuruluyor. 300 test, fmt, clippy temiz.

50k, aynı oturum, 2 tur ([gram-file-20261129](benchmarks/gram-file-20261129/)):

| | base (`771fcc3`) | doğrudan yazma | + gram dosyası |
| --- | ---: | ---: | ---: |
| Yükleme + bakım + türetilmiş | 24,72 / 24,44 s | 18,48 / 18,02 s | **19,02 / 19,05 s** |
| Ön plan yazma | 16,31 / 15,77 s | 14,96 / 14,43 s | 14,67 / 14,60 s |
| Türetilmiş (arka plan, beklenen) | 4,11 / 4,12 s | 0,21 / 0,22 s | 1,03 / 1,07 s |
| Süreç CPU | 38,6 / 38,0 s | 22,5 / 22,4 s | 25,2 / 25,4 s |
| Tepe private commit | 18,9–19,4 MiB | 17,8–17,9 MiB | 17,8–18,5 MiB |
| Disk | 270,5 MB | 215,5 MB | 229,7 MB (gram 14,1) |
| Alt dize ilk sayfa / tam (41 sorgu) | 127 / 1.154 — 114 / 1.172 ms | 1.875 / 2.543 — 1.850 / 2.513 ms | **129 / 1.166 — 124 / 1.165 ms** |
| Önek ilk sayfa / tam | 23,0 / 25,4 — 22,1 / 25,2 ms | 21,6 / 24,9 — 21,9 / 24,3 ms | 22,3 / 24,9 — 22,4 / 25,1 ms |
| Kelime ilk sayfa / tam | 18,5 / 18,9 — 18,4 / 19,3 ms | 18,3 / 18,5 — 17,9 / 18,7 ms | 17,6 / 18,7 — 18,0 / 19,1 ms |

- **Alt dize base ile aynı hızda.** Bedeli bakımda +0,85 s (arka plan),
  diskte +14,1 MB, CPU +2,9 s.
- **Bugünkü başlangıca göre:** yükleme + bakım −%22 (24,6 → 19,0 s), CPU −%34,
  disk −41 MB, tepe RAM aynı ya da düşük; arama üç modda da base düzeyinde.
- Bütün sayfalar modelle aynı, 6 kolda tam kontrol geçti.

## Ek: sıkı kelime tablosu

Kelimenin ilk slotu kaydın içinde (tek belgede geçen kelime için ayrı dizi
yok); ek slotlar ortak havuzda 6'lık bağlı bloklarda. Kelime başına ~80 →
~45 bayt; sınır 2 → 3 MiB, 500 belgelik commit dökülmeden sığıyor. 300 test,
fmt, clippy temiz.

50k, aynı oturum, 2 tur ([compact-table-20261129](benchmarks/compact-table-20261129/)):

| | base (`771fcc3`) | gram dosyası | + sıkı tablo |
| --- | ---: | ---: | ---: |
| Yükleme + bakım + türetilmiş | 23,92 / 23,99 s | 19,13 / 18,76 s | **16,78 / 16,73 s** |
| Ön plan yazma | 15,56 / 15,12 s | 14,58 / 14,32 s | **11,81 / 11,69 s** |
| Bakım | 4,31 / 4,78 s | 3,50 / 3,40 s | 3,90 / 4,00 s |
| Commit p50 / p95 | 158–160 / 189–190 ms | 148–150 / 166–175 ms | **122–124 / 141–142 ms** |
| Süreç CPU | 37,9 / 37,4 s | 25,1 / 25,0 s | 22,9 / 22,9 s |
| **Tepe private commit** | 19,8–20,0 MiB | 17,8–18,2 MiB | **20,6–20,9 MiB** |
| Disk | 270,5 MB | 229,7 MB | 229,7 MB |
| Arama önek / kelime / alt dize ilk sayfa | 22 / 18 / 112–119 ms | 21–22 / 18 / 120–127 ms | 21 / 18 / 121–128 ms |

- **Yazma −2,7 s, commit p50 −26 ms.** Dökme ve dosyadan birleştirme kalktı.
- **Bedeli tepe RAM +2,7 MiB** (gram dosyası koluna göre); base'den +0,9 MiB.
  3 MiB'lık tablo artık bütün commit boyunca dolu duruyor.
- Bugünkü başlangıca göre: yükleme + bakım **−%30** (24,0 → 16,8 s), CPU
  −%39, disk −41 MB, arama aynı; tepe RAM +0,9 MiB.
- Bütün sayfalar modelle aynı, 6 kolda tam kontrol geçti.
