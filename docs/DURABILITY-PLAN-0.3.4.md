# 0.3.4 planı: elektrik kesintisi, veri bütünlüğü, veri bozulması

19 Aralık 2026. İş 1 ve 2 ([rapor](POWER-LOSS-20261219.md)) ile 3
([rapor](DISK-FAULTS-20261219.md)) , 4 ([rapor](INTEGRITY-CHECK-20261221.md))
ve 5 ([rapor](BACKUP-RECOVERY-20261221.md)) yapıldı; 6 açık.

Hedef söz:

1. "Kaydedildi" denen yazma, diskin sync sözünü tuttuğu makinede elektrik
   kesintisinden sonra durur.
2. Onaylanmamış yazma ya bütün gelir ya hiç gelmez ve veritabanı **açılır**.
3. Bozuk belge doğruymuş gibi dönmez; bozulma fark edilir ve bildirilir.
4. Bir yer bozulduğunda sağlam belgeler kurtarılabilir.

## Bugün

| Konu | Durum | Kanıt |
| --- | --- | --- |
| Onaydan önce günlüğün diske yazdırılması | Var | `streamed.rs` `append` → `sync_all` |
| Yayın sırası: kaynak, önbellek, yeni günlük, en son `.ready` | Var | `manifest.rs` `publish`, Windows'ta write-through taşıma |
| Yazma hatasından sonra davranış | Düzeltildi: yayından önceki hatada motor açık kalır, belirsiz yayında durur | [Rapor](DISK-FAULTS-20261219.md) |
| Kaynak, günlük ve manifestte sağlama toplamı | Var | `format.rs`, `manifest.rs` |
| Süreç öldürme | Sınandı | Commit, birleştirme, silme, önbellek kurma testleri |
| Elektrik kesintisi | Benzetimle sınandı; gerçek kesinti sınanmadı | [Rapor](POWER-LOSS-20261219.md) |
| Kesintiden sonra sıfırla dolu günlük sonu | Düzeltildi, bulgu 1 | Yalnız hafif WAL katmanında oluşabilir |
| Belgelerin arka planda taranması | Host isteyince | Kendiliğinden başlamaz; `tick` ilerletir |
| Host'un isteyebileceği tam denetim | Var (Rust, CLI, C ABI 5) | [Rapor](INTEGRITY-CHECK-20261221.md) |
| Bozuk veritabanından kurtarma | Var (Rust, CLI, C ABI 5) | [Rapor](BACKUP-RECOVERY-20261221.md) |
| Açıkken yedek alma | Var (Rust, CLI, C ABI 5) | Aynı rapor |
| Bozuk belgeyle çalışmaya devam | Var; oturum kapanmaz | Aynı rapor |
| Disk dolması, okuma/yazma hatası | Hata verdirilerek sınandı; gerçek dolu disk sınanmadı | [Rapor](DISK-FAULTS-20261219.md) |

## Bulgu 1: sıfırla dolu günlük sonu açılışı engelliyor

Kesintide dosyanın yeni boyutu diske ulaşıp içeriği ulaşmayabilir; sonu sıfır
kalır. Motor yalnız *kısa* kalan sonu yarım yazma sayıyor. İki küçük belgeyle
deneme (geçici klasör, `siftwake --stdio`):

| Günlüğün sonuna eklenen | Açılış |
| --- | --- |
| 10 bayt sıfır | Açıldı, iki belge de bulundu |
| 512 bayt sıfır | `corrupt database: invalid transaction header at 45` |
| 4096 bayt sıfır | Aynı hata |

- Onaylanmış belgeler yerinde, ama veritabanı açılmıyor.
- **Düzeltme (aynı gün):** kapsam ilk yazıldığından dar. Varsayılan commit
  belgeleri günlüğe yazmaz; koşu dosyasını sync edip yayınlar. Durum yalnız
  isteğe bağlı `streamed_wal_layer` ile oluşur. C ABI bu katmanı kullanmaz.
- Bilinçli bir karardı: `complete_garbage_header_is_not_a_torn_write`
  (`tests/engine.rs`). Gerekçesi, onaylı bir işlemin bozulmasını sessizce
  atmamak. Çözüm ikisini ayırmalı.
- Gerçek kesintide ne sıklıkta olacağı bilinmiyor; sıfırlar elle eklendi.

Yapılan: son parça geçersizse, en az bir bütün sektörü sıfırsa ve arkasında
geçerli işlem yoksa kesilir. Tamamlanmış sync böyle sektör bırakmaz. Başka her
bozulma hata kalır. Baytları ayrı dosyada saklama ve uyarı önerisinden
vazgeçildi: kural onaysız yazmayı ayırıyor ve C ABI'de bu durum oluşmuyor.

## Bulgu 2: belge bozulması geç fark edilebilir

Varsayılan açılış mühre güvenir; belge okununca denetlenir. Hiç okunmayan
belgedeki bozulma, okunana, birleştirilene ya da `Check::Strict` ile açılana
kadar görünmez. Artık tam denetim de gösterir (iş 4).

## İşler

1. **Kesinti benzetimi.** Yalnız testte, motorun yazma, sync, taşıma ve silme
   işlemleri kaydedilir. Her kesinti noktası için diskte kalabilecek durumlar
   kurulur: sync edilmemiş yazmanın kaybı, yarısı, sıfırlı boyut, kaybolan
   taşıma. Her durum açılır ve modelle karşılaştırılır. Commit, hafif WAL,
   flush, birleştirme, geri kazanma, büyük belge ve silme kapsanır.
2. **Bulgu 1'in düzeltmesi.** Önce kırmızı test, sonra yukarıdaki kural;
   C ABI uyarısı ve durum kodu.
3. **Disk hataları.** Disk dolu, sync hatası, okuma hatası: onaysız kalan
   işlem başarı dönmez, yeniden açılış tutarlıdır.
4. **Tam denetim.** Açıkken çalışan, iptal edilebilen, yazmayı durdurmayan
   tarama: hangi belgeler bozuk. Rust, CLI ve C ABI; `tick` ile azar azar.
5. **Kurtarma ve yedek.** Sağlam belgeleri *yeni* bir klasöre çıkarma
   (kaynağa dokunmaz, kaybı listeler) ve açıkken tutarlı yedek alma.
6. **Gerçek kesinti.** Kullanıcının bilgisayarının fişi çekilmez. Aday: sanal
   makineyi yazma sırasında zorla kapatmak. Kurulum ister, ayrıca sorulacak.
   Fiziksel diskin kendi önbelleğini kapsamaz.

1–4 sürüm için gerekliydi; 5 de 0.3.4'e girdi (21 Aralık, kullanıcı kararı).

## Bitiş koşulu

- Benzetimdeki bütün kesinti noktalarında: onaylı işlem kaybı 0, yarım işlem
  0, açılmayan veritabanı 0.
- Bozulan her kaynak baytı tam denetimde raporlanıyor; yanlış belge dönmüyor.
- Disk dolunca ve hata dönünce onaylı veri yerinde.
- C ABI testleri `tick` yoluyla da geçiyor.
- Commit ve açılış hızı 0.3.3'e göre ölçülmüş ([yapıldı](VERSUS-0.3.3-20261221.md)); README ve sürüm notu neyin
  garanti edildiğini ve edilmediğini söylüyor (sync sözünü tutmayan disk gibi).
