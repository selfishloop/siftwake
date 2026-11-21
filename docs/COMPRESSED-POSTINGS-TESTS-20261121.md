# Sıkıştırılmış posting (SEG06) — karışık sürüm ve bozulma testleri

21 Kasım. [tests/compressed_postings.rs](../tests/compressed_postings.rs)
dört yeni test ekliyor. `.fdb` ve `.ready` her testte kaynak; testler her
adımdan sonra kaynak dosyaların baytlarının değişmediğini kontrol ediyor.

Önceki adım: [SEG05 ve blok yazımlı SEG06](COMPRESSED-POSTINGS-SEG05-VS-BLOCKWRITE-50K-20261121.md).

## Yeni testler

| Test | Derleme | Ne gösteriyor |
| --- | --- | --- |
| `seg05_runs_and_new_seg06_runs_merge_to_seg06_with_equal_results` | bayrak açık | Aşağıda |
| `torn_or_flipped_seg06_cache_is_rebuilt_or_reported_never_wrong` | bayrak açık | Aşağıda |
| `crc_valid_packed_posting_damage_fails_closed` | bayrak açık | Aşağıda |
| `build_without_the_feature_rebuilds_a_seg06_cache_from_source` | bayrak kapalı | Aşağıda |

Ortak veri: 200–520 belge. Her belgede `ortak` var; bu, 128'den uzun
listeyi, yani blok tablosunu kullanıyor. Diğer kelimeler farklı aralıklarla
dağıtılmış. Beklenen sonuçlar modelden hesaplanıyor.

### Karışık sürüm

1. İki run SEG06 yazılıyor.
2. `repack_index_cache` ile ikisi de SEG05'e çevriliyor. Bu, bayraksız bir
   sürümün yazdığı veritabanının yerine geçiyor.
3. Strict ve mühürlü açılışta sonuçlar modele eşit.
4. Üzerine üzerine yazma, silme ve yeni belgeler commit ediliyor. Yeni run'lar
   SEG06; dizinde iki biçim birlikte var.
5. `compact` ve `maintain_idle` iki biçimi birlikte okuyup merge ediyor. Her
   adımda sonuçlar modele eşit.
6. Strict açılış eski girdileri topluyor. Kalan bütün run'lar SEG06,
   `check_integrity` geçiyor, mühürlü açılış aynı sonucu veriyor.

### Kesilmiş veya bit'i değişmiş SEG06 önbelleği

Tek run'lık SEG06 indeksi (8,6 KB) kesiliyor veya tek bit'i değiştiriliyor.

- **Mühürlü açılış:** ya modelin sonucunu veriyor ya da hasara ulaşan
  okumada `Corrupt` döndürüyor. Yanlış sonuç yok.
- **Strict açılış:** önbelleği kaynaktan yeniden kuruyor ve modelin sonucunu
  veriyor.

Her hasar iki yeniden kurma gerektiriyor (~150 ms), bu yüzden normal koşu
konumları örnekliyor:

- posting verisinde her 97. bayt;
- başka yerlerde her 401. bayt;
- footer'ın tamamı;
- her 389. bayttan ve son 12 bayttan kesme.

`FDB_TEST_FULL_SWEEP=1` ile her bayt deneniyor. Geliştirme sırasında daha
sık bir örnekleme de (posting verisinde her 9. bayt, başka yerlerde her 61.,
kesme her 43. bayt) 509 s'de geçti.

### CRC'si geçerli bozuk posting

Posting verisinde her 11. bayta üç değişiklik uygulanıyor: düşük bit,
devam bit'i ve bütün bitler. Sonra dosyanın CRC'leri yeniden hesaplanıyor;
böylece dosya CRC kontrolünü geçiyor ama paketlenmiş posting bozuk.

Sonuç:

- panik yok;
- hatalar yalnız `Corrupt`;
- bir kelimenin sonuçları hiçbir zaman o kelimeyi içermeyen belge içermiyor.
  Adaylar kaynaktaki metne karşı doğrulanıyor; eksik sonuç olabilir.

Bozuk dosya silindikten sonra yeniden kurulan önbellek, ilk dosyayla bayt
bayt aynı.

### Bayrak kapalı derleme SEG06 önbelleği görüyor

Bu, eski bir sürüme veya bayraktan geri dönüşe karşılık geliyor. Test,
geçerli bir SEG05 dosyasına SEG06 magic'i verip CRC'leri yeniden
hesaplıyor.

- Mühürlü ve strict açılış dosyayı tanımadığı önbellek olarak ele alıyor ve
  kaynaktan SEG05 olarak yeniden kuruyor.
- Sonuçlar modele eşit, kaynaklar değişmedi.

## Süreç sonlandırma

Yeni test yok. Bayrak açıkken bütün paket SEG06 yazdığı için mevcut
sonlandırma testleri SEG06 yazımını kapsıyor:

- compaction (`killing_compaction_before_publication_preserves_acknowledged_data`);
- önbellek kurulum ve değiştirmenin üç aşaması
  (`process_kill_before_during_and_after_cache_replacement_preserves_sources`);
- merge zamanlama (`process_kill_after_scheduling_merge_recovers_acknowledged_sources`);
- mühür yazımı.

Hepsi bayrak açık profilde geçti.

## Sonuçlar

**Paketler,** geçti / kaldı / ignored:

| Profil | Sonuç |
| --- | --- |
| Bayrak açık | **258 / 1 / 18** |
| Bayrak + sıralama | **275 / 0 / 21** |
| Varsayılan | **249 / 1 / 18** |

Kalan test `seals_of_merged_runs_are_reclaimed`. SEG06'dan bağımsız; açık
işlerde.

**Statik kontroller:** `cargo fmt --check`; Clippy `-D warnings` dört profilde
temiz: varsayılan, bayrak, bayrak + sıralama, bayrak + `diagnostic-timing`.

**Yan bulgu:** küçük bir indeksin (200 belge) kaynaktan yeniden kurulması
~150 ms sürüyor. CRC'si geçerli dosyanın strict açılışı çok daha hızlı. Bu
SEG05'te de aynı: mevcut SEG05 kesme testi 53 s sürüyor. Sabit bir bekleme
olabilir; incelenmedi.

## Sürüm ve geri dönüş önerisi (onay bekliyor)

- **Biçim sürümü.** SEG06 kendi magic'iyle ayrı bir biçim
  (`FDBSEG06`/`FDBEND06`). Mühür SWSEAL sürüm 2. `.fdb` ve `.ready`
  biçimleri değişmiyor.
- **İleri geçiş.** SEG06 varsayılana alınırsa mevcut SEG05 run'lar olduğu gibi
  okunur. İlk merge'lerle SEG06'ya geçerler; zorunlu dönüştürme yok (karışık
  sürüm testi).
- **Geri dönüş.** Bayraksız bir derleme SEG06 önbelleğini tanımadığı önbellek
  sayar ve kaynaktan yeniden kurar. Veri kaybı yok; bedel ilk açılışta yeniden
  kurulum süresi. İstenirse geri dönmeden önce `repack_index_cache` ile
  SEG05'e çevirmek de mümkün.
- **Sınır.** Geri dönüş davranışı yalnız bu koddaki bayraksız derlemede test
  edildi. Daha önce yayımlanmış bir sürümle denenmedi.

**Önerilen sıra:**

1. Bu testlerle bayrağı varsayılana al. Bayrak kapalı derleme seçenek olarak
   kalsın.
2. Varsayılan değişikliğiyle birlikte 8 kollu ingest + 41 sorgu ölçümünü
   tekrarla.
