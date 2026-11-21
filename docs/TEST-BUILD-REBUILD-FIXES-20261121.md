# Aralıklı test, bayraksız derleme ve önbellek yeniden kurma

21 Kasım. Üç açık madde kapandı.

## 1. `seals_of_merged_runs_are_reclaimed` aralıklı kalıyordu

- **Sebep:** test, zamanlamaya bağlı bir kuruluma dayanıyordu; ürün hatası
  değil.
  - Testin `build` adımı dört commit yapıyor; sonuncusu tek anahtarlık bir
    silme.
  - Arka plan merge'ü yetişirse geriye ~90 anahtarlık bir run ve 1
    anahtarlık bir run kalıyor.
  - Merge kuralı en çok 4 kat farklı boyuttaki run'ları birleştiriyor. Bu
    yüzden `maintain_idle` (ve `compact`) bu ikisini hiç birleştirmiyor ve
    hiçbir mühür silinmiyor.
  - Merge yetişmezse dört run kalıyor ve test geçiyordu.
- **Düzeltme:** test modeli aynı metinlerle bir run daha yazıyor. Böylece her
  iki durumda da birleştirilebilir bir grup oluşuyor.
- **Sonuç:** 6/6 tek başına, dört profilin tam paketinde geçti.

## 2. `--no-default-features` derlenmiyordu

- **Sebep 1:** `BACKGROUND_LANE` thread-local'i
  `experimental-write-maintenance-slots` özelliğine bağlıydı. Onu kullanan
  fonksiyonlar her derlemede vardı.
- **Sebep 2:** `format::encode_located` test derlemesinde `wal_delta`
  modülüne bakıyordu. Bu modül `bounded-engine` veya
  `experimental-wal-delta` olmadan yok.
- **Düzeltme:**
  - thread-local koşulsuz;
  - `encode_located` modülle aynı koşulda;
  - referans profilde yalnız bounded yolların çağırdığı yardımcılar için
    `dead_code` izni;
  - bounded API kullanan dört ölçüm programına (`measure_churn`,
    `measure_cold_case`, `measure_key_pool`, `repair_block3a`)
    `required-features = ["bounded-engine"]`.
- **Sonuç:** referans profil 113 / 0 / 4; Clippy `-D warnings` temiz.

## 3. Küçük indeksi kaynaktan yeniden kurmak ~150 ms sürüyordu

Ölçüm: 200 belge, strict açılış, `.idx` silinmiş veya bir bit'i
değiştirilmiş, `diagnostic-timing` aşamaları.

| | Önce | Sonra |
| --- | ---: | ---: |
| Sağlam açılış | ~1,9 ms | ~1,9 ms |
| `.idx` eksik, yeniden kurma | **148–175 ms** | **14–17 ms** |
| `.idx` bozuk, yeniden kurma | 158–178 ms | 21–24 ms |

- **Sebep:**
  - Yeniden kurmanın ~133 ms'si tek bir çağrıdaydı: yazılıp kapatılan spill
    dosyasını yeniden açmak.
  - Spill birleştirmesinin kendisi 211 terim için 0,4 ms sürüyordu.
  - Windows'ta yeni yazılıp kapatılan bir dosyanın açılışı bekletiliyor
    (muhtemelen dosya taraması). Bekleten bileşeni ayrıca doğrulamadım.
  - Posting spool aynı tanıtıcıyı açık tutup başa sardığı için bu bedeli
    ödemiyordu (0,3 ms).
- **Düzeltme:**
  - Spill ve aşama dosyaları okuma+yazma açılıyor ve tanıtıcıları
    saklanıyor.
  - Okuyucu aynı tanıtıcıyı başa sarıp kullanıyor.
  - Bırakılan tanıtıcılar dosyalar silinmeden önce kapatılıyor.
  - Dosya biçimi ve doğrulama (başlık, terim ve posting CRC'leri, uzunluk
    kontrolü) değişmedi.
- **Etkisi:** yeniden kurma, CRC'si bozuk veya eksik önbellekle strict
  açılış ve yeniden kuran testler.
  - Normal ingest'te etkisi görülmedi. Tek koşu, 50k SEG06: toplam
    17,04 → 17,05 s, commit p50 131 → 130 ms. Bu yol akışlı commit'te
    bekletmiyor.
  - Bu tek koşu ABBA değil.
- **Testler:** mevcut spill kesme ve CRC bozulma testleri geçti; çok
  aşamalı merge'de dosya temizliği testi de geçti.

## Paketler

Geçti / kaldı / ignored:

| Profil | Sonuç |
| --- | --- |
| Varsayılan (SEG06) | **259 / 0 / 18** |
| Bayraksız (SEG05) | **250 / 0 / 18** |
| `experimental-mtime-order` | **275 / 0 / 21** |
| `--no-default-features` | **113 / 0 / 4** |

`cargo fmt --check` geçti; Clippy `-D warnings` beş profilde temiz: yukarıdaki
dörtlü ve `diagnostic-timing`.
