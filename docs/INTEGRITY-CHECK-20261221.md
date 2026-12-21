# Açıkken tam denetim

21 Aralık 2026, 0.3.4 planının 4. işi. Sürüm hâlâ 0.3.3.

**Sonuç:** Host artık veritabanı açıkken bütün belgeleri ve indeksleri
denetletebiliyor. Bozuk belgeler adıyla listeleniyor. 50 bin belgede denetim
sıcak dosyalarla 32–42 ms sürdü.

## Nasıl çalışıyor

- Yalnız istenince başlar. Bakım adımı başına yaklaşık 4 MiB okur; arama ve
  yazma sürer. İptal edilebilir.
- Her kaynak dosya, yayınlanırken kaydedilen CRC'siyle karşılaştırılır. Tutmazsa
  içindeki belgeler tek tek denetlenir.
- Canlı belge ile yerine yenisi yazılmış eski sürüm ayrı sayılır.
- Bozuk indeks kayıp değildir: mührü silinir, sonraki açılış yeniden kurar.
- Okuma hatası denetimi durdurmaz, bulgu olarak yazılır.
- Denetim sürerken değişen koşu atlanır; yenisi kopyalanırken denetlenmiştir.

| Nereden | Çağrı |
| --- | --- |
| Rust | `start_check`, `check_report`, `cancel_check`, `check_now` |
| Komut satırı | `siftwake <klasör> --check` (bozuksa çıkış kodu 1), `--stdio` içinde `{"op":"check"}` |
| C ABI 5 | `sw_content_check_start`, `_cancel`, `_status`, `_damaged`; uyarı `SW_WARNING_CHECK_FOUND_DAMAGE` |

`sw_abi_version` 4'ten 5'e çıktı. Eski çağrılar değişmedi; sürümü eşitlikle
karşılaştıran host 5'i kabul etmeli. Disk biçimi değişmedi.

## Sınama

| Sınanan | Sonuç |
| --- | --- |
| Kaynak dosyada tek tek bozulan 1.082 bayt | 917'si doğru belgenin adıyla, 157'si belge arası hasar olarak bulundu; 8'inde açılış reddetti |
| Belge içinde daha sık örnek (her 7. bayt, ilk koşu) | 3.786 baytın hepsi doğru belgeyle eşleşti |
| `.ready` dosyasının her baytı | Hepsi bulundu |
| `idx` ve `records04.idx`, dörder yer | Belge kaybı yok; yeniden açılınca onarıldı |
| Eski ve silinmiş sürümde hasar | Kayıp sayılmadı |
| Hafif günlükteki belge | Adıyla bulundu |
| Her okumada sırayla hata | Denetim bitti, motor açık kaldı |
| Yazma, silme ve birleştirme sürerken | Yanlış alarm yok |
| C ABI, `tick` ile | İki bozuk belge listelendi, bir uyarı geldi, yeniden yazılınca düzeldi |

Belge içindeki baytların hepsi değil örneği denendi; hepsi için test
`FDB_CHECK_ALL_BYTES` ile koşulur, koşulmadı.

Test paketi: 419 geçti, 0 hata, 28 atlanan (274 kütüphane, 124 diğer motor, 21
C ABI); fmt ve clippy temiz. `.ready` testi son tam koşudan sonra eklendi ve
ayrıca koştu.

## Ölçüm

trwiki, 50 bin belge (belge başına en çok 200 KB), DLL üzerinden, 41 sorgu,
tek okuyucu, dosyalar bellekte (sıcak). Bir oturum.

| | Değer |
| --- | --- |
| Tam denetim, 100 MB kaynak ve indeks | 32–42 ms (5 koşu) |
| En uzun `tick` | 2,1–2,6 ms |
| Kalıcı ek RAM (private) | +0,4 MiB; süreç tepesi artmadı |

Denetim ara vermeden tekrarlanırken arama (8 saniyelik üçer blok):

| | Denetimsiz | Denetimle |
| --- | --- | --- |
| Sorgu/s | 2.140–2.170 | 1.640–1.700 (yaklaşık −%22) |
| p50 | 0,16 ms | 0,22–0,23 ms |
| p95 | 1,09–1,10 ms | 1,46–1,49 ms |

Bu en kötü durum: 8 saniyede 195–201 denetim koştu. Tek denetimin etkisi
kendi süresi kadardır. Bütün cevaplar doğrulandı.

Ham çıktı ve betik: `docs/benchmarks/full-check-50k-20261221/`.

## Sınırlar

- **Bozuk canlı belge hâlâ oturumu kapatabilir.** Onu okumak ya da onu
  kopyalayan bir birleştirme C ABI'de `SW_REBUILD_REQUIRED` döndürür. Host
  denetimden sonra listedeki belgeleri yeniden yazmalı. Kurtarma 5. iş.
- Windows'un bellekte tuttuğu dosya bellekten okunur; diskteki hasar ancak
  bellekten düşünce, örneğin yeniden başlatınca görünür.
- Arama önbelleklerinin bu oturumda zaten denetlenmiş blokları yeniden
  okunmaz; `checked_bytes` önbellekleri saymaz.
- Ölçülmedi: soğuk dosyalar, yavaş disk, 50 binin üstü, Linux, yazma hızına
  etkisi. Commit ve açılışın 0.3.3 ile kıyası sürümden önce yapılacak.
