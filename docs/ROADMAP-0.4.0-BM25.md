# 0.4.0 yol haritası: alaka sıralaması (BM25)

19 Aralık 2026. Kullanıcı kararı: konuşulanlar 0.4 yol haritası olarak
kaydedilsin, önce 0.3.4 ([dayanıklılık](DURABILITY-PLAN-0.3.4.md)) çıksın.
Kod yazılmadı, hiçbir maliyet ölçülmedi. Ayrıntılı tasarım ayrıca onaylanacak.

21 Aralık güncellemesi (kullanıcı kararı): araya yazma hızı için 0.3.5 girdi.
0.4.0'ın ikinci hedefi hafif WAL katmanını varsayılan yapmak; ön koşulları
[açık işlerde](OPEN-WORK.md).

## Amaç

Çok sonuç dönen aramada en ilgili belgeyi ilk sayfada göstermek. Bugün
sonuçlar yalnız anahtara veya bir tamsayı alanına (ör. `mtime`) göre sıralanır.

## Neden 0.4.0

Önbellek biçimi, arama API'si ve C ABI birlikte değişecek.

## Kararlar ve öneriler

| Konu | Durum | İçerik |
| --- | --- | --- |
| Kelime parçası | Karar (22 Kasım) | Tam kelime yüksek, kelime parçası düşük puanla listede kalır |
| API | Plan (22 Kasım) | `Sort::Relevance`; varsayılan sıra değişmez |
| Eşleşme | Öneri | Yine bütün kelimeler gerekir; yalnız sıra değişir |
| Tarih | Öneri | Puan yalnız alaka; eşit puanda yeni belge önce. Tarihe göre ek puan sonra ayrı seçenek |
| Başlık | Öneri | Metinden yüksek ağırlık. C ABI başlığı boş saklıyor, ayrıca ele alınacak |
| Saklama | Öneri | Yeni bilgiler türetilmiş önbellekte; `.fdb` biçimi değişmez |

## Bugün eksik olan

Kelime listeleri (SWWRD005) yalnız hangi belgelerde geçtiğini tutuyor. Eksik:

- kelimenin belgede kaç kez geçtiği;
- belge uzunluğu (öneri: yaklaşık, tek bayt);
- eşleşmenin başlıkta mı metinde mi olduğu;
- blok başına en yüksek puanı hesaplatacak bilgi.

## Asıl risk: hız

Bugün sayfa dolunca durulabiliyor. En iyi 50 için daha çok eşleşmeye bakmak
gerekir; en zoru sık kelimeler ("ve"). Aday yöntem blok atlama (Block-Max
WAND): ilk 50'ye giremeyecek bloklar açılmaz. Kelime başı eşleşmesinde bir
terim çok sayıda kelimeye açıldığı için üst sınır hesabı daha zor.

Çözülecek sorular: silinmiş/eski sürümlerin kelime sıklığına etkisi, koşular
arası ortak istatistik, önbelleği henüz olmayan koşular, kelime parçasının
puan formülü, yazma sürerken aynı snapshot'ta tutarlı puan.

## Sıra

1. Atılacak deneme: 50k'da ek disk, yükleme RAM'i ve sorgu süresi; blok
   atlamalı ve atlamasız.
2. Sonuca göre ayrıntılı tasarım ve kullanıcı onayı.
3. Biçim (sürüm ve bozulma testleriyle), puanlama, bakım, blok atlama.
4. C ABI bayrağı, başlık kipi, `tick` yolu ve testleri.
5. Her sonucu bağımsız modelle doğrulama; Tantivy ve FTS5 BM25 ile kıyas.

Bitiş: sıralar modelle aynı, mevcut sıralamalarda gerileme yok, disk/RAM/hız
bedeli ölçülmüş ve kabul edilmiş.
